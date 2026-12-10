//! Recursos gráficos embebidos en el binario de Curlbrew: logotipo e imagen de fondo.
//!
//! Se decodifican una sola vez en `OnceLock<Pixels>` mediante `rune::image::png_rgba_bytes`
//! para que el árbol de vistas nunca vuelva a decodificar PNG en cada fotograma.

use std::sync::OnceLock;

use rune::Pixels;

/// Logotipo circular de la marca (256×256 RGBA con fondo transparente).
const LOGO_PNG: &[u8] = include_bytes!("../../../Resources/AppLogo.png");

/// Ilustración tramada de la fogata y las sillas (1200×630 RGB).
const BACKGROUND_PNG: &[u8] = include_bytes!("../../../Resources/AppBackground.png");

/// Decodifica un PNG embebido y lo deja en un `Pixels`.
///
/// Un PNG roto es un error de construcción, no una condición de ejecución: el asset viaja dentro
/// del binario, así que si no decodifica no hay nada que el usuario pueda hacer y una capa vacía
/// silenciosa sería peor que un fallo visible en el arranque. El `debug_assert` cubre las pruebas
/// y el `unwrap_or_else` vacío evita abortar una app ya instalada en un build de release.
fn decode(png: &'static [u8], name: &str) -> Pixels {
    match rune::image::png_rgba_bytes(png) {
        Some((width, height, rgba)) => {
            let pixels = Pixels::new();
            pixels.set(width, height, rgba);
            debug_assert_eq!(pixels.size(), (width, height), "{name} no llegó a Pixels");
            pixels
        }
        None => {
            debug_assert!(false, "{name} no decodifica: revisa Resources/{name}");
            Pixels::new()
        }
    }
}

/// Logotipo de Curlbrew listo para pintarse con `El::pixels_fit`.
pub fn app_logo() -> &'static Pixels {
    static LOGO: OnceLock<Pixels> = OnceLock::new();
    LOGO.get_or_init(|| decode(LOGO_PNG, "AppLogo.png"))
}

/// Máscara alfa de la imagen de fondo, lista para tintarse con `El::pixels_tint`.
///
/// La ilustración original tiene tinta oscura sobre un papel gris claro uniforme (~215).
/// Convertir la luminancia de la tinta en canal alfa permite tintar las marcas con el color
/// del tema activo (`k.c.text_base`) para que funcione igual de bien en modo claro y oscuro.
pub fn app_background() -> &'static Pixels {
    static BG: OnceLock<Pixels> = OnceLock::new();
    BG.get_or_init(|| {
        let Some((width, height, mut rgba)) = rune::image::png_rgba_bytes(BACKGROUND_PNG) else {
            debug_assert!(false, "AppBackground.png no decodifica: revisa Resources/");
            return Pixels::new();
        };
        for px in rgba.as_chunks_mut::<4>().0 {
            let luma =
                (u32::from(px[0]) * 77 + u32::from(px[1]) * 150 + u32::from(px[2]) * 29) >> 8;
            // El fondo gris claro (~212..220) queda completamente transparente; los puntos
            // oscuros del tramado alcanzan alfa completo para tintarse limpiamente.
            let ink = 200_u32.saturating_sub(luma);
            let alpha = ((ink * 255) / 145).min(255) as u8;
            px[0] = 255;
            px[1] = 255;
            px[2] = 255;
            px[3] = alpha;
        }
        let pixels = Pixels::new();
        pixels.set(width, height, rgba);
        pixels
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_logo_and_background_decode_cleanly() {
        let (lw, lh, lrgba) = rune::image::png_rgba_bytes(LOGO_PNG).expect("logo PNG válido");
        assert_eq!((lw, lh), (256, 256));
        assert_eq!(lrgba.len(), (lw * lh * 4) as usize);

        let (bw, bh, brgba) =
            rune::image::png_rgba_bytes(BACKGROUND_PNG).expect("background PNG válido");
        assert_eq!((bw, bh), (1200, 630));
        assert_eq!(brgba.len(), (bw * bh * 4) as usize);
    }

    /// El fallo silencioso que este módulo tenía: el PNG decodifica, pero si `set` no surte
    /// efecto el `OnceLock` cachea un `Pixels` vacío para siempre y la interfaz pinta un hueco.
    #[test]
    fn cached_pixels_are_never_empty() {
        assert_eq!(
            app_logo().size(),
            (256, 256),
            "el logo cacheado tiene tamaño"
        );
        assert_eq!(
            app_background().size(),
            (1200, 630),
            "el fondo cacheado tiene tamaño"
        );
    }

    /// El tramado se invierte a máscara alfa: el papel claro queda transparente y la tinta no.
    #[test]
    fn background_is_a_tintable_alpha_mask() {
        let (width, height, rgba) =
            rune::image::png_rgba_bytes(BACKGROUND_PNG).expect("background PNG válido");
        let mut opaque = 0usize;
        let mut clear = 0usize;
        for px in rgba.as_chunks::<4>().0 {
            let luma =
                (u32::from(px[0]) * 77 + u32::from(px[1]) * 150 + u32::from(px[2]) * 29) >> 8;
            let ink = 200_u32.saturating_sub(luma);
            let alpha = ((ink * 255) / 145).min(255) as u8;
            if alpha == 0 {
                clear += 1;
            } else if alpha == 255 {
                opaque += 1;
            }
        }
        let total = (width * height) as usize;
        assert!(clear > total / 10, "el papel debe quedar transparente");
        assert!(opaque > 0, "la tinta debe alcanzar alfa completo");
    }
}
