//! Traduction des choix utilisateur en arguments yt-dlp.

use std::ffi::OsString;
use std::path::Path;

use super::progress::{POSTPROCESS_TEMPLATE, PROGRESS_TEMPLATE};

/// Les choix retenus pour un téléchargement, une fois les prompts passés.
#[derive(Debug, Clone, Default)]
pub struct Selection {
    /// Code langue audio retenu (`None` = laisser yt-dlp décider).
    pub lang: Option<String>,
    /// Hauteur max en pixels (`None` = meilleure disponible).
    pub max_height: Option<u32>,
    /// Débit audio cible en kbps (`None` = meilleur disponible).
    pub audio_kbps: Option<u32>,
    /// Extraction audio seule.
    pub audio_only: bool,
    /// Codes des sous-titres à récupérer, tels que yt-dlp les nomme.
    pub sub_langs: Vec<String>,
    /// Au moins un des codes retenus est une piste auto-générée.
    pub subs_include_auto: bool,
    /// Écrire les sous-titres en fichiers séparés plutôt que les embarquer.
    pub subs_external: bool,
}

impl Selection {
    /// Construit le sélecteur de format yt-dlp.
    ///
    /// On empile des alternatives séparées par `/` : yt-dlp prend la première
    /// qui matche. Ça garantit qu'une contrainte trop stricte (langue absente,
    /// hauteur indisponible) dégrade proprement au lieu d'échouer.
    pub fn format_selector(&self) -> String {
        if self.audio_only {
            let mut alts = Vec::new();
            if let Some(lang) = &self.lang {
                if let Some(kbps) = self.audio_kbps {
                    alts.push(format!("ba[language^={lang}][abr<={kbps}]"));
                }
                alts.push(format!("ba[language^={lang}]"));
            }
            if let Some(kbps) = self.audio_kbps {
                alts.push(format!("ba[abr<={kbps}]"));
            }
            alts.push("ba".to_string());
            alts.push("b".to_string());
            return alts.join("/");
        }

        let vsel = match self.max_height {
            Some(h) => format!("bv*[height<={h}]"),
            None => "bv*".to_string(),
        };

        let mut asels: Vec<String> = Vec::new();
        if let Some(lang) = &self.lang {
            if let Some(kbps) = self.audio_kbps {
                asels.push(format!("ba[language^={lang}][abr<={kbps}]"));
            }
            asels.push(format!("ba[language^={lang}]"));
        }
        if let Some(kbps) = self.audio_kbps {
            asels.push(format!("ba[abr<={kbps}]"));
        }
        asels.push("ba".to_string());

        let mut alts: Vec<String> = asels.iter().map(|a| format!("{vsel}+{a}")).collect();

        // Filets de sécurité : format déjà muxé, puis n'importe quoi.
        match self.max_height {
            Some(h) => {
                alts.push(format!("b[height<={h}]"));
                alts.push("b".to_string());
            }
            None => alts.push("b".to_string()),
        }
        alts.join("/")
    }
}

/// Arguments de récupération des métadonnées d'une URL.
pub fn metadata_args(url: &str, flat_playlist: bool) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "--dump-single-json".into(),
        "--no-warnings".into(),
        "--no-progress".into(),
        "--ignore-config".into(),
        "--no-color".into(),
    ];
    if flat_playlist {
        args.push("--flat-playlist".into());
    } else {
        args.push("--no-playlist".into());
    }
    args.push(url.into());
    args
}

