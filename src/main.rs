//! `ytd` — wrapper interactif autour de yt-dlp.

mod batch;
mod cli;
mod config;
mod error;
mod paths;
mod ui;
mod ytdlp;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;

use anyhow::{bail, Result};
use clap::Parser;
use futures::stream::StreamExt;

use cli::Cli;
use config::Config;
use ui::bars::{Bars, Summary};
use ui::{select, theme};
use ytdlp::metadata::{human_duration, VideoInfo};
use ytdlp::{BootstrapEvent, Selection, YtDlp};

/// Positionné par le handler Ctrl-C ; consulté avant de lancer un nouveau job.
static INTERRUPTED: AtomicBool = AtomicBool::new(false);

fn main() -> std::process::ExitCode {
    let cli = Cli::parse();
    theme::init(cli.no_color);

    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            theme::failure(&format!("initialisation du runtime : {e}"));
            return std::process::ExitCode::FAILURE;
        }
    };

    // Le travail court contre le signal : à l'interruption, le futur `run` est
    // abandonné, ce qui détruit les `Child` et — grâce à `kill_on_drop` — tue
    // les yt-dlp en cours. Sans ce `select`, un Ctrl-C pendant l'analyse
    // n'aurait aucun effet visible avant la fin de la requête réseau.
    let result = runtime.block_on(async {
        tokio::select! {
            r = run(cli) => r,
            () = shutdown_signal() => {
                INTERRUPTED.store(true, Ordering::Relaxed);
                Ok(false)
            }
        }
    });

    match result {
        Ok(true) => std::process::ExitCode::SUCCESS,
        Ok(false) if INTERRUPTED.load(Ordering::Relaxed) => {
            // yt-dlp conserve ses `.part` : relancer reprend là où ça s'est
            // arrêté quand un partiel existe, et repart de zéro sinon.
            theme::info("Interrompu. Relance la même commande pour reprendre.");
            // 130 = convention shell pour « terminé par SIGINT ».
            std::process::ExitCode::from(130)
        }
        Ok(false) => std::process::ExitCode::FAILURE,
        Err(e) => {
            // Ctrl-C pendant un prompt inquire : sortie silencieuse.
            if is_user_abort(&e) {
                println!();
                theme::info("Annulé.");
                return std::process::ExitCode::FAILURE;
            }
            theme::failure(&format!("{e}"));
            std::process::ExitCode::FAILURE
        }
    }
}

fn is_user_abort(e: &anyhow::Error) -> bool {
    matches!(
        e.downcast_ref::<inquire::InquireError>(),
        Some(inquire::InquireError::OperationCanceled)
            | Some(inquire::InquireError::OperationInterrupted)
    )
}

