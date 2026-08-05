//! Parsing des lignes de progression émises par yt-dlp.
//!
//! On impose à yt-dlp un gabarit machine-readable plutôt que de parser son
//! affichage humain (qui change de version en version et contient des codes
//! ANSI). Le séparateur `@` est choisi parce qu'il n'apparaît pas dans les
//! valeurs numériques émises.

/// Gabarit pour la phase de téléchargement.
pub const PROGRESS_TEMPLATE: &str = "download:@P@%(progress.status)s@%(progress.downloaded_bytes)s@%(progress.total_bytes,progress.total_bytes_estimate)s@%(progress.speed)s@%(progress.eta)s@%(info.format_id)s@%(info.vcodec)s";

/// Gabarit pour la phase de post-traitement (fusion ffmpeg, embed, etc.).
pub const POSTPROCESS_TEMPLATE: &str = "postprocess:@X@%(progress.status)s@%(progress.postprocessor)s";

/// Événement extrait d'une ligne de sortie yt-dlp.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Progression d'un flux.
    Download(Download),
    /// Un flux vient d'être entièrement téléchargé.
    StreamFinished,
    /// Post-traitement en cours (fusion, conversion...).
    PostProcess { name: String },
    /// Ligne d'information sur la destination du fichier.
    Destination(String),
    /// Le fichier existait déjà, yt-dlp n'a rien téléchargé.
    AlreadyDownloaded,
    /// Ligne non reconnue, à conserver pour le diagnostic en cas d'échec.
    Noise(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Download {
    pub downloaded: u64,
    pub total: Option<u64>,
    /// Octets par seconde.
    pub speed: Option<f64>,
    /// Secondes restantes estimées.
    pub eta: Option<u64>,
    /// Vrai si le flux en cours est une piste vidéo (sinon audio).
    pub is_video: bool,
}

/// yt-dlp écrit `NA` quand une valeur est inconnue.
fn num<T: std::str::FromStr>(s: &str) -> Option<T> {
    let s = s.trim();
    if s.is_empty() || s == "NA" || s == "None" {
        return None;
    }
    // Les champs `%(...)s` peuvent sortir en flottant ("1234.0") même pour des
    // octets ; on tronque la partie décimale avant conversion.
    let s = s.split_once('.').map(|(head, _)| head).unwrap_or(s);
    s.parse::<T>().ok()
}

/// Parse une ligne de sortie de yt-dlp.
pub fn parse_line(line: &str) -> Event {
    let line = line.trim_end_matches(['\r', '\n']);

    if let Some(rest) = line.strip_prefix("@P@") {
        let f: Vec<&str> = rest.split('@').collect();
        // status@downloaded@total@speed@eta@format_id@vcodec
        if f.len() >= 5 {
            let status = f[0].trim();
            if status == "finished" {
                return Event::StreamFinished;
            }
            let is_video = f
                .get(6)
                .map(|v| {
                    let v = v.trim();
                    !v.is_empty() && v != "none" && v != "NA"
                })
                .unwrap_or(true);
            return Event::Download(Download {
                downloaded: num::<u64>(f[1]).unwrap_or(0),
                total: num::<u64>(f[2]),
                speed: num::<f64>(f[3]),
                eta: num::<u64>(f[4]),
                is_video,
            });
        }
        return Event::Noise(line.to_string());
    }

    if let Some(rest) = line.strip_prefix("@X@") {
        let f: Vec<&str> = rest.split('@').collect();
        let name = f.get(1).map(|s| s.trim()).unwrap_or("").to_string();
        return Event::PostProcess { name };
    }

    // Lignes textuelles utiles que yt-dlp émet hors gabarit.
    if let Some(dest) = line.strip_prefix("[download] Destination: ") {
        return Event::Destination(dest.trim().to_string());
    }
    if let Some(rest) = line.strip_prefix("[Merger] Merging formats into ") {
        return Event::Destination(rest.trim().trim_matches('"').to_string());
    }
    if line.contains("has already been downloaded") {
        return Event::AlreadyDownloaded;
    }

    Event::Noise(line.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_progression_video() {
        let e = parse_line("@P@downloading@1048576@10485760@524288.0@18@137@avc1.640028");
        match e {
            Event::Download(d) => {
                assert_eq!(d.downloaded, 1_048_576);
                assert_eq!(d.total, Some(10_485_760));
                assert_eq!(d.speed, Some(524_288.0));
                assert_eq!(d.eta, Some(18));
                assert!(d.is_video);
            }
            other => panic!("attendu Download, obtenu {other:?}"),
        }
    }

    #[test]
    fn parse_progression_audio_detectee_via_vcodec_none() {
        let e = parse_line("@P@downloading@1000@2000@500@2@140@none");
        match e {
            Event::Download(d) => assert!(!d.is_video, "vcodec=none doit signifier piste audio"),
            other => panic!("attendu Download, obtenu {other:?}"),
        }
    }

    #[test]
    fn valeurs_na_deviennent_none() {
        let e = parse_line("@P@downloading@1000@NA@NA@NA@140@none");
        match e {
            Event::Download(d) => {
                assert_eq!(d.downloaded, 1000);
                assert_eq!(d.total, None);
                assert_eq!(d.speed, None);
                assert_eq!(d.eta, None);
            }
            other => panic!("attendu Download, obtenu {other:?}"),
        }
    }

    #[test]
    fn octets_en_notation_flottante_sont_tronques() {
        // yt-dlp peut rendre "1048576.0" pour un champ d'octets.
        let e = parse_line("@P@downloading@1048576.0@10485760.0@0@0@137@avc1");
        match e {
            Event::Download(d) => {
                assert_eq!(d.downloaded, 1_048_576);
                assert_eq!(d.total, Some(10_485_760));
            }
            other => panic!("attendu Download, obtenu {other:?}"),
        }
    }

    #[test]
    fn statut_finished_termine_le_flux() {
        assert_eq!(
            parse_line("@P@finished@100@100@0@0@137@avc1"),
            Event::StreamFinished
        );
    }

    #[test]
    fn parse_postprocess() {
        assert_eq!(
            parse_line("@X@started@Merger"),
            Event::PostProcess { name: "Merger".into() }
        );
    }

    #[test]
    fn parse_destination_et_merge() {
        assert_eq!(
            parse_line("[download] Destination: /tmp/a.mp4"),
            Event::Destination("/tmp/a.mp4".into())
        );
        assert_eq!(
            parse_line("[Merger] Merging formats into \"/tmp/b.mp4\""),
            Event::Destination("/tmp/b.mp4".into())
        );
    }

    #[test]
    fn deja_telecharge() {
        assert_eq!(
            parse_line("[download] /tmp/a.mp4 has already been downloaded"),
            Event::AlreadyDownloaded
        );
    }

    #[test]
    fn ligne_inconnue_est_du_bruit() {
        match parse_line("[youtube] Extracting URL") {
            Event::Noise(s) => assert!(s.contains("Extracting")),
            other => panic!("attendu Noise, obtenu {other:?}"),
        }
    }
}
