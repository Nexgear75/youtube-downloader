//! Préférences persistées dans `~/.config/ytd/config.toml`.
//!
//! Tout est optionnel : le fichier n'est créé que si l'utilisateur demande
//! explicitement à persister un réglage (`--set-default-output`).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Dossier de sortie par défaut.
    pub output_dir: Option<PathBuf>,
    /// Nombre de téléchargements parallèles en mode batch.
    pub jobs: Option<usize>,
    /// Langue audio préférée (code ISO, ex. `fr`).
    pub preferred_lang: Option<String>,
    /// Qualité vidéo préférée (`best`, `1080`, ...).
    pub preferred_quality: Option<String>,
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        Ok(paths::config_dir()?.join("config.toml"))
    }

    /// Charge la config. Un fichier absent n'est pas une erreur ; un fichier
    /// corrompu non plus — on repart des défauts en le signalant à l'appelant.
    pub fn load() -> (Self, Option<String>) {
        let path = match Self::path() {
            Ok(p) => p,
            Err(e) => return (Self::default(), Some(e.to_string())),
        };
        let raw = match std::fs::read_to_string(&path) {
            Ok(r) => r,
            Err(_) => return (Self::default(), None),
        };
        match toml::from_str::<Self>(&raw) {
            Ok(c) => (c, None),
            Err(e) => (
                Self::default(),
                Some(format!("config illisible ({}) : {e}", path.display())),
            ),
        }
    }

    pub fn save(&self) -> Result<PathBuf> {
        let path = Self::path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("création de {}", parent.display()))?;
        }
        let body = toml::to_string_pretty(self).context("sérialisation de la config")?;
        std::fs::write(&path, body).with_context(|| format!("écriture de {}", path.display()))?;
        Ok(path)
    }

    /// Résout le dossier de sortie effectif : argument CLI > config > cwd.
    pub fn resolve_output_dir(&self, cli_arg: Option<&Path>) -> Result<PathBuf> {
        let dir = match cli_arg {
            Some(p) => expand_tilde(p),
            None => match &self.output_dir {
                Some(p) => expand_tilde(p),
                None => std::env::current_dir().context("dossier courant inaccessible")?,
            },
        };
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("impossible de créer {}", dir.display()))?;
        Ok(dir)
    }
}

/// Développe un `~` en tête de chemin — les shells le font, mais pas nous
/// quand la valeur vient d'un fichier de config ou d'un argument quoté.
pub fn expand_tilde(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix("~/") {
        if let Some(home) = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()) {
            return home.join(rest);
        }
    }
    if s == "~" {
        if let Some(home) = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf()) {
            return home;
        }
    }
    p.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilde_non_prefixe_est_inchange() {
        let p = Path::new("/tmp/a~b");
        assert_eq!(expand_tilde(p), PathBuf::from("/tmp/a~b"));
    }

    #[test]
    fn tilde_prefixe_est_developpe() {
        let out = expand_tilde(Path::new("~/Movies"));
        assert!(out.is_absolute());
        assert!(out.ends_with("Movies"));
        assert!(!out.to_string_lossy().starts_with('~'));
    }
}