/// Renvoie `Ok(true)` si tout s'est bien passé.
async fn run(cli: Cli) -> Result<bool> {
    let (mut cfg, cfg_warning) = Config::load();
    if let Some(w) = cfg_warning {
        theme::warning(&w);
    }

    // --- Commandes qui ne téléchargent rien ---------------------------------
    if let Some(dir) = &cli.set_default_output {
        let dir = config::expand_tilde(dir);
        std::fs::create_dir_all(&dir)?;
        cfg.output_dir = Some(dir.clone());
        let path = cfg.save()?;
        theme::success(&format!("Dossier par défaut : {}", dir.display()));
        theme::info(&format!("écrit dans {}", path.display()));
        if cli.url.is_none() && cli.file.is_none() {
            return Ok(true);
        }
    }

    if cli.update && cli.url.is_none() && cli.file.is_none() {
        let bars = Bars::new();
        bootstrap(true, &bars).await?;
        theme::success("yt-dlp est à jour.");
        return Ok(true);
    }

    if cli.url.is_none() && cli.file.is_none() {
        bail!("Fournis une URL ou un fichier de liens (-f). `ytd --help` pour les options.");
    }

    // --- Préparation --------------------------------------------------------
    let output_dir = cfg.resolve_output_dir(cli.output.as_deref())?;
    let jobs = cli.jobs.or(cfg.jobs).unwrap_or(3).max(1);

    let bars = Bars::new();
    let ytdlp = Arc::new(bootstrap(cli.update, &bars).await?);

    if cli.verbose {
        theme::info(&format!(
            "yt-dlp : {} ({})",
            ytdlp.path.display(),
            match ytdlp.source {
                ytdlp::binary::Source::Managed => "géré par ytd",
                ytdlp::binary::Source::Overridden => "imposé via YTD_YTDLP_PATH",
            }
        ));
    }

    if !ytdlp::binary::ffmpeg_available() && !cli.audio_only {
        theme::warning(
            "ffmpeg est introuvable : la fusion vidéo+audio échouera pour les hautes qualités.",
        );
        theme::info("Installe-le avec : brew install ffmpeg");
    }

    // --- Collecte des URLs --------------------------------------------------
    let (urls, source_file) = collect_urls(&cli, &ytdlp).await?;
    if urls.is_empty() {
        bail!("Aucun lien YouTube exploitable trouvé.");
    }

    // --- Métadonnées --------------------------------------------------------
    let infos = fetch_metadata(&ytdlp, &urls).await;
    let ok_infos: Vec<(String, VideoInfo)> = infos
        .iter()
        .filter_map(|(u, r)| r.as_ref().ok().map(|i| (u.clone(), i.clone())))
        .collect();

    let mut summary = Summary::default();
    for (url, res) in &infos {
        if let Err(e) = res {
            summary.failed.push((url.clone(), e.to_string()));
        }
    }

    if ok_infos.is_empty() {
        summary.print(std::time::Duration::ZERO);
        return Ok(false);
    }

    // --- Sélection interactive (une seule passe) ----------------------------
    if ok_infos.len() == 1 {
        select::show_video_header(&ok_infos[0].1);
    } else {
        let total: f64 = ok_infos.iter().filter_map(|(_, i)| i.duration).sum();
        theme::header(&format!(
            "{} vidéos · {} au total",
            ok_infos.len(),
            human_duration(total)
        ));
        for (_, i) in ok_infos.iter().take(8) {
            theme::info(&format!(
                "{} {}",
                theme::sym_arrow(),
                theme::truncate(i.title.as_deref().unwrap_or("(sans titre)"), 70)
            ));
        }
        if ok_infos.len() > 8 {
            theme::info(&format!("… et {} autres", ok_infos.len() - 8));
        }
    }

    // La vidéo de référence pour les options proposées : celle qui expose le
    // plus de langues, pour ne pas masquer un choix disponible ailleurs.
    let reference = ok_infos
        .iter()
        .max_by_key(|(_, i)| ytdlp::metadata::audio_languages(i).len())
        .map(|(_, i)| i)
        .expect("liste non vide");

    println!();
    let selection = select::build_selection(&cli, reference)?;
    theme::info(&select::describe(&selection));
    println!();

    // --- Téléchargements ----------------------------------------------------
    let started = Instant::now();
    download_all(
        &ytdlp,
        &ok_infos,
        &selection,
        &output_dir,
        &cli,
        jobs,
        &bars,
        &mut summary,
    )
    .await;

    summary.print(started.elapsed());

    if let Some(src) = &source_file {
        if let Some(p) = batch::write_failed(src, &summary.failed)? {
            theme::info(&format!("Échecs rejouables : ytd -f {}", p.display()));
        }
    }

    if summary.succeeded > 0 || summary.skipped > 0 {
        theme::info(&format!("Fichiers dans {}", output_dir.display()));
    }

    Ok(summary.failed.is_empty() && !INTERRUPTED.load(Ordering::Relaxed))
}

// ---------------------------------------------------------------------------

