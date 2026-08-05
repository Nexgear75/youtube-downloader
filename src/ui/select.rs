//! Prompts interactifs adaptatifs.
//!
//! Principe directeur : **on ne demande que ce qui a plusieurs choix réels.**
//! Une vidéo mono-langue ne déclenche aucune question de langue ; un flag CLI
//! correspondant court-circuite le prompt associé.

use anyhow::Result;
use inquire::{MultiSelect, Select};

use crate::cli::Cli;
use crate::ui::theme;
use crate::ytdlp::metadata::{
    self, human_duration, human_size, AudioLang, VideoInfo, VideoQuality,
};
use crate::ytdlp::Selection;

/// Choix « qualité vidéo » présenté à l'utilisateur.
#[derive(Debug, Clone)]
enum QualityChoice {
    Best,
    Height(VideoQuality),
    AudioOnly,
}

impl std::fmt::Display for QualityChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            QualityChoice::Best => write!(f, "Meilleure qualité disponible"),
            QualityChoice::AudioOnly => write!(f, "Audio seulement (m4a)"),
            QualityChoice::Height(q) => {
                let mut s = format!("{}p", q.height);
                if let Some(fps) = q.fps {
                    if fps.round() > 30.0 {
                        s.push_str(&format!("{}", fps.round() as u32));
                    }
                }
                let mut tags: Vec<String> = Vec::new();
                if let Some(c) = &q.codec {
                    tags.push(c.clone());
                }
                if q.hdr {
                    tags.push("HDR".into());
                }
                if let Some(sz) = q.size {
                    tags.push(format!("~{}", human_size(sz)));
                }
                if tags.is_empty() {
                    write!(f, "{s}")
                } else {
                    write!(f, "{s}  ·  {}", tags.join(" · "))
                }
            }
        }
    }
}

/// Wrapper d'affichage pour une langue audio.
#[derive(Debug, Clone)]
struct LangChoice(AudioLang);

impl std::fmt::Display for LangChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let l = &self.0;
        write!(f, "{}", l.label)?;
        if l.is_original {
            write!(f, " (originale)")?;
        }
        if let Some(abr) = l.best_abr {
            write!(f, "  ·  {} kbps", abr.round() as u32)?;
        }
        write!(f, "  {}", theme::dim(&format!("[{}]", l.code)))
    }
}

#[derive(Debug, Clone)]
struct SubChoice {
    code: String,
    label: String,
    auto: bool,
}

impl std::fmt::Display for SubChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.auto {
            write!(f, "{} {}", self.label, theme::dim("(auto-généré)"))
        } else {
            write!(f, "{}", self.label)
        }
    }
}

/// Affiche l'en-tête d'une vidéo.
pub fn show_video_header(info: &VideoInfo) {
    let title = info.title.as_deref().unwrap_or("(sans titre)");
    theme::header(&theme::truncate(title, 78));
    let mut bits: Vec<String> = Vec::new();
    if let Some(ch) = info.channel.as_deref().or(info.uploader.as_deref()) {
        bits.push(ch.to_string());
    }
    if let Some(d) = info.duration {
        bits.push(human_duration(d));
    }
    if !bits.is_empty() {
        theme::info(&bits.join("  ·  "));
    }
}

/// Construit la sélection en posant uniquement les questions nécessaires.
///
/// `info` sert de référence pour les options disponibles. En mode batch, on
/// passe la vidéo la plus riche du lot et le résultat est réutilisé pour toutes.
pub fn build_selection(cli: &Cli, info: &VideoInfo) -> Result<Selection> {
    let mut sel = Selection {
        audio_only: cli.audio_only || cli.quality.as_deref() == Some("audio"),
        subs_external: cli.subs_external,
        ..Default::default()
    };

    let langs = metadata::audio_languages(info);
    sel.lang = choose_language(cli, &langs)?;

    if !sel.audio_only {
        sel.max_height = choose_video_quality(cli, info, &mut sel.audio_only)?;
    }

    sel.audio_kbps = choose_audio_quality(cli, info, sel.lang.as_deref())?;

    let subs = choose_subtitles(cli, info)?;
    sel.subs_include_auto = subs.iter().any(|(_, auto)| *auto);
    sel.sub_langs = subs.into_iter().map(|(code, _)| code).collect();

    Ok(sel)
}

