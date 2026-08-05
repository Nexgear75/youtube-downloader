//! Barres de progression multi-lignes et résumé final.

use std::time::Duration;

use indicatif::{MultiProgress, ProgressBar, ProgressStyle};

use crate::ui::theme;
use crate::ytdlp::metadata::human_size;
use crate::ytdlp::ProgressEvent;

const TICK: Duration = Duration::from_millis(90);

fn bar_template() -> &'static str {
    if theme::enabled() {
        "{spinner:.cyan} {prefix} [{bar:28.cyan/blue}] {percent:>3}% {msg}"
    } else {
        "{prefix} [{bar:28}] {percent:>3}% {msg}"
    }
}

fn spinner_template() -> &'static str {
    if theme::enabled() {
        "{spinner:.yellow} {prefix} {msg}"
    } else {
        "{prefix} {msg}"
    }
}

/// Gère l'ensemble des barres actives.
pub struct Bars {
    multi: MultiProgress,
}

impl Bars {
    pub fn new() -> Self {
        Self { multi: MultiProgress::new() }
    }

    /// Crée une barre pour une vidéo. `label` est tronqué pour ne pas casser
    /// l'alignement quand plusieurs barres coexistent.
    pub fn add(&self, label: &str) -> Task {
        let pb = self.multi.add(ProgressBar::new(0));
        pb.set_style(
            ProgressStyle::with_template(bar_template())
                .expect("template de barre valide")
                .progress_chars("━━╸"),
        );
        pb.set_prefix(theme::title(&format!("{:<34}", theme::truncate(label, 34))));
        pb.enable_steady_tick(TICK);
        Task { pb, phase: Phase::Video, total_bytes: 0 }
    }

    /// Une ligne de texte insérée au-dessus des barres sans les perturber.
    pub fn note(&self, text: &str) {
        let _ = self.multi.println(text);
    }

    /// Barre autonome pour le téléchargement du binaire yt-dlp.
    pub fn bootstrap(&self, total: Option<u64>) -> ProgressBar {
        let pb = self.multi.add(match total {
            Some(t) => ProgressBar::new(t),
            None => ProgressBar::new_spinner(),
        });
        if total.is_some() {
            pb.set_style(
                ProgressStyle::with_template(bar_template())
                    .expect("template valide")
                    .progress_chars("━━╸"),
            );
        } else {
            pb.set_style(ProgressStyle::with_template(spinner_template()).expect("template valide"));
        }
        pb.set_prefix(theme::title("Installation de yt-dlp"));
        pb.enable_steady_tick(TICK);
        pb
    }
}

impl Default for Bars {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Video,
    Audio,
    Post,
}

impl Phase {
    fn label(self) -> &'static str {
        match self {
            Phase::Video => "vidéo",
            Phase::Audio => "audio",
            Phase::Post => "traitement",
        }
    }
}

/// Une barre associée à un téléchargement.
pub struct Task {
    pb: ProgressBar,
    phase: Phase,
    total_bytes: u64,
}

impl Task {
    /// Applique un événement de progression à la barre.
    pub fn apply(&mut self, ev: &ProgressEvent) {
        match ev {
            ProgressEvent::Download(d) => {
                // yt-dlp télécharge la vidéo puis l'audio en deux passes ; on
                // le détecte via le vcodec du flux courant plutôt que de
                // supposer un ordre.
                self.phase = if d.is_video { Phase::Video } else { Phase::Audio };
                // La longueur est ajustée avant la position : sinon la bascule
                // vidéo→audio affiche brièvement la position du flux précédent
                // rapportée à l'ancienne longueur.
                if let Some(total) = d.total {
                    if total != self.total_bytes {
                        self.total_bytes = total;
                        self.pb.set_length(total);
                    }
                }
                self.pb.set_position(d.downloaded);
                self.pb.set_message(self.status_text(d.speed, d.eta, d.downloaded, d.total));
            }
            ProgressEvent::StreamFinished => {
                if self.total_bytes > 0 {
                    self.pb.set_position(self.total_bytes);
                }
            }
            ProgressEvent::PostProcess { name } => {
                if self.phase != Phase::Post {
                    self.phase = Phase::Post;
                    self.pb.set_style(
                        ProgressStyle::with_template(spinner_template())
                            .expect("template valide"),
                    );
                }
                let human = match name.as_str() {
                    "Merger" => "fusion vidéo + audio".to_string(),
                    "EmbedThumbnail" => "miniature".to_string(),
                    "EmbedSubtitle" => "sous-titres".to_string(),
                    "Metadata" | "FFmpegMetadata" => "métadonnées".to_string(),
                    "ExtractAudio" | "FFmpegExtractAudio" => "extraction audio".to_string(),
                    "" => "post-traitement".to_string(),
                    other => other.to_string(),
                };
                self.pb.set_message(theme::dim(&human));
            }
            ProgressEvent::AlreadyDownloaded => {
                self.pb.set_message(theme::dim("déjà présent"));
            }
            _ => {}
        }
    }

