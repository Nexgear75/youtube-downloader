//! Intégration avec le binaire yt-dlp : bootstrap, métadonnées, téléchargement.

pub mod binary;
pub mod command;
pub mod metadata;
pub mod progress;

use std::path::{Path, PathBuf};
use std::process::Stdio;

use anyhow::{Context, Result};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

pub use binary::{BootstrapEvent, YtDlp};
pub use command::Selection;
pub use metadata::VideoInfo;
pub use progress::Event as ProgressEvent;

use crate::error::{classify, YtdError};

/// Nombre maximum de lignes de bruit conservées pour le diagnostic.
/// Au-delà, on garde les plus récentes : c'est là que se trouve l'erreur.
const NOISE_BUFFER: usize = 60;

impl YtDlp {
    fn command(&self) -> Command {
        let mut c = Command::new(&self.path);
        c.kill_on_drop(true);
        c
    }

    /// Récupère les métadonnées d'une URL (vidéo unique).
    pub async fn metadata(&self, url: &str) -> Result<VideoInfo> {
        self.metadata_inner(url, false).await
    }

    /// Récupère la liste des vidéos d'une playlist sans résoudre chaque entrée.
    pub async fn playlist_entries(&self, url: &str) -> Result<VideoInfo> {
        self.metadata_inner(url, true).await
    }

    async fn metadata_inner(&self, url: &str, flat: bool) -> Result<VideoInfo> {
        let out = self
            .command()
            .args(command::metadata_args(url, flat))
            .stdin(Stdio::null())
            .output()
            .await
            .with_context(|| format!("exécution de {}", self.path.display()))?;

        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(classify(&stderr).into());
        }

        let stdout = String::from_utf8_lossy(&out.stdout);
        let trimmed = stdout.trim();
        if trimmed.is_empty() {
            return Err(YtdError::Other("yt-dlp n'a renvoyé aucune métadonnée".into()).into());
        }
        serde_json::from_str::<VideoInfo>(trimmed)
            .context("le JSON renvoyé par yt-dlp est illisible")
    }

    /// Lance un téléchargement et diffuse les événements de progression.
    ///
    /// `on_event` est appelé à chaque ligne exploitable. En cas d'échec, le
    /// bruit accumulé sert à produire un message d'erreur compréhensible.
    pub async fn download<F>(
        &self,
        url: &str,
        sel: &Selection,
        output_dir: &Path,
        fragments: usize,
        mut on_event: F,
    ) -> Result<Outcome>
    where
        F: FnMut(ProgressEvent),
    {
        let mut child = self
            .command()
            .args(command::download_args(url, sel, output_dir, fragments))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("lancement de {}", self.path.display()))?;

        let stdout = child.stdout.take().expect("stdout demandé");
        let stderr = child.stderr.take().expect("stderr demandé");

        // stderr est drainé en parallèle : sans ça, un pipe plein bloquerait
        // yt-dlp et le téléchargement se figerait sans explication.
        let stderr_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                push_capped(&mut buf, line, NOISE_BUFFER);
            }
            buf
        });

        let mut noise: Vec<String> = Vec::new();
        let mut destination: Option<PathBuf> = None;
        let mut already = false;

        let mut lines = BufReader::new(stdout).lines();
        while let Some(line) = lines.next_line().await? {
            let ev = progress::parse_line(&line);
            match &ev {
                ProgressEvent::Noise(n) => {
                    push_capped(&mut noise, n.clone(), NOISE_BUFFER);
                    continue; // le bruit ne remonte pas à l'UI
                }
                ProgressEvent::Destination(p) => destination = Some(PathBuf::from(p)),
                ProgressEvent::AlreadyDownloaded => already = true,
                _ => {}
            }
            on_event(ev);
        }

        let status = child.wait().await.context("attente de yt-dlp")?;
        let stderr_lines = stderr_task.await.unwrap_or_default();

        if !status.success() {
            let mut combined = stderr_lines.join("\n");
            if combined.trim().is_empty() {
                combined = noise.join("\n");
            }
            return Err(classify(&combined).into());
        }

        Ok(Outcome { destination, already_downloaded: already })
    }
}

#[derive(Debug, Clone, Default)]
pub struct Outcome {
    /// Chemin du fichier produit, quand yt-dlp l'a annoncé.
    pub destination: Option<PathBuf>,
    /// Le fichier existait déjà.
    pub already_downloaded: bool,
}

impl Outcome {
    /// Nom du fichier final, pour affichage.
    pub fn file_name(&self) -> Option<String> {
        self.destination
            .as_ref()?
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
    }
}

/// Ajoute une ligne à un tampon borné, en évinçant la plus ancienne.
fn push_capped(buf: &mut Vec<String>, line: String, cap: usize) {
    if buf.len() == cap {
        buf.remove(0);
    }
    buf.push(line);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tampon_borne_garde_les_lignes_recentes() {
        let mut buf = Vec::new();
        for i in 0..10 {
            push_capped(&mut buf, i.to_string(), 3);
        }
        assert_eq!(buf, vec!["7", "8", "9"], "les lignes récentes sont conservées");
    }
}
