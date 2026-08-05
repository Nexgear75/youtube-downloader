//! Définition des arguments en ligne de commande.

use std::path::PathBuf;

use clap::Parser;

#[derive(Debug, Parser)]
#[command(
    name = "ytd",
    version,
    about = "Télécharge des vidéos YouTube avec sélection interactive de la langue et de la qualité",
    long_about = None,
    after_help = "EXEMPLES:\n  \
        ytd https://youtu.be/xxxx                  Mode interactif\n  \
        ytd https://youtu.be/xxxx -o ~/Movies      Choisir le dossier de sortie\n  \
        ytd -f liens.md -j 5                       Batch, 5 téléchargements en parallèle\n  \
        ytd https://youtu.be/xxxx -q 1080 -l fr    Non-interactif\n  \
        ytd https://youtu.be/xxxx -x               Audio seulement"
)]
pub struct Cli {
    /// URL de la vidéo ou de la playlist à télécharger.
    #[arg(value_name = "URL")]
    pub url: Option<String>,

    /// Fichier .txt ou .md contenant plusieurs liens (un par ligne, markdown accepté).
    #[arg(short = 'f', long = "file", value_name = "PATH")]
    pub file: Option<PathBuf>,

    /// Dossier de sortie (défaut : config puis dossier courant).
    #[arg(short = 'o', long = "output", value_name = "DIR")]
    pub output: Option<PathBuf>,

    /// Qualité vidéo : best, 2160, 1440, 1080, 720, 480, 360, worst, audio.
    #[arg(short = 'q', long = "quality", value_name = "SPEC")]
    pub quality: Option<String>,

    /// Code de la langue audio (ex. fr, en, es). Saute le prompt de langue.
    #[arg(short = 'l', long = "lang", value_name = "CODE")]
    pub lang: Option<String>,

    /// Débit audio cible en kbps (ex. 128). Saute le prompt de qualité audio.
    #[arg(long = "audio-quality", value_name = "KBPS")]
    pub audio_quality: Option<u32>,

    /// Télécharge/embarque les sous-titres. Sans valeur : sélection interactive.
    /// Avec valeur : liste de codes séparés par des virgules (ex. --subs fr,en).
    #[arg(long = "subs", value_name = "LANGS", num_args = 0..=1, default_missing_value = "")]
    pub subs: Option<String>,

    /// Écrit les sous-titres dans des fichiers .srt séparés au lieu de les embarquer.
    #[arg(long = "subs-external", requires = "subs")]
    pub subs_external: bool,

    /// Nombre de téléchargements simultanés en mode batch.
    #[arg(short = 'j', long = "jobs", value_name = "N")]
    pub jobs: Option<usize>,

    /// Extrait uniquement l'audio (m4a).
    #[arg(short = 'x', long = "audio-only", conflicts_with = "quality")]
    pub audio_only: bool,

    /// Accepte tous les défauts sans poser de question.
    #[arg(short = 'y', long = "yes")]
    pub yes: bool,

    /// Force la mise à jour du binaire yt-dlp puis quitte (si aucune URL n'est fournie).
    #[arg(long = "update")]
    pub update: bool,

    /// Persiste le dossier de sortie par défaut dans la config, puis quitte.
    #[arg(long = "set-default-output", value_name = "DIR")]
    pub set_default_output: Option<PathBuf>,

    /// Affiche la sortie brute de yt-dlp (diagnostic).
    #[arg(short = 'v', long = "verbose")]
    pub verbose: bool,

    /// Désactive les couleurs.
    #[arg(long = "no-color")]
    pub no_color: bool,

    /// Nombre de fragments téléchargés en parallèle par vidéo (perf).
    #[arg(long = "fragments", value_name = "N", default_value_t = 8)]
    pub fragments: usize,
}

impl Cli {
    /// Vrai si l'on ne doit poser aucune question (flag `--yes` ou stdin non interactif).
    pub fn non_interactive(&self) -> bool {
        self.yes || !std::io::IsTerminal::is_terminal(&std::io::stdin())
    }
}