fn choose_language(cli: &Cli, langs: &[AudioLang]) -> Result<Option<String>> {
    // Le flag l'emporte toujours sur le prompt.
    if let Some(l) = &cli.lang {
        return Ok(Some(l.clone()));
    }
    // Cœur du comportement adaptatif : pas de choix réel, pas de question.
    if langs.len() < 2 {
        return Ok(langs.first().and_then(|l| {
            (l.code != "und").then(|| l.code.clone())
        }));
    }
    if cli.non_interactive() {
        // La liste est déjà triée : la piste originale est en tête.
        return Ok(langs.first().map(|l| l.code.clone()));
    }

    let options: Vec<LangChoice> = langs.iter().cloned().map(LangChoice).collect();
    let answer = Select::new("Langue audio", options)
        .with_help_message("↑↓ pour naviguer, Entrée pour valider, tapez pour filtrer")
        .prompt()?;
    Ok(Some(answer.0.code))
}

fn choose_video_quality(
    cli: &Cli,
    info: &VideoInfo,
    audio_only: &mut bool,
) -> Result<Option<u32>> {
    if let Some(q) = &cli.quality {
        return Ok(parse_quality_spec(q));
    }

    let qualities = metadata::video_qualities(info);
    if qualities.is_empty() {
        // Rien à proposer (vidéo audio-only, ou formats muxés uniquement).
        return Ok(None);
    }
    if cli.non_interactive() {
        return Ok(None); // meilleure disponible
    }

    let mut options: Vec<QualityChoice> = vec![QualityChoice::Best];
    options.extend(qualities.into_iter().map(QualityChoice::Height));
    options.push(QualityChoice::AudioOnly);

    let answer = Select::new("Qualité vidéo", options)
        .with_page_size(12)
        .with_help_message("↑↓ pour naviguer, Entrée pour valider, tapez pour filtrer")
        .prompt()?;

    Ok(match answer {
        QualityChoice::Best => None,
        QualityChoice::AudioOnly => {
            *audio_only = true;
            None
        }
        QualityChoice::Height(q) => Some(q.height),
    })
}

fn choose_audio_quality(cli: &Cli, info: &VideoInfo, lang: Option<&str>) -> Result<Option<u32>> {
    if let Some(k) = cli.audio_quality {
        return Ok(Some(k));
    }
    let rates = metadata::audio_bitrates(info, lang);
    // Même règle adaptative : un seul débit disponible, aucune question.
    if rates.len() < 2 || cli.non_interactive() {
        return Ok(None);
    }

    #[derive(Clone)]
    struct Rate(Option<u32>);
    impl std::fmt::Display for Rate {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self.0 {
                None => write!(f, "Meilleure qualité audio"),
                Some(k) => write!(f, "{k} kbps"),
            }
        }
    }

    let mut options = vec![Rate(None)];
    options.extend(rates.into_iter().map(|r| Rate(Some(r))));

    let answer = Select::new("Qualité audio", options)
        .with_help_message("↑↓ pour naviguer, Entrée pour valider")
        .prompt()?;
    Ok(answer.0)
}

