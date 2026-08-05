//! Extraction des liens depuis un fichier `.txt` / `.md`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use once_cell::sync::Lazy;
use regex::Regex;

/// Capture les URLs http(s) où qu'elles soient : lignes brutes, listes
/// markdown, liens `[titre](url)`, `<url>`. On coupe sur les caractères qui
/// ne peuvent pas faire partie d'une URL dans ces contextes.
static URL_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r#"https?://[^\s<>"'\)\]\|]+"#).expect("regex d'URL valide"));

/// Domaines dont on sait que yt-dlp les gère et qui nous intéressent ici.
/// Le filtrage évite qu'un lien de doc au milieu d'un `.md` parte en téléchargement.
const SUPPORTED_HOSTS: &[&str] = &[
    "youtube.com",
    "www.youtube.com",
    "m.youtube.com",
    "music.youtube.com",
    "youtu.be",
    "youtube-nocookie.com",
    "www.youtube-nocookie.com",
];

/// Lit un fichier et en extrait les URLs YouTube, dédupliquées, dans l'ordre.
pub fn read_links(path: &Path) -> Result<Vec<String>> {
    let raw = std::fs::read_to_string(path)
        .with_context(|| format!("lecture de {}", path.display()))?;
    Ok(extract_links(&raw))
}

/// Extrait les URLs YouTube d'un texte libre.
pub fn extract_links(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();

    for line in text.lines() {
        let trimmed = line.trim();

        // Commentaires : `#` en début de ligne. Un titre markdown (`# Titre`)
        // tombe dans le même cas, ce qui est voulu — sauf s'il porte une URL,
        // d'où le test de présence avant de sauter.
        if trimmed.starts_with('#') && !trimmed.contains("http") {
            continue;
        }
        // Commentaires explicites en `//`.
        if trimmed.starts_with("//") {
            continue;
        }

        for m in URL_RE.find_iter(line) {
            let url = clean(m.as_str());
            if !is_supported(&url) {
                continue;
            }
            if !out.iter().any(|u| u == &url) {
                out.push(url);
            }
        }
    }
    out
}

/// Retire la ponctuation de fin qu'un lien traîne souvent en markdown.
fn clean(url: &str) -> String {
    url.trim_end_matches([',', '.', ';', ':', '!', '?', '*', '_', '`'])
        .to_string()
}

fn is_supported(url: &str) -> bool {
    let after_scheme = match url.split_once("://") {
        Some((_, rest)) => rest,
        None => return false,
    };
    let host = after_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or("")
        .split('@') // ignore un éventuel userinfo
        .next_back()
        .unwrap_or("")
        .split(':') // retire le port
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    SUPPORTED_HOSTS.contains(&host.as_str())
}

/// Une URL désigne-t-elle une playlist ?
pub fn is_playlist(url: &str) -> bool {
    url.contains("list=") || url.contains("/playlist")
}

/// Chemin du fichier de rejeu des échecs, à côté du fichier source.
pub fn failed_path(source: &Path) -> PathBuf {
    let mut name = source.file_name().unwrap_or_default().to_os_string();
    name.push(".failed.txt");
    source.with_file_name(name)
}

/// Écrit les URLs en échec pour permettre un rejeu direct (`ytd -f X.failed.txt`).
pub fn write_failed(source: &Path, failed: &[(String, String)]) -> Result<Option<PathBuf>> {
    if failed.is_empty() {
        return Ok(None);
    }
    let path = failed_path(source);
    let mut body = String::from("# Liens en échec — relance avec : ytd -f ce-fichier\n");
    for (url, why) in failed {
        body.push_str(&format!("# {why}\n{url}\n"));
    }
    std::fs::write(&path, body).with_context(|| format!("écriture de {}", path.display()))?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extrait_les_liens_bruts() {
        let txt = "https://youtu.be/aaa\nhttps://www.youtube.com/watch?v=bbb\n";
        assert_eq!(
            extract_links(txt),
            vec!["https://youtu.be/aaa", "https://www.youtube.com/watch?v=bbb"]
        );
    }

    #[test]
    fn extrait_les_liens_markdown() {
        let md = "\
# Ma liste

- [Une vidéo](https://youtu.be/aaa)
- <https://www.youtube.com/watch?v=bbb>
* https://youtu.be/ccc — un commentaire
";
        assert_eq!(
            extract_links(md),
            vec![
                "https://youtu.be/aaa",
                "https://www.youtube.com/watch?v=bbb",
                "https://youtu.be/ccc"
            ]
        );
    }

    #[test]
    fn ignore_les_commentaires_sans_url() {
        let txt = "# titre\n// note\nhttps://youtu.be/aaa\n";
        assert_eq!(extract_links(txt), vec!["https://youtu.be/aaa"]);
    }

    #[test]
    fn titre_markdown_avec_url_est_conserve() {
        let txt = "# voir https://youtu.be/aaa\n";
        assert_eq!(extract_links(txt), vec!["https://youtu.be/aaa"]);
    }

    #[test]
    fn ignore_les_domaines_non_supportes() {
        let txt = "https://example.com/doc\nhttps://vimeo.com/1\nhttps://youtu.be/aaa\n";
        assert_eq!(extract_links(txt), vec!["https://youtu.be/aaa"]);
    }

    #[test]
    fn dedupe_en_preservant_l_ordre() {
        let txt = "https://youtu.be/bbb\nhttps://youtu.be/aaa\nhttps://youtu.be/bbb\n";
        assert_eq!(
            extract_links(txt),
            vec!["https://youtu.be/bbb", "https://youtu.be/aaa"]
        );
    }

    #[test]
    fn nettoie_la_ponctuation_finale() {
        assert_eq!(
            extract_links("Regarde https://youtu.be/aaa, c'est bien."),
            vec!["https://youtu.be/aaa"]
        );
    }

    #[test]
    fn preserve_les_parametres_de_requete() {
        let txt = "https://www.youtube.com/watch?v=aaa&t=42s\n";
        assert_eq!(extract_links(txt), vec!["https://www.youtube.com/watch?v=aaa&t=42s"]);
    }

    #[test]
    fn refuse_un_hote_qui_imite_youtube() {
        // Un sous-domaine pirate ou un chemin trompeur ne doit pas passer.
        let txt = "https://youtube.com.evil.tld/x\nhttps://evil.tld/youtube.com/x\n";
        assert!(extract_links(txt).is_empty());
    }

    #[test]
    fn detecte_les_playlists() {
        assert!(is_playlist("https://www.youtube.com/playlist?list=PL123"));
        assert!(is_playlist("https://www.youtube.com/watch?v=a&list=PL123"));
        assert!(!is_playlist("https://youtu.be/aaa"));
    }

    #[test]
    fn chemin_des_echecs() {
        let p = failed_path(Path::new("/tmp/liens.md"));
        assert_eq!(p, PathBuf::from("/tmp/liens.md.failed.txt"));
    }
}
