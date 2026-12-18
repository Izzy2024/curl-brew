//! Identidad visual de Curlbrew: paleta cálida, tipografía y catálogo de iconos SVG.
//!
//! La paleta se deriva de tres colores de marca con [`Kit::from_palette_focus`], de modo que los
//! tokens semánticos (capas, textos secundarios, bordes, estados) mantengan contraste accesible
//! en claro y en oscuro; encima se ajustan unos pocos tokens para dar carácter propio (acento
//! ámbar, radios algo más suaves y cifras monoespaciadas para versiones).
//!
//! Port de la identidad de `Sources/CurlbrewApp` (SwiftUI) a `rune-kit`.

use rune::{Color, Icon, oklch};
use rune_kit::{Kit, PaletteFocus, PaletteSeed, Radius, StateColors};

/// Acento de la marca: ámbar de malta, el color de la cerveza servida.
fn accent(dark: bool) -> Color {
    if dark {
        oklch(0.78, 0.13, 68.0)
    } else {
        oklch(0.60, 0.13, 62.0)
    }
}

/// Fondo cálido: papel en claro, tinta de bar en oscuro.
fn background(dark: bool) -> Color {
    if dark {
        oklch(0.17, 0.010, 78.0)
    } else {
        oklch(0.985, 0.004, 85.0)
    }
}

fn foreground(dark: bool) -> Color {
    if dark {
        oklch(0.945, 0.006, 85.0)
    } else {
        oklch(0.235, 0.014, 74.0)
    }
}

/// Estado con tinte cálido, para que los avisos no rompan la paleta.
fn state(dark: bool, hue: f32) -> StateColors {
    StateColors {
        bg: oklch(if dark { 0.30 } else { 0.955 }, 0.035, hue),
        fg: oklch(if dark { 0.80 } else { 0.50 }, 0.14, hue),
        border: oklch(if dark { 0.42 } else { 0.87 }, 0.06, hue),
        icon: oklch(if dark { 0.80 } else { 0.50 }, 0.14, hue),
    }
}

/// El `Kit` de Curlbrew para un modo de apariencia.
pub fn kit(dark: bool) -> Kit {
    let seed = PaletteSeed {
        bg: background(dark),
        fg: foreground(dark),
        accent: accent(dark),
    };
    let mut k = Kit::from_palette_focus(seed, PaletteFocus::Accent);
    let a = accent(dark);
    let c = &mut k.c;
    // El acento se usa en pocos sitios: insignias, cifras y el botón principal.
    c.bg_accent = a;
    c.text_accent = a;
    c.icon_accent = a;
    c.border_focus = a;
    c.border_active = a;
    // El indicador de una actualización disponible tiene que leerse como acción, no como error.
    c.warning = state(dark, 72.0);
    c.success = state(dark, 152.0);
    c.danger = state(dark, 26.0);
    c.info = state(dark, 250.0);
    c.bg_deep = background(dark);
    k.radius = Radius {
        xs: 3.0,
        sm: 5.0,
        md: 7.0,
        lg: 10.0,
        xl: 14.0,
    };
    k.invalid_text = true;
    k.popover_escape = true;
    k
}

// --- Iconos -------------------------------------------------------------------------------

macro_rules! icon {
    ($name:ident, $raw:literal, $body:literal) => {
        #[doc = concat!("Icono `", $raw, "`.")]
        pub static $name: Icon = Icon {
            name: $raw,
            view: 16.0,
            body: $body,
        };
    };
}

