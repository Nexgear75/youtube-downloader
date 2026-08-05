//! Structures du JSON `yt-dlp -J` et regroupement des formats en choix
//! présentables à l'utilisateur.

use std::collections::HashMap;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct VideoInfo {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub duration: Option<f64>,
    #[serde(default)]
    pub uploader: Option<String>,
    #[serde(default)]
    pub channel: Option<String>,
    #[serde(default)]
    pub formats: Vec<Format>,
    /// Seules les clés (codes langue) nous intéressent ; la valeur est ignorée.
    #[serde(default)]
    pub subtitles: HashMap<String, serde_json::Value>,
    #[serde(default)]
    pub automatic_captions: HashMap<String, serde_json::Value>,
    /// Présent uniquement sur les playlists.
    #[serde(default)]
    pub entries: Option<Vec<PlaylistEntry>>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct PlaylistEntry {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Format {
    #[serde(default)]
    pub vcodec: Option<String>,
    #[serde(default)]
    pub acodec: Option<String>,
    #[serde(default)]
    pub height: Option<u32>,
    #[serde(default)]
    pub fps: Option<f64>,
    /// Débit total, utilisé en repli quand `abr` est absent.
    #[serde(default)]
    pub tbr: Option<f64>,
    #[serde(default)]
    pub abr: Option<f64>,
    #[serde(default)]
    pub filesize: Option<u64>,
    #[serde(default)]
    pub filesize_approx: Option<u64>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub format_note: Option<String>,
    #[serde(default)]
    pub dynamic_range: Option<String>,
}

impl Format {
    pub fn is_audio_only(&self) -> bool {
        is_none_codec(&self.vcodec) && !is_none_codec(&self.acodec)
    }

    pub fn is_video_only(&self) -> bool {
        is_none_codec(&self.acodec) && !is_none_codec(&self.vcodec)
    }

    pub fn size(&self) -> Option<u64> {
        self.filesize.or(self.filesize_approx)
    }

    /// Famille de codec vidéo lisible : av01, vp9, avc1...
    pub fn video_codec_family(&self) -> Option<&str> {
        let v = self.vcodec.as_deref()?;
        if is_none_codec(&self.vcodec) {
            return None;
        }
        Some(match v {
            v if v.starts_with("av01") => "av1",
            v if v.starts_with("vp9") || v.starts_with("vp09") => "vp9",
            v if v.starts_with("avc1") || v.starts_with("h264") => "h264",
            v if v.starts_with("hev1") || v.starts_with("hvc1") => "hevc",
            other => other.split('.').next().unwrap_or(other),
        })
    }

    pub fn is_hdr(&self) -> bool {
        self.dynamic_range
            .as_deref()
            .map(|d| d != "SDR" && !d.is_empty())
            .unwrap_or(false)
    }
}

/// yt-dlp encode l'absence de piste par la chaîne `"none"` (ou l'omet).
fn is_none_codec(c: &Option<String>) -> bool {
    match c.as_deref() {
        None => true,
        Some(s) => s.is_empty() || s == "none",
    }
}

// ---------------------------------------------------------------------------
// Regroupements
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct AudioLang {
    /// Code langue tel que remonté par yt-dlp (`fr`, `en-US`, ...), ou `und`.
    pub code: String,
    /// Libellé humain (« Français »), déduit du code.
    pub label: String,
    /// Meilleur débit disponible pour cette langue, en kbps.
    pub best_abr: Option<f64>,
    /// Débits distincts disponibles, triés décroissant.
    pub bitrates: Vec<u32>,
    /// La piste d'origine de la vidéo (par opposition aux doublages).
    pub is_original: bool,
}

/// Langues audio distinctes disponibles.
///
/// Le prompt de sélection n'est affiché que si ce vecteur contient au moins
/// deux entrées — c'est le comportement adaptatif demandé.
pub fn audio_languages(info: &VideoInfo) -> Vec<AudioLang> {
    let mut by_code: HashMap<String, AudioLang> = HashMap::new();

    for f in info.formats.iter().filter(|f| f.is_audio_only()) {
        let code = f
            .language
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("und")
            .to_string();

        // yt-dlp signale la piste source via format_note : "French original",
        // "original (default)", etc.
        let original = f
            .format_note
            .as_deref()
            .map(|n| n.to_ascii_lowercase().contains("original"))
            .unwrap_or(false);

        let entry = by_code.entry(code.clone()).or_insert_with(|| AudioLang {
            label: language_label(&code),
            code: code.clone(),
            best_abr: None,
            bitrates: Vec::new(),
            is_original: false,
        });

        entry.is_original |= original;
        if let Some(abr) = f.abr.or(f.tbr) {
            if entry.best_abr.map(|b| abr > b).unwrap_or(true) {
                entry.best_abr = Some(abr);
            }
            let rounded = abr.round() as u32;
            if !entry.bitrates.contains(&rounded) {
                entry.bitrates.push(rounded);
            }
        }
    }

    let mut langs: Vec<AudioLang> = by_code.into_values().collect();
    for l in &mut langs {
        l.bitrates.sort_unstable_by(|a, b| b.cmp(a));
    }
    // La piste originale d'abord, puis par débit décroissant, puis alphabétique
    // pour rester déterministe entre deux exécutions.
    langs.sort_by(|a, b| {
        b.is_original
            .cmp(&a.is_original)
            .then_with(|| {
                b.best_abr
                    .unwrap_or(0.0)
                    .partial_cmp(&a.best_abr.unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .then_with(|| a.code.cmp(&b.code))
    });
    langs
}

#[derive(Debug, Clone)]
pub struct VideoQuality {
    pub height: u32,
    pub fps: Option<f64>,
    pub codec: Option<String>,
    pub hdr: bool,
    /// Taille estimée du flux vidéo seul.
    pub size: Option<u64>,
}

/// Qualités vidéo distinctes, dédupliquées par (hauteur, fps arrondi).
pub fn video_qualities(info: &VideoInfo) -> Vec<VideoQuality> {
    let mut best: HashMap<(u32, u32), VideoQuality> = HashMap::new();

    for f in info.formats.iter().filter(|f| f.is_video_only()) {
        let Some(height) = f.height else { continue };
        let fps_key = f.fps.unwrap_or(0.0).round() as u32;
        let candidate = VideoQuality {
            height,
            fps: f.fps,
            codec: f.video_codec_family().map(str::to_string),
            hdr: f.is_hdr(),
            size: f.size(),
        };
        best.entry((height, fps_key))
            .and_modify(|existing| {
                // À hauteur/fps égaux on garde l'entrée dont on connaît la
                // taille, pour afficher une estimation plutôt que rien.
                if existing.size.is_none() && candidate.size.is_some() {
                    *existing = candidate.clone();
                }
            })
            .or_insert(candidate);
    }

    let mut v: Vec<VideoQuality> = best.into_values().collect();
    v.sort_by(|a, b| {
        b.height.cmp(&a.height).then_with(|| {
            b.fps
                .unwrap_or(0.0)
                .partial_cmp(&a.fps.unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    v
}

/// Débits audio distincts disponibles pour une langue donnée, triés décroissant.
pub fn audio_bitrates(info: &VideoInfo, lang: Option<&str>) -> Vec<u32> {
    let mut rates: Vec<u32> = info
        .formats
        .iter()
        .filter(|f| f.is_audio_only())
        .filter(|f| match lang {
            None => true,
            Some(l) => f
                .language
                .as_deref()
                .map(|fl| fl.eq_ignore_ascii_case(l) || fl.starts_with(l))
                .unwrap_or(false),
        })
        .filter_map(|f| f.abr.or(f.tbr))
        .map(|r| r.round() as u32)
        .filter(|r| *r > 0)
        .collect();
    rates.sort_unstable_by(|a, b| b.cmp(a));
    rates.dedup();
    rates
}

/// Sous-titres disponibles : `(code, libellé, auto_généré)`.
pub fn subtitle_tracks(info: &VideoInfo) -> Vec<(String, String, bool)> {
    let mut out: Vec<(String, String, bool)> = Vec::new();

    let mut manual: Vec<&String> = info.subtitles.keys().collect();
    manual.sort();
    for code in manual {
        // `live_chat` n'est pas un sous-titre exploitable.
        if code == "live_chat" {
            continue;
        }
        out.push((code.clone(), language_label(code), false));
    }

    let mut auto: Vec<&String> = info.automatic_captions.keys().collect();
    auto.sort();
    for code in auto {
        if info.subtitles.contains_key(code) {
            continue; // la version manuelle est meilleure, on ne double pas
        }
        out.push((code.clone(), language_label(code), true));
    }
    out
}

/// Résout un code demandé par l'utilisateur vers un code réellement disponible.
///
/// Nécessaire parce que YouTube nomme ses sous-titres auto-générés `en-en`,
/// `fr-en` (« traduit depuis l'anglais ») alors que les pistes manuelles
/// utilisent le code nu `en`. Renvoie `(code_réel, auto_généré)`.
pub fn resolve_subtitle_code(info: &VideoInfo, wanted: &str) -> Option<(String, bool)> {
    // Une piste manuelle exacte est toujours le meilleur choix.
    if info.subtitles.contains_key(wanted) {
        return Some((wanted.to_string(), false));
    }
    if info.automatic_captions.contains_key(wanted) {
        return Some((wanted.to_string(), true));
    }
    // Repli : `fr` demandé, `fr-en` disponible.
    let prefix = format!("{wanted}-");
    let mut manual: Vec<&String> = info
        .subtitles
        .keys()
        .filter(|k| k.starts_with(&prefix))
        .collect();
    manual.sort();
    if let Some(k) = manual.first() {
        return Some(((*k).clone(), false));
    }
    let mut auto: Vec<&String> = info
        .automatic_captions
        .keys()
        .filter(|k| k.starts_with(&prefix))
        .collect();
    auto.sort();
    auto.first().map(|k| ((*k).clone(), true))
}

/// Libellé humain à partir d'un code langue. Couvre les langues fréquentes sur
/// YouTube ; pour le reste on renvoie le code tel quel, ce qui reste lisible.
pub fn language_label(code: &str) -> String {
    let base = code.split(['-', '_']).next().unwrap_or(code).to_ascii_lowercase();
    let name = match base.as_str() {
        "fr" => "Français",
        "en" => "English",
        "es" => "Español",
        "de" => "Deutsch",
        "it" => "Italiano",
        "pt" => "Português",
        "nl" => "Nederlands",
        "pl" => "Polski",
        "ru" => "Русский",
        "uk" => "Українська",
        "tr" => "Türkçe",
        "ar" => "العربية",
        "he" => "עברית",
        "hi" => "हिन्दी",
        "bn" => "বাংলা",
        "ta" => "தமிழ்",
        "te" => "తెలుగు",
        "ja" => "日本語",
        "ko" => "한국어",
        "zh" => "中文",
        "vi" => "Tiếng Việt",
        "th" => "ไทย",
        "id" => "Bahasa Indonesia",
        "ms" => "Bahasa Melayu",
        "sv" => "Svenska",
        "no" | "nb" => "Norsk",
        "da" => "Dansk",
        "fi" => "Suomi",
        "cs" => "Čeština",
        "el" => "Ελληνικά",
        "hu" => "Magyar",
        "ro" => "Română",
        "fa" => "فارسی",
        "und" => "Langue non précisée",
        _ => return code.to_string(),
    };
    // On garde le suffixe régional s'il existe : « Português (BR) ».
    match code.split_once(['-', '_']) {
        Some((_, region)) if !region.is_empty() => {
            format!("{name} ({})", region.to_ascii_uppercase())
        }
        _ => name.to_string(),
    }
}

/// Formatage compact d'une taille en octets.
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["o", "Ko", "Mo", "Go", "To"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{} {}", bytes, UNITS[0])
    } else if v >= 100.0 {
        format!("{v:.0} {}", UNITS[i])
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

/// Formatage d'une durée en `h:mm:ss` ou `m:ss`.
pub fn human_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn audio(lang: Option<&str>, abr: f64, note: Option<&str>) -> Format {
        Format {
            vcodec: Some("none".into()),
            acodec: Some("mp4a.40.2".into()),
            abr: Some(abr),
            language: lang.map(str::to_string),
            format_note: note.map(str::to_string),
            ..Default::default()
        }
    }

    fn video(height: u32, fps: f64, codec: &str) -> Format {
        Format {
            vcodec: Some(codec.into()),
            acodec: Some("none".into()),
            height: Some(height),
            fps: Some(fps),
            filesize: Some(1024 * 1024 * height as u64),
            ..Default::default()
        }
    }

    fn info(formats: Vec<Format>) -> VideoInfo {
        VideoInfo {
            id: "x".into(),
            title: Some("t".into()),
            duration: Some(60.0),
            uploader: None,
            channel: None,
            formats,
            subtitles: HashMap::new(),
            automatic_captions: HashMap::new(),
            entries: None,
        }
    }

    #[test]
    fn une_seule_langue_donne_une_seule_entree() {
        let i = info(vec![audio(Some("en"), 128.0, None), audio(Some("en"), 64.0, None)]);
        let langs = audio_languages(&i);
        assert_eq!(langs.len(), 1);
        assert_eq!(langs[0].code, "en");
        assert_eq!(langs[0].best_abr, Some(128.0));
        assert_eq!(langs[0].bitrates, vec![128, 64]);
    }

    #[test]
    fn piste_originale_remonte_en_tete() {
        let i = info(vec![
            audio(Some("en"), 128.0, Some("English - dubbed")),
            audio(Some("fr"), 96.0, Some("French original")),
        ]);
        let langs = audio_languages(&i);
        assert_eq!(langs.len(), 2);
        assert_eq!(langs[0].code, "fr", "la piste originale doit être première");
        assert!(langs[0].is_original);
        assert_eq!(langs[0].label, "Français");
    }

    #[test]
    fn les_storyboards_ne_sont_pas_pris_pour_de_l_audio() {
        // Cas réel : yt-dlp expose des storyboards avec vcodec ET acodec à
        // "none". Sans le second test, ils créeraient une fausse langue et
        // déclencheraient un prompt inutile.
        let storyboard = Format {
            vcodec: Some("none".into()),
            acodec: Some("none".into()),
            format_note: Some("storyboard".into()),
            ..Default::default()
        };
        let i = info(vec![storyboard, audio(Some("en"), 128.0, None)]);
        let langs = audio_languages(&i);
        assert_eq!(langs.len(), 1, "un seul vrai flux audio");
        assert_eq!(langs[0].code, "en");
    }

    #[test]
    fn formats_sans_langue_sont_groupes_en_und() {
        let i = info(vec![audio(None, 128.0, None)]);
        let langs = audio_languages(&i);
        assert_eq!(langs.len(), 1);
        assert_eq!(langs[0].code, "und");
    }

    #[test]
    fn qualites_video_dedupliquees_et_triees() {
        let i = info(vec![
            video(1080, 30.0, "avc1.640028"),
            video(1080, 30.0, "vp09.00.40.08"),
            video(2160, 60.0, "av01.0.12M.08"),
            video(720, 30.0, "avc1.4d401f"),
        ]);
        let q = video_qualities(&i);
        assert_eq!(q.len(), 3, "1080p30 en double doit être fusionné");
        assert_eq!(q[0].height, 2160);
        assert_eq!(q[0].codec.as_deref(), Some("av1"));
        assert_eq!(q[2].height, 720);
    }

    #[test]
    fn qualites_video_ignorent_les_formats_muxes() {
        let muxed = Format {
            vcodec: Some("avc1.4d401f".into()),
            acodec: Some("mp4a.40.2".into()),
            height: Some(360),
            ..Default::default()
        };
        assert!(video_qualities(&info(vec![muxed])).is_empty());
    }

    #[test]
    fn debits_audio_filtres_par_langue() {
        let i = info(vec![
            audio(Some("fr"), 128.0, None),
            audio(Some("fr"), 64.0, None),
            audio(Some("en"), 256.0, None),
        ]);
        assert_eq!(audio_bitrates(&i, Some("fr")), vec![128, 64]);
        assert_eq!(audio_bitrates(&i, None), vec![256, 128, 64]);
    }

    #[test]
    fn sous_titres_manuels_masquent_les_auto() {
        let nil = serde_json::Value::Null;
        let mut i = info(vec![]);
        i.subtitles.insert("fr".into(), nil.clone());
        i.subtitles.insert("live_chat".into(), nil.clone());
        i.automatic_captions.insert("fr".into(), nil.clone());
        i.automatic_captions.insert("en".into(), nil);
        let tracks = subtitle_tracks(&i);
        assert_eq!(tracks.len(), 2, "live_chat exclu, fr non dupliqué");
        assert!(tracks.iter().any(|(c, _, auto)| c == "fr" && !*auto));
        assert!(tracks.iter().any(|(c, _, auto)| c == "en" && *auto));
    }

    #[test]
    fn resolution_des_codes_de_sous_titres() {
        let nil = serde_json::Value::Null;
        let mut i = info(vec![]);
        i.subtitles.insert("en".into(), nil.clone());
        // Codes réels de YouTube pour les pistes auto : « traduit depuis ».
        i.automatic_captions.insert("en-en".into(), nil.clone());
        i.automatic_captions.insert("fr-en".into(), nil);

        // Piste manuelle exacte : prioritaire, et non marquée auto.
        assert_eq!(resolve_subtitle_code(&i, "en"), Some(("en".into(), false)));
        // `fr` n'existe qu'en auto-traduit : on résout vers `fr-en`.
        assert_eq!(resolve_subtitle_code(&i, "fr"), Some(("fr-en".into(), true)));
        // Code auto exact.
        assert_eq!(resolve_subtitle_code(&i, "en-en"), Some(("en-en".into(), true)));
        // Langue absente.
        assert_eq!(resolve_subtitle_code(&i, "ja"), None);
    }

    #[test]
    fn libelles_de_langue() {
        assert_eq!(language_label("fr"), "Français");
        assert_eq!(language_label("pt-BR"), "Português (BR)");
        assert_eq!(language_label("xyz"), "xyz");
    }

    #[test]
    fn tailles_lisibles() {
        assert_eq!(human_size(512), "512 o");
        assert_eq!(human_size(1536), "1.5 Ko");
        assert_eq!(human_size(4_400_000_000), "4.1 Go");
    }

    #[test]
    fn durees_lisibles() {
        assert_eq!(human_duration(65.0), "1:05");
        assert_eq!(human_duration(3725.0), "1:02:05");
    }
}
