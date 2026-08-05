//! Résolution, téléchargement et mise à jour automatiques du binaire yt-dlp.
//!
//! L'outil est autonome : aucune installation Python/brew requise. Le binaire
//! officiel (self-contained) est récupéré depuis les releases GitHub et mis en
//! cache dans le dossier cache utilisateur.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use anyhow::{anyhow, bail, Context, Result};
use futures::StreamExt;
use serde::{Deserialize, Serialize};

use crate::paths;

const RELEASE_API: &str = "https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest";
const USER_AGENT: &str = concat!("ytd/", env!("CARGO_PKG_VERSION"));
/// Au-delà, on vérifie s'il existe une nouvelle release.
const UPDATE_INTERVAL: Duration = Duration::from_secs(7 * 24 * 3600);

#[derive(Debug, Serialize, Deserialize)]
struct VersionFile {
    tag: String,
    /// Secondes depuis l'epoch UNIX.
    installed_at: u64,
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
}

/// Nom de l'asset GitHub correspondant à la plateforme courante.
fn asset_name() -> Result<&'static str> {
    Ok(match (std::env::consts::OS, std::env::consts::ARCH) {
        // `yt-dlp_macos` est un binaire universel (arm64 + x86_64).
        ("macos", _) => "yt-dlp_macos",
        ("linux", "aarch64") => "yt-dlp_linux_aarch64",
        ("linux", "arm") => "yt-dlp_linux_armv7l",
        ("linux", _) => "yt-dlp_linux",
        ("windows", _) => "yt-dlp.exe",
        (os, arch) => bail!("plateforme non supportée pour l'auto-download : {os}/{arch}"),
    })
}

fn binary_path() -> Result<PathBuf> {
    let name = if cfg!(windows) { "yt-dlp.exe" } else { "yt-dlp" };
    Ok(paths::bin_dir()?.join(name))
}

fn version_path() -> Result<PathBuf> {
    Ok(paths::bin_dir()?.join("version.json"))
}

/// Où yt-dlp est-il venu ?
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// Binaire géré par nous, dans le cache.
    Managed,
    /// Binaire imposé via la variable d'environnement `YTD_YTDLP_PATH`.
    Overridden,
}

#[derive(Debug, Clone)]
pub struct YtDlp {
    pub path: PathBuf,
    pub source: Source,
}

/// Récupère un yt-dlp utilisable, en le téléchargeant si nécessaire.
///
/// On gère toujours notre propre binaire plutôt que d'aller piocher dans le
/// PATH : ça garantit une version récente et un comportement identique partout.
/// `YTD_YTDLP_PATH` reste une porte de sortie pour qui veut imposer le sien.
///
/// `on_event` reçoit les étapes pour affichage (l'UI décide du rendu).
pub async fn ensure<F>(force_update: bool, mut on_event: F) -> Result<YtDlp>
where
    F: FnMut(BootstrapEvent),
{
    if let Some(custom) = std::env::var_os("YTD_YTDLP_PATH") {
        let p = PathBuf::from(custom);
        if !is_executable(&p) {
            bail!("YTD_YTDLP_PATH pointe vers un binaire inexécutable : {}", p.display());
        }
        return Ok(YtDlp { path: p, source: Source::Overridden });
    }

    let bin = binary_path()?;
    let exists = bin.is_file();

    if exists && !force_update && !update_due()? {
        return Ok(YtDlp { path: bin, source: Source::Managed });
    }

    // Le binaire est là mais la vérif périodique est due : un échec réseau ne
    // doit surtout pas empêcher un téléchargement de démarrer.
    match fetch_release().await {
        Ok(release) => {
            let current = read_version().ok().map(|v| v.tag);
            if exists && current.as_deref() == Some(release.tag_name.as_str()) {
                touch_version(&release.tag_name)?;
                return Ok(YtDlp { path: bin, source: Source::Managed });
            }
            if exists {
                on_event(BootstrapEvent::UpdateFound(release.tag_name.clone()));
            } else {
                on_event(BootstrapEvent::FirstRun(release.tag_name.clone()));
            }
            install(&release, &bin, &mut on_event).await?;
            Ok(YtDlp { path: bin, source: Source::Managed })
        }
        Err(e) if exists => {
            on_event(BootstrapEvent::UpdateCheckFailed(e.to_string()));
            Ok(YtDlp { path: bin, source: Source::Managed })
        }
        Err(e) => Err(anyhow!(
            "yt-dlp est absent et son téléchargement a échoué : {e}\n\
             Solution de repli : installe-le manuellement (`brew install yt-dlp`)."
        )),
    }
}