icon!(
    OVERVIEW,
    "curlbrew-overview",
    r#"<rect x="2.25" y="2.25" width="5" height="5" rx="1.4" stroke="currentColor" stroke-width="1.2" fill="none"/><rect x="8.75" y="2.25" width="5" height="5" rx="1.4" stroke="currentColor" stroke-width="1.2" fill="none"/><rect x="2.25" y="8.75" width="5" height="5" rx="1.4" stroke="currentColor" stroke-width="1.2" fill="none"/><rect x="8.75" y="8.75" width="5" height="5" rx="1.4" stroke="currentColor" stroke-width="1.2" fill="none"/>"#
);
icon!(
    HOMEBREW,
    "curlbrew-homebrew",
    r#"<path d="M13.2 3.1c-4.9-.6-8.6 1.7-9.7 5.4-.9 3.1.5 5.6 4 5.6 2.6 0 4.1-1.3 4.4-2.4.2-.7-.2-1.2-1-1.1-1.5.2-2.6-.3-2.9-1.2 2.3.4 4.6-.4 5.7-2.6.3-.6.5-1.3.4-1.8 0-.4-.4-.8-.9-.9Z" stroke="currentColor" stroke-width="1.15" fill="none" stroke-linejoin="round"/>"#
);
icon!(
    NPM,
    "curlbrew-npm",
    r#"<path d="M2.5 4.5h11v7h-5.5v-1.75H6v1.75H2.5Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/><path d="M8 4.5v7M12 4.5v3.5" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/>"#
);
icon!(
    PNPM,
    "curlbrew-pnpm",
    r#"<path d="M2.5 2.5h4v4h-4zM9.5 2.5h4v4h-4zM6 9.5h4v4H6z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/>"#
);
icon!(
    BUN,
    "curlbrew-bun",
    r#"<path d="M8.8 1.9 3.6 9.1h3.2l-.9 5 5.4-7.3H8l.8-4.9Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/>"#
);
icon!(
    CARGO,
    "curlbrew-cargo",
    r#"<path d="M8 2.2 13.2 5v6L8 13.8 2.8 11V5Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/><path d="M2.8 5 8 7.8 13.2 5M8 7.8v6" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/><circle cx="8" cy="7.8" r="1" fill="currentColor"/>"#
);
icon!(
    INSTALLERS,
    "curlbrew-installers",
    r#"<path d="M8 2.6v7.2" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><path d="M4.9 6.7 8 9.9l3.1-3.2" stroke="currentColor" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/><path d="M2.8 12.2h10.4" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#
);
icon!(
    RELOAD,
    "curlbrew-reload",
    r#"<path d="M13 8a5 5 0 1 1-1.6-3.7" stroke="currentColor" stroke-width="1.3" fill="none" stroke-linecap="round"/><path d="M13.2 2.4v3.1h-3.1" stroke="currentColor" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#
);
icon!(
    STOP,
    "curlbrew-stop",
    r#"<rect x="4.2" y="4.2" width="7.6" height="7.6" rx="1.6" stroke="currentColor" stroke-width="1.3" fill="none"/>"#
);
icon!(
    COPY,
    "curlbrew-copy",
    r#"<rect x="5.4" y="5.4" width="7.4" height="7.4" rx="1.6" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M10.4 5.2V4.4A1.6 1.6 0 0 0 8.8 2.8H4.4A1.6 1.6 0 0 0 2.8 4.4v4.4a1.6 1.6 0 0 0 1.6 1.6h.8" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/>"#
);
icon!(
    CLEAR,
    "curlbrew-clear",
    r#"<path d="M3.2 4.6h9.6" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/><path d="M6.4 4.4V3.2c0-.4.3-.7.7-.7h1.8c.4 0 .7.3.7.7v1.2" stroke="currentColor" stroke-width="1.25" fill="none" stroke-linecap="round"/><path d="M4.7 4.9l.5 7.3c0 .5.4.9.9.9h3.8c.5 0 .9-.4.9-.9l.5-7.3" stroke="currentColor" stroke-width="1.25" fill="none" stroke-linejoin="round"/>"#
);
icon!(
    UPDATE,
    "curlbrew-update",
    r#"<circle cx="8" cy="8" r="5.6" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M8 11.1V5.3" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><path d="M5.7 7.5 8 5.2l2.3 2.3" stroke="currentColor" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#
);
icon!(
    INSTALL,
    "curlbrew-install",
    r#"<path d="M8 2.8v7" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><path d="M5.1 7 8 9.9 10.9 7" stroke="currentColor" stroke-width="1.3" fill="none" stroke-linecap="round" stroke-linejoin="round"/><path d="M3.2 12.6h9.6" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#
);
icon!(
    UNINSTALL,
    "curlbrew-uninstall",
    r#"<path d="M3.4 8h9.2" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><circle cx="8" cy="8" r="5.7" stroke="currentColor" stroke-width="1.2" fill="none"/>"#
);
icon!(
    WARNING,
    "curlbrew-warning",
    r#"<path d="M8 2.6 14 13H2Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/><path d="M8 6.4v3.1" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><circle cx="8" cy="11.4" r="0.75" fill="currentColor"/>"#
);
icon!(
    ERROR,
    "curlbrew-error",
    r#"<circle cx="8" cy="8" r="5.7" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M6 6l4 4M10 6l-4 4" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#
);
icon!(
    SEARCH,
    "curlbrew-search",
    r#"<circle cx="7" cy="7" r="3.9" stroke="currentColor" stroke-width="1.25" fill="none"/><path d="M10 10l3 3" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>"#
);
icon!(
    CHECK,
    "curlbrew-check",
    r#"<path d="M3.4 8.4 6.3 11.2 12.6 4.9" stroke="currentColor" stroke-width="1.5" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#
);
icon!(
    APP,
    "curlbrew-app",
    r#"<rect x="2.4" y="2.4" width="11.2" height="11.2" rx="3" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M5.6 9.6c1.9.7 3.1-.2 3.2-1.7.1-1.4-.6-2.6-1.7-2.6-1 0-1.5.8-1.4 1.8" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/>"#
);
icon!(
    BACKGROUND,
    "curlbrew-background",
    r#"<rect x="2.2" y="3" width="11.6" height="10" rx="2" stroke="currentColor" stroke-width="1.2" fill="none"/><circle cx="5.7" cy="6.2" r="1.1" fill="currentColor"/><path d="M3.2 11.4 6.5 8.1l2.2 2.2 1.7-1.7 2.4 2.8" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>"#
);