/// Renvoie les pistes retenues sous forme `(code_yt-dlp, auto_généré)`.
fn choose_subtitles(cli: &Cli, info: &VideoInfo) -> Result<Vec<(String, bool)>> {
    let Some(spec) = &cli.subs else {
        return Ok(Vec::new()); // étape sautée par défaut
    };

    // `--subs fr,en` : liste explicite, pas de prompt. Les codes sont résolus
    // contre ce qui existe vraiment (`fr` peut n'exister qu'en `fr-en`).
    if !spec.is_empty() {
        let mut out = Vec::new();
        for wanted in spec.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            match metadata::resolve_subtitle_code(info, wanted) {
                Some(resolved) => out.push(resolved),
                None => theme::warning(&format!("Aucun sous-titre « {wanted} » sur cette vidéo.")),
            }
        }
        return Ok(out);
    }

    let tracks = metadata::subtitle_tracks(info);
    if tracks.is_empty() {
        theme::warning("Aucun sous-titre disponible pour cette vidéo.");
        return Ok(Vec::new());
    }
    if cli.non_interactive() {
        // Sans interaction possible, on prend les pistes manuelles (meilleures).
        return Ok(tracks
            .into_iter()
            .filter(|(_, _, auto)| !auto)
            .map(|(c, _, auto)| (c, auto))
            .collect());
    }

    let options: Vec<SubChoice> = tracks
        .into_iter()
        .map(|(code, label, auto)| SubChoice { code, label, auto })
        .collect();

    let answer = MultiSelect::new("Sous-titres", options)
        .with_page_size(12)
        .with_help_message("Espace pour cocher, Entrée pour valider, tapez pour filtrer")
        .prompt()?;
    Ok(answer.into_iter().map(|s| (s.code, s.auto)).collect())
}

/// Traduit `--quality` en hauteur max. `best`/`audio` renvoient `None` : le
/// premier parce qu'il n'y a pas de plafond, le second parce que la contrainte
/// est portée par `audio_only`.
pub fn parse_quality_spec(spec: &str) -> Option<u32> {
    let s = spec.trim().to_ascii_lowercase();
    match s.as_str() {
        "best" | "max" | "audio" | "" => None,
        "worst" | "min" => Some(144),
        other => other
            .trim_end_matches('p')
            .parse::<u32>()
            .ok()
            .filter(|h| *h > 0),
    }
}

/// Résume la sélection retenue, pour que l'utilisateur voie ce qui part.
pub fn describe(sel: &Selection) -> String {
    let mut bits: Vec<String> = Vec::new();
    if sel.audio_only {
        bits.push("audio seul (m4a)".into());
    } else {
        bits.push(match sel.max_height {
            Some(h) => format!("{h}p max"),
            None => "meilleure qualité".into(),
        });
    }
    if let Some(l) = &sel.lang {
        bits.push(format!("langue {}", metadata::language_label(l)));
    }
    if let Some(k) = sel.audio_kbps {
        bits.push(format!("audio ≤{k} kbps"));
    }
    if !sel.sub_langs.is_empty() {
        let mode = if sel.subs_external { "srt" } else { "embarqués" };
        bits.push(format!("sous-titres {} ({mode})", sel.sub_langs.join(", ")));
    }
    bits.join("  ·  ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specs_de_qualite() {
        assert_eq!(parse_quality_spec("1080"), Some(1080));
        assert_eq!(parse_quality_spec("1080p"), Some(1080));
        assert_eq!(parse_quality_spec("  720P "), Some(720));
        assert_eq!(parse_quality_spec("best"), None);
        assert_eq!(parse_quality_spec("audio"), None);
        assert_eq!(parse_quality_spec("worst"), Some(144));
        assert_eq!(parse_quality_spec("n'importe quoi"), None);
        assert_eq!(parse_quality_spec("0"), None);
    }

    #[test]
    fn description_lisible() {
        let sel = Selection {
            lang: Some("fr".into()),
            max_height: Some(1080),
            sub_langs: vec!["en".into()],
            ..Default::default()
        };
        let d = describe(&sel);
        assert!(d.contains("1080p max"));
        assert!(d.contains("Français"));
        assert!(d.contains("embarqués"));
    }

    #[test]
    fn description_audio_seul() {
        let sel = Selection { audio_only: true, ..Default::default() };
        assert!(describe(&sel).contains("audio seul"));
    }
}