/// Étapes du bootstrap, remontées à l'UI.
#[derive(Debug, Clone)]
pub enum BootstrapEvent {
    FirstRun(String),
    UpdateFound(String),
    UpdateCheckFailed(String),
    DownloadStart { total: Option<u64> },
    DownloadProgress { downloaded: u64 },
    DownloadDone,
}

#[cfg(unix)]
fn is_executable(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(p: &Path) -> bool {
    p.is_file()
}

fn read_version() -> Result<VersionFile> {
    let raw = std::fs::read_to_string(version_path()?)?;
    Ok(serde_json::from_str(&raw)?)
}

fn write_version(tag: &str) -> Result<()> {
    let v = VersionFile {
        tag: tag.to_string(),
        installed_at: SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs(),
    };
    std::fs::write(version_path()?, serde_json::to_string_pretty(&v)?)?;
    Ok(())
}

/// Rafraîchit l'horodatage sans réinstaller (release identique).
fn touch_version(tag: &str) -> Result<()> {
    write_version(tag)
}

fn update_due() -> Result<bool> {
    let Ok(v) = read_version() else {
        return Ok(true);
    };
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    Ok(now.saturating_sub(v.installed_at) > UPDATE_INTERVAL.as_secs())
}

async fn fetch_release() -> Result<Release> {
    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(20))
        .build()?;
    let release: Release = client
        .get(RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .context("appel à l'API GitHub")?
        .error_for_status()
        .context("réponse GitHub en erreur")?
        .json()
        .await
        .context("décodage de la réponse GitHub")?;
    Ok(release)
}

async fn install<F>(release: &Release, dest: &Path, on_event: &mut F) -> Result<()>
where
    F: FnMut(BootstrapEvent),
{
    let wanted = asset_name()?;
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == wanted)
        .ok_or_else(|| anyhow!("asset `{wanted}` absent de la release {}", release.tag_name))?;

    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("création de {}", parent.display()))?;
    }

    let client = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(300))
        .build()?;
    let resp = client
        .get(&asset.browser_download_url)
        .send()
        .await
        .context("téléchargement du binaire yt-dlp")?
        .error_for_status()?;

    on_event(BootstrapEvent::DownloadStart { total: resp.content_length() });

    // Écriture atomique : on passe par un .tmp puis on renomme, pour ne jamais
    // laisser derrière nous un binaire tronqué qui échouerait de façon opaque.
    let tmp = dest.with_extension("tmp");
    let mut file = tokio::fs::File::create(&tmp)
        .await
        .with_context(|| format!("création de {}", tmp.display()))?;

    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("lecture du flux de téléchargement")?;
        downloaded += chunk.len() as u64;
        tokio::io::AsyncWriteExt::write_all(&mut file, &chunk).await?;
        on_event(BootstrapEvent::DownloadProgress { downloaded });
    }
    tokio::io::AsyncWriteExt::flush(&mut file).await?;
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
            .context("chmod du binaire yt-dlp")?;
    }

    std::fs::rename(&tmp, dest)
        .with_context(|| format!("installation de {}", dest.display()))?;
    write_version(&release.tag_name)?;
    on_event(BootstrapEvent::DownloadDone);
    Ok(())
}

/// ffmpeg est requis pour fusionner les flux vidéo et audio séparés.
pub fn ffmpeg_available() -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    std::env::split_paths(&path_var).any(|d| is_executable(&d.join(name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asset_resolu_pour_la_plateforme_courante() {
        // Sur les cibles supportées (macOS/Linux/Windows), le nom doit exister.
        let name = asset_name().expect("plateforme supportée");
        assert!(name.starts_with("yt-dlp"));
    }

    #[test]
    fn chemin_binaire_dans_le_cache() {
        let p = binary_path().unwrap();
        assert!(p.ends_with("yt-dlp") || p.ends_with("yt-dlp.exe"));
        assert!(p.parent().unwrap().ends_with("bin"));
    }
}