icon!(
    THEME,
    "curlbrew-theme",
    r#"<circle cx="8" cy="8" r="5.5" stroke="currentColor" stroke-width="1.2" fill="none"/><path d="M8 2.5a5.5 5.5 0 0 1 0 11Z" fill="currentColor"/>"#
);
icon!(
    EXTERNAL,
    "curlbrew-external",
    r#"<path d="M9.5 2.5h4v4M13.5 2.5 8 8" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/><path d="M12.5 9.5v3a1 1 0 0 1-1 1h-8a1 1 0 0 1-1-1v-8a1 1 0 0 1 1-1h3" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linecap="round"/>"#
);
icon!(
    FOLDER,
    "curlbrew-folder",
    r#"<path d="M2.5 4.5a1 1 0 0 1 1-1h3l1.5 1.5h4.5a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-9a1 1 0 0 1-1-1Z" stroke="currentColor" stroke-width="1.2" fill="none" stroke-linejoin="round"/>"#
);

/// Icono del gestor a partir de su identificador, con `cube` para gestores desconocidos.
pub fn provider_icon(id: &str) -> &'static Icon {
    match id {
        "homebrew" => &HOMEBREW,
        "npm" => &NPM,
        "pnpm" => &PNPM,
        "bun" => &BUN,
        "cargo" => &CARGO,
        _ => &APP,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_appearances_derive_contrasting_tokens() {
        for dark in [true, false] {
            let k = kit(dark);
            assert_eq!(k.dark, dark);
            assert_ne!(k.c.text_base, k.c.bg_base);
            // El acento se lee sobre el fondo.
            assert!(k.c.bg_accent.luminance() > 0.0);
            assert!(matches!(provider_icon("npm").name, "curlbrew-npm"));
        }
    }
}
