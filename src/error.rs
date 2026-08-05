//! Erreurs typées et traduction des messages bruts de yt-dlp en messages lisibles.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum YtdError {
    #[error("cette vidéo est privée")]
    Private,

    #[error("cette vidéo a été supprimée ou n'existe pas")]
    Unavailable,

    #[error("cette vidéo est bloquée dans ton pays")]
    GeoBlocked,

    #[error("cette vidéo est soumise à une vérification d'âge")]
    AgeRestricted,

    #[error("cette vidéo est réservée aux membres de la chaîne")]
    MembersOnly,

    #[error("diffusion en direct pas encore commencée")]
    LiveNotStarted,

    #[error("problème réseau : impossible de joindre YouTube")]
    Network,

    #[error("aucun format ne correspond aux critères demandés")]
    NoMatchingFormat,

    #[error("{0}")]
    Other(String),
}

/// Inspecte le stderr/stdout de yt-dlp et en extrait une cause compréhensible.
///
/// yt-dlp crache des pavés techniques ; on ne garde que ce qui aide l'utilisateur.
/// Si rien ne matche, on renvoie la dernière ligne `ERROR:` telle quelle.
pub fn classify(output: &str) -> YtdError {
    let low = output.to_ascii_lowercase();

    // L'ordre compte : les motifs les plus spécifiques d'abord.
    if low.contains("private video") || low.contains("this video is private") {
        return YtdError::Private;
    }
    if low.contains("members-only") || low.contains("join this channel") {
        return YtdError::MembersOnly;
    }
    if low.contains("sign in to confirm your age") || low.contains("age-restricted") {
        return YtdError::AgeRestricted;
    }
    // Couvre les deux formulations de yt-dlp : « not available in your country »
    // et « has not made this video available in your country ».
    if low.contains("available in your country")
        || low.contains("blocked it in your country")
        || low.contains("geo restrict")
    {
        return YtdError::GeoBlocked;
    }
    if low.contains("premieres in") || low.contains("live event will begin") {
        return YtdError::LiveNotStarted;
    }
    if low.contains("video unavailable")
        || low.contains("has been removed")
        || low.contains("no longer available")
        || low.contains("incomplete youtube id")
    {
        return YtdError::Unavailable;
    }
    if low.contains("requested format is not available") || low.contains("no video formats found") {
        return YtdError::NoMatchingFormat;
    }
    if low.contains("unable to download")
        || low.contains("connection reset")
        || low.contains("temporary failure in name resolution")
        || low.contains("network is unreachable")
        || low.contains("timed out")
    {
        return YtdError::Network;
    }

    // Fallback : la dernière ligne ERROR: de yt-dlp, nettoyée de son préfixe.
    let last_error = output
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with("ERROR:"))
        .map(|l| l.trim_start().trim_start_matches("ERROR:").trim())
        .filter(|s| !s.is_empty());

    match last_error {
        Some(msg) => YtdError::Other(msg.to_string()),
        None => YtdError::Other("yt-dlp a échoué sans message exploitable".to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detecte_video_privee() {
        let out = "ERROR: [youtube] abc: Private video. Sign in if you've been granted access";
        assert!(matches!(classify(out), YtdError::Private));
    }

    #[test]
    fn detecte_geoblocage() {
        let out = "ERROR: [youtube] xyz: The uploader has not made this video available in your country";
        assert!(matches!(classify(out), YtdError::GeoBlocked));
    }

    #[test]
    fn fallback_garde_la_derniere_ligne_error() {
        let out = "[youtube] bruit\nERROR: something weird happened";
        match classify(out) {
            YtdError::Other(m) => assert_eq!(m, "something weird happened"),
            other => panic!("attendu Other, obtenu {other:?}"),
        }
    }

    #[test]
    fn fallback_sans_ligne_error() {
        match classify("juste du bruit") {
            YtdError::Other(m) => assert!(m.contains("sans message")),
            other => panic!("attendu Other, obtenu {other:?}"),
        }
    }
}