async fn bootstrap(force_update: bool, bars: &Bars) -> Result<YtDlp> {
    let mut pb: Option<indicatif::ProgressBar> = None;
    let ytdlp = ytdlp::binary::ensure(force_update, |ev| match ev {
        BootstrapEvent::FirstRun(tag) => {
            bars.note(&format!(
                "{} Premier lancement : installation de yt-dlp {}",
                theme::accent(theme::sym_arrow()),
                theme::dim(&tag)
            ));
        }
        BootstrapEvent::UpdateFound(tag) => {
            bars.note(&format!(
                "{} Mise à jour de yt-dlp vers {}",
                theme::accent(theme::sym_arrow()),
                theme::dim(&tag)
            ));
        }
        BootstrapEvent::UpdateCheckFailed(why) => {
            bars.note(&theme::dim(&format!(
                "Vérification de mise à jour impossible ({why}) — on continue avec la version en cache."
            )));
        }
        BootstrapEvent::DownloadStart { total } => {
            pb = Some(bars.bootstrap(total));
        }
        BootstrapEvent::DownloadProgress { downloaded } => {
            if let Some(p) = &pb {
                p.set_position(downloaded);
            }
        }
        BootstrapEvent::DownloadDone => {
            if let Some(p) = pb.take() {
                p.finish_and_clear();
            }
        }
    })
    .await?;
    Ok(ytdlp)
}

/// Construit la liste finale d'URLs : fichier batch et/ou URL directe, avec
/// développement des playlists en vidéos individuelles.
async fn collect_urls(cli: &Cli, ytdlp: &YtDlp) -> Result<(Vec<String>, Option<PathBuf>)> {
    let mut urls: Vec<String> = Vec::new();
    let mut source_file: Option<PathBuf> = None;

    if let Some(f) = &cli.file {
        let path = config::expand_tilde(f);
        if !path.is_file() {
            bail!("fichier de liens introuvable : {}", path.display());
        }
        let found = batch::read_links(&path)?;
        theme::success(&format!(
            "{} lien(s) trouvé(s) dans {}",
            found.len(),
            path.display()
        ));
        urls.extend(found);
        source_file = Some(path);
    }

    if let Some(u) = &cli.url {
        if !urls.iter().any(|x| x == u) {
            urls.push(u.clone());
        }
    }

    // Développement des playlists.
    let mut expanded: Vec<String> = Vec::new();
    for url in urls {
        if !batch::is_playlist(&url) {
            expanded.push(url);
            continue;
        }
        match ytdlp.playlist_entries(&url).await {
            Ok(info) => {
                let entries = info.entries.unwrap_or_default();
                if entries.is_empty() {
                    expanded.push(url);
                    continue;
                }
                theme::success(&format!("Playlist développée : {} vidéos", entries.len()));
                for e in entries {
                    if let Some(u) = entry_url(&e) {
                        if !expanded.contains(&u) {
                            expanded.push(u);
                        }
                    }
                }
            }
            Err(e) => {
                theme::warning(&format!("Playlist illisible ({e}), traitée comme une vidéo."));
                expanded.push(url);
            }
        }
    }

    Ok((expanded, source_file))
}

fn entry_url(e: &ytdlp::metadata::PlaylistEntry) -> Option<String> {
    if let Some(u) = &e.url {
        if u.starts_with("http") {
            return Some(u.clone());
        }
    }
    e.id
        .as_ref()
        .map(|id| format!("https://www.youtube.com/watch?v={id}"))
}

/// Récupère les métadonnées de toutes les URLs en parallèle.
async fn fetch_metadata(
    ytdlp: &Arc<YtDlp>,
    urls: &[String],
) -> Vec<(String, Result<VideoInfo>)> {
    let pb = indicatif::ProgressBar::new(urls.len() as u64);
    pb.set_style(
        indicatif::ProgressStyle::with_template("{spinner} Analyse {pos}/{len}")
            .expect("template valide"),
    );
    pb.enable_steady_tick(std::time::Duration::from_millis(90));

    // 8 requêtes simultanées : au-delà, YouTube commence à throttler.
    let results: Vec<(String, Result<VideoInfo>)> = futures::stream::iter(urls.iter().cloned())
        .map(|url| {
            let ytdlp = Arc::clone(ytdlp);
            let pb = pb.clone();
            async move {
                let r = ytdlp.metadata(&url).await;
                pb.inc(1);
                (url, r)
            }
        })
        .buffered(8)
        .collect()
        .await;

    pb.finish_and_clear();
    results
}