    fn status_text(
        &self,
        speed: Option<f64>,
        eta: Option<u64>,
        done: u64,
        total: Option<u64>,
    ) -> String {
        let mut bits: Vec<String> = vec![theme::dim(self.phase.label())];
        match total {
            Some(t) => bits.push(format!("{} / {}", human_size(done), human_size(t))),
            None => bits.push(human_size(done)),
        }
        if let Some(s) = speed.filter(|s| *s > 0.0) {
            bits.push(format!("{}/s", human_size(s as u64)));
        }
        if let Some(e) = eta {
            bits.push(format!("ETA {}", fmt_eta(e)));
        }
        bits.join("  ")
    }

    pub fn finish_ok(self, text: &str) {
        self.pb.set_style(
            ProgressStyle::with_template("{prefix} {msg}").expect("template valide"),
        );
        self.pb
            .finish_with_message(format!("{} {}", theme::ok(theme::sym_ok()), theme::dim(text)));
    }

    pub fn finish_err(self, text: &str) {
        self.pb.set_style(
            ProgressStyle::with_template("{prefix} {msg}").expect("template valide"),
        );
        self.pb
            .finish_with_message(format!("{} {}", theme::err(theme::sym_err()), text));
    }
}

fn fmt_eta(secs: u64) -> String {
    if secs >= 3600 {
        format!("{}h{:02}", secs / 3600, (secs % 3600) / 60)
    } else if secs >= 60 {
        format!("{}m{:02}s", secs / 60, secs % 60)
    } else {
        format!("{secs}s")
    }
}

/// Bilan d'un lot de téléchargements.
#[derive(Debug, Default)]
pub struct Summary {
    pub succeeded: usize,
    pub failed: Vec<(String, String)>,
    pub skipped: usize,
    pub bytes: u64,
    /// Vidéos où la langue demandée n'existait pas.
    pub lang_fallbacks: Vec<String>,
    /// Vidéos récupérées au second essai, sans leurs sous-titres.
    pub subs_dropped: Vec<String>,
}

impl Summary {
    pub fn print(&self, elapsed: Duration) {
        println!();
        let total = self.succeeded + self.failed.len() + self.skipped;
        if total > 1 {
            let mut bits = vec![theme::ok(&format!(
                "{} {} réussi(s)",
                theme::sym_ok(),
                self.succeeded
            ))];
            if self.skipped > 0 {
                bits.push(theme::dim(&format!("{} déjà présent(s)", self.skipped)));
            }
            if !self.failed.is_empty() {
                bits.push(theme::err(&format!(
                    "{} {} échec(s)",
                    theme::sym_err(),
                    self.failed.len()
                )));
            }
            println!("{}", bits.join("   "));
        }

        if self.bytes > 0 {
            theme::info(&format!(
                "{} téléchargés en {}",
                human_size(self.bytes),
                fmt_eta(elapsed.as_secs())
            ));
        }

        if !self.lang_fallbacks.is_empty() {
            theme::warning(&format!(
                "Langue demandée indisponible sur {} vidéo(s), piste par défaut utilisée :",
                self.lang_fallbacks.len()
            ));
            for t in self.lang_fallbacks.iter().take(5) {
                theme::info(&theme::truncate(t, 70));
            }
        }

        if !self.subs_dropped.is_empty() {
            theme::warning(&format!(
                "Sous-titres indisponibles sur {} vidéo(s) : téléchargées sans eux.",
                self.subs_dropped.len()
            ));
            for t in self.subs_dropped.iter().take(5) {
                theme::info(&theme::truncate(t, 70));
            }
        }

        if !self.failed.is_empty() {
            println!();
            theme::failure("Échecs :");
            for (url, why) in &self.failed {
                eprintln!("  {} {}", theme::dim(&theme::truncate(url, 60)), why);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatage_eta() {
        assert_eq!(fmt_eta(45), "45s");
        assert_eq!(fmt_eta(90), "1m30s");
        assert_eq!(fmt_eta(3725), "1h02");
    }
}