/// Arguments d'un téléchargement complet.
pub fn download_args(
    url: &str,
    sel: &Selection,
    output_dir: &Path,
    fragments: usize,
) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec![
        "--ignore-config".into(),
        "--no-warnings".into(),
        "--no-color".into(),
        "--no-playlist".into(),
        // Progression ligne par ligne et machine-readable : indispensable pour
        // alimenter nos barres sans parser l'affichage humain de yt-dlp.
        "--newline".into(),
        "--progress".into(),
        "--progress-template".into(),
        PROGRESS_TEMPLATE.into(),
        "--progress-template".into(),
        POSTPROCESS_TEMPLATE.into(),
        // Parallélise les fragments DASH : c'est le principal levier de vitesse.
        "--concurrent-fragments".into(),
        fragments.max(1).to_string().into(),
        "--retries".into(),
        "10".into(),
        "--fragment-retries".into(),
        "10".into(),
        "--no-mtime".into(),
        "--embed-metadata".into(),
        "--embed-chapters".into(),
        "-P".into(),
        output_dir.as_os_str().to_owned(),
        "-o".into(),
        "%(title).200B [%(id)s].%(ext)s".into(),
        "-f".into(),
        sel.format_selector().into(),
    ];

    if sel.audio_only {
        args.push("-x".into());
        args.push("--audio-format".into());
        args.push("m4a".into());
    } else {
        args.push("--merge-output-format".into());
        args.push("mp4".into());
        // La miniature échoue parfois à s'embarquer selon le conteneur ;
        // `--no-abort-on-error` évite que ça fasse tomber le téléchargement.
        args.push("--embed-thumbnail".into());
    }

    if !sel.sub_langs.is_empty() {
        args.push("--sub-langs".into());
        args.push(sel.sub_langs.join(",").into());

        // `--write-auto-subs` n'est ajouté que si une piste auto a été retenue :
        // activé inutilement, il fait échouer la résolution des pistes
        // manuelles et plus aucun sous-titre n'est embarqué.
        if sel.subs_include_auto {
            args.push("--write-auto-subs".into());
        }

        if sel.subs_external {
            args.push("--write-subs".into());
            args.push("--convert-subs".into());
            args.push("srt".into());
        } else {
            // Sans `--write-subs`, yt-dlp embarque sans laisser de .vtt à côté.
            args.push("--embed-subs".into());
        }
    }

    args.push(url.into());
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecteur_par_defaut() {
        let s = Selection::default();
        assert_eq!(s.format_selector(), "bv*+ba/b");
    }

    #[test]
    fn selecteur_avec_hauteur_et_langue() {
        let s = Selection {
            lang: Some("fr".into()),
            max_height: Some(1080),
            ..Default::default()
        };
        assert_eq!(
            s.format_selector(),
            "bv*[height<=1080]+ba[language^=fr]/bv*[height<=1080]+ba/b[height<=1080]/b"
        );
    }

    #[test]
    fn selecteur_degrade_toujours_vers_un_fallback() {
        // Quelle que soit la combinaison, la dernière alternative doit être `b`
        // pour qu'une contrainte impossible ne fasse jamais échouer yt-dlp.
        for sel in [
            Selection::default(),
            Selection { lang: Some("xx".into()), ..Default::default() },
            Selection { max_height: Some(144), audio_kbps: Some(48), ..Default::default() },
            Selection { audio_only: true, lang: Some("fr".into()), ..Default::default() },
        ] {
            assert!(
                sel.format_selector().ends_with("/b"),
                "pas de fallback final dans {}",
                sel.format_selector()
            );
        }
    }

    #[test]
    fn selecteur_audio_seul_ne_demande_pas_de_video() {
        let s = Selection { audio_only: true, lang: Some("en".into()), ..Default::default() };
        let f = s.format_selector();
        assert!(!f.contains("bv*"), "sélecteur audio ne doit pas contenir de flux vidéo : {f}");
        assert!(f.starts_with("ba[language^=en]"));
    }

    #[test]
    fn debit_audio_contraint_le_selecteur() {
        let s = Selection { audio_kbps: Some(128), ..Default::default() };
        assert!(s.format_selector().contains("ba[abr<=128]"));
    }

    #[test]
    fn args_download_contiennent_sortie_et_format() {
        let s = Selection { max_height: Some(720), ..Default::default() };
        let args = download_args("URL", &s, Path::new("/tmp/out"), 8);
        let joined: Vec<String> =
            args.iter().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(joined.contains(&"/tmp/out".to_string()));
        assert!(joined.contains(&"-f".to_string()));
        assert!(joined.contains(&s.format_selector()));
        assert_eq!(joined.last().unwrap(), "URL", "l'URL doit être en dernier");
        assert!(joined.contains(&"--concurrent-fragments".to_string()));
    }

    #[test]
    fn args_sous_titres_embarques_par_defaut() {
        let s = Selection { sub_langs: vec!["fr".into(), "en".into()], ..Default::default() };
        let joined: Vec<String> = download_args("U", &s, Path::new("/tmp"), 4)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(joined.contains(&"--embed-subs".to_string()));
        assert!(joined.contains(&"fr,en".to_string()));
        // Un .vtt resterait à côté du mp4 avec --write-subs.
        assert!(!joined.contains(&"--write-subs".to_string()));
    }

    #[test]
    fn pistes_manuelles_n_activent_pas_write_auto_subs() {
        // Activé à tort, ce flag fait échouer la résolution des pistes
        // manuelles et plus rien n'est embarqué.
        let s = Selection { sub_langs: vec!["en".into()], ..Default::default() };
        let joined: Vec<String> = download_args("U", &s, Path::new("/tmp"), 4)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(!joined.contains(&"--write-auto-subs".to_string()));
    }

    #[test]
    fn pistes_auto_activent_write_auto_subs() {
        let s = Selection {
            sub_langs: vec!["fr-en".into()],
            subs_include_auto: true,
            ..Default::default()
        };
        let joined: Vec<String> = download_args("U", &s, Path::new("/tmp"), 4)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(joined.contains(&"--write-auto-subs".to_string()));
    }

    #[test]
    fn args_sous_titres_externes_convertissent_en_srt() {
        let s = Selection {
            sub_langs: vec!["fr".into()],
            subs_external: true,
            ..Default::default()
        };
        let joined: Vec<String> = download_args("U", &s, Path::new("/tmp"), 4)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(joined.contains(&"srt".to_string()));
        assert!(!joined.contains(&"--embed-subs".to_string()));
    }

    #[test]
    fn args_metadata_playlist_vs_video() {
        let flat: Vec<String> = metadata_args("U", true)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(flat.contains(&"--flat-playlist".to_string()));
        let single: Vec<String> = metadata_args("U", false)
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert!(single.contains(&"--no-playlist".to_string()));
    }
}