#[allow(clippy::too_many_arguments)]
async fn download_all(
    ytdlp: &Arc<YtDlp>,
    infos: &[(String, VideoInfo)],
    selection: &Selection,
    output_dir: &Path,
    cli: &Cli,
    jobs: usize,
    bars: &Bars,
    summary: &mut Summary,
) {
    let bytes = Arc::new(AtomicU64::new(0));

    let results: Vec<(String, String, bool, bool, Result<ytdlp::Outcome>)> =
        futures::stream::iter(infos.iter().cloned())
            .map(|(url, info)| {
                let ytdlp = Arc::clone(ytdlp);
                let sel = adapt_selection(selection, &info);
                let lang_missing = sel.lang != selection.lang;
                let title = info.title.clone().unwrap_or_else(|| info.id.clone());
                let dir = output_dir.to_path_buf();
                let fragments = cli.fragments;
                let bytes = Arc::clone(&bytes);
                let mut task = bars.add(&title);

                async move {
                    if INTERRUPTED.load(Ordering::Relaxed) {
                        task.finish_err("annulé");
                        return (url, title, lang_missing, false, Err(anyhow::anyhow!("annulé")));
                    }

                    let (mut res, mut total_bytes) =
                        attempt(&ytdlp, &url, &sel, &dir, fragments, &mut task).await;

                    // Les sous-titres sont un bonus : une piste indisponible ou
                    // rate-limitée fait échouer yt-dlp en entier et coûterait la
                    // vidéo. On réessaie une fois sans eux plutôt que de la perdre.
                    let mut subs_dropped = false;
                    if res.is_err() && !sel.sub_langs.is_empty() {
                        let mut fallback = sel.clone();
                        fallback.sub_langs.clear();
                        fallback.subs_include_auto = false;
                        let (r2, b2) =
                            attempt(&ytdlp, &url, &fallback, &dir, fragments, &mut task).await;
                        if r2.is_ok() {
                            subs_dropped = true;
                            res = r2;
                            total_bytes = b2;
                        }
                    }

                    match &res {
                        Ok(o) if o.already_downloaded => task.finish_ok("déjà présent"),
                        Ok(o) => {
                            bytes.fetch_add(total_bytes, Ordering::Relaxed);
                            // Le nom réel diffère souvent du titre (troncature,
                            // extension finale) : on montre ce qui est sur disque.
                            let label = match o.file_name() {
                                Some(n) => theme::truncate(&n, 52),
                                None => "terminé".to_string(),
                            };
                            if subs_dropped {
                                task.finish_ok(&format!("{label} (sans sous-titres)"));
                            } else {
                                task.finish_ok(&label);
                            }
                        }
                        Err(e) => task.finish_err(&e.to_string()),
                    }
                    (url, title, lang_missing, subs_dropped, res)
                }
            })
            .buffer_unordered(jobs)
            .collect()
            .await;

    for (url, title, lang_missing, subs_dropped, res) in results {
        match res {
            Ok(o) if o.already_downloaded => summary.skipped += 1,
            Ok(_) => {
                summary.succeeded += 1;
                if lang_missing {
                    summary.lang_fallbacks.push(title.clone());
                }
                if subs_dropped {
                    summary.subs_dropped.push(title);
                }
            }
            Err(e) => summary.failed.push((url, e.to_string())),
        }
    }
    summary.bytes = bytes.load(Ordering::Relaxed);
}

