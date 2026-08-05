//! Palette, symboles et helpers d'affichage.

use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

use owo_colors::{OwoColorize, Style};

static COLOR: AtomicBool = AtomicBool::new(true);

/// Détermine une fois pour toutes si l'on colorise.
///
/// Respecte `NO_COLOR` (convention établie), l'absence de TTY (redirection vers
/// un fichier ou un pipe) et le flag `--no-color`.
pub fn init(force_off: bool) {
    let on = !force_off
        && std::env::var_os("NO_COLOR").is_none()
        && std::io::stdout().is_terminal();
    COLOR.store(on, Ordering::Relaxed);
}

pub fn enabled() -> bool {
    COLOR.load(Ordering::Relaxed)
}

/// Applique un style seulement si la couleur est active.
pub fn paint(text: &str, style: Style) -> String {
    if enabled() {
        text.style(style).to_string()
    } else {
        text.to_string()
    }
}

pub fn accent(t: &str) -> String {
    paint(t, Style::new().bright_cyan().bold())
}
pub fn title(t: &str) -> String {
    paint(t, Style::new().bold())
}
pub fn dim(t: &str) -> String {
    paint(t, Style::new().bright_black())
}
pub fn ok(t: &str) -> String {
    paint(t, Style::new().green())
}
pub fn warn(t: &str) -> String {
    paint(t, Style::new().yellow())
}
pub fn err(t: &str) -> String {
    paint(t, Style::new().red().bold())
}

// Symboles. On reste sur de l'ASCII étendu très largement supporté par les
// terminaux modernes ; en mode sans couleur on bascule sur du pur ASCII pour
// les environnements pauvres (CI, logs).
pub fn sym_ok() -> &'static str {
    if enabled() { "✓" } else { "[ok]" }
}
pub fn sym_err() -> &'static str {
    if enabled() { "✗" } else { "[!!]" }
}
pub fn sym_warn() -> &'static str {
    if enabled() { "!" } else { "[!]" }
}
pub fn sym_arrow() -> &'static str {
    if enabled() { "›" } else { ">" }
}

/// Bandeau d'en-tête.
pub fn header(text: &str) {
    println!("\n{} {}", accent(sym_arrow()), title(text));
}

pub fn info(text: &str) {
    println!("  {}", dim(text));
}

pub fn success(text: &str) {
    println!("{} {}", ok(sym_ok()), text);
}

pub fn warning(text: &str) {
    println!("{} {}", warn(sym_warn()), text);
}

pub fn failure(text: &str) {
    eprintln!("{} {}", err(sym_err()), text);
}

/// Tronque une chaîne à `max` caractères (pas octets — les titres YouTube sont
/// pleins d'emojis et de CJK), avec une ellipse.
pub fn truncate(s: &str, max: usize) -> String {
    let count = s.chars().count();
    if count <= max {
        return s.to_string();
    }
    let keep = max.saturating_sub(1);
    let mut out: String = s.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn troncature_respecte_les_caracteres_multioctets() {
        assert_eq!(truncate("abcdef", 10), "abcdef");
        assert_eq!(truncate("abcdef", 4), "abc…");
        // 6 caractères CJK, pas 18 octets.
        assert_eq!(truncate("日本語日本語", 4), "日本語…");
    }

    #[test]
    fn troncature_bord_zero() {
        assert_eq!(truncate("abc", 1), "…");
    }
}
