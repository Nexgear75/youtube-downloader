//! Chemins cache/config cross-platform.

use std::path::PathBuf;

use anyhow::{anyhow, Result};
use directories::ProjectDirs;

fn dirs() -> Result<ProjectDirs> {
    ProjectDirs::from("dev", "ytd", "ytd")
        .ok_or_else(|| anyhow!("impossible de déterminer le dossier utilisateur"))
}

/// `~/Library/Caches/dev.ytd.ytd` sur macOS, `~/.cache/ytd` sur Linux.
pub fn cache_dir() -> Result<PathBuf> {
    Ok(dirs()?.cache_dir().to_path_buf())
}

/// Dossier où vit le binaire yt-dlp géré par l'outil.
pub fn bin_dir() -> Result<PathBuf> {
    Ok(cache_dir()?.join("bin"))
}

/// `~/Library/Application Support/dev.ytd.ytd` sur macOS, `~/.config/ytd` sur Linux.
pub fn config_dir() -> Result<PathBuf> {
    Ok(dirs()?.config_dir().to_path_buf())
}