/// Une tentative de téléchargement. Renvoie le résultat et le volume téléchargé.
///
/// Une vidéo arrive en plusieurs flux (vidéo puis audio) : on somme les flux
/// terminés, sinon le total ne refléterait que le dernier.
async fn attempt(
    ytdlp: &YtDlp,
    url: &str,
    sel: &Selection,
    dir: &Path,
    fragments: usize,
    task: &mut ui::bars::Task,
) -> (Result<ytdlp::Outcome>, u64) {
    let mut finished_bytes: u64 = 0;
    let mut current_stream: u64 = 0;
    let res = ytdlp
        .download(url, sel, dir, fragments, |ev| {
            match &ev {
                ytdlp::ProgressEvent::Download(d) => current_stream = d.downloaded,
                ytdlp::ProgressEvent::StreamFinished => {
                    finished_bytes += current_stream;
                    current_stream = 0;
                }
                _ => {}
            }
            task.apply(&ev);
        })
        .await;
    (res, finished_bytes + current_stream)
}

/// Ajuste la sélection à une vidéo donnée.
///
/// En batch, les préférences sont demandées une fois puis appliquées à tout le
/// lot ; si une vidéo n'a pas la langue choisie, on retombe silencieusement sur
/// sa piste par défaut plutôt que d'échouer. Le fait est signalé dans le résumé.
fn adapt_selection(base: &Selection, info: &VideoInfo) -> Selection {
    let mut sel = base.clone();
    if let Some(wanted) = &base.lang {
        let langs = ytdlp::metadata::audio_languages(info);
        let available = langs
            .iter()
            .any(|l| l.code.eq_ignore_ascii_case(wanted) || l.code.starts_with(wanted.as_str()));
        if !available {
            sel.lang = None;
        }
    }
    sel
}

/// Se résout au premier Ctrl-C. Un second Ctrl-C sort immédiatement, au cas où
/// l'arrêt propre resterait coincé.
async fn shutdown_signal() {
    if tokio::signal::ctrl_c().await.is_err() {
        // Impossible d'installer le handler : on ne déclenche jamais l'arrêt
        // plutôt que de l'annoncer à tort.
        std::future::pending::<()>().await;
    }
    eprintln!("\n{} Interruption, arrêt en cours…", theme::warn("!"));
    tokio::spawn(async {
        if tokio::signal::ctrl_c().await.is_ok() {
            eprintln!("{} Arrêt forcé.", theme::err("!"));
            std::process::exit(130);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn info_with_langs(langs: &[&str]) -> VideoInfo {
        VideoInfo {
            id: "x".into(),
            title: Some("t".into()),
            duration: None,
            uploader: None,
            channel: None,
            formats: langs
                .iter()
                .map(|l| ytdlp::metadata::Format {
                    vcodec: Some("none".into()),
                    acodec: Some("mp4a".into()),
                    abr: Some(128.0),
                    language: Some((*l).to_string()),
                    ..Default::default()
                })
                .collect(),
            subtitles: HashMap::new(),
            automatic_captions: HashMap::new(),
            entries: None,
        }
    }

    #[test]
    fn langue_disponible_est_conservee() {
        let base = Selection { lang: Some("fr".into()), ..Default::default() };
        let sel = adapt_selection(&base, &info_with_langs(&["fr", "en"]));
        assert_eq!(sel.lang.as_deref(), Some("fr"));
    }

    #[test]
    fn langue_absente_retombe_sur_le_defaut() {
        let base = Selection { lang: Some("fr".into()), ..Default::default() };
        let sel = adapt_selection(&base, &info_with_langs(&["en", "es"]));
        assert_eq!(sel.lang, None, "on ne doit pas échouer, juste retomber au défaut");
    }

    #[test]
    fn variante_regionale_compte_comme_disponible() {
        let base = Selection { lang: Some("pt".into()), ..Default::default() };
        let sel = adapt_selection(&base, &info_with_langs(&["pt-BR"]));
        assert_eq!(sel.lang.as_deref(), Some("pt"));
    }

    #[test]
    fn url_d_entree_de_playlist_depuis_l_id() {
        let e = ytdlp::metadata::PlaylistEntry { id: Some("abc".into()), url: None };
        assert_eq!(
            entry_url(&e).as_deref(),
            Some("https://www.youtube.com/watch?v=abc")
        );
    }
}
