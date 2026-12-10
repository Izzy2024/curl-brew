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

/// Logotipo de Curlbrew listo para pintarse con `El::pixels_fit`.
pub fn app_logo() -> &'static Pixels {
    static LOGO: OnceLock<Pixels> = OnceLock::new();
    LOGO.get_or_init(|| {
        let pixels = Pixels::new();
        if let Some((width, height, rgba)) = rune::image::png_rgba_bytes(LOGO_PNG) {
            pixels.set(width, height, rgba);
        }
        pixels
    })
}

/// Máscara alfa de la imagen de fondo, lista para tintarse con `El::pixels_tint`.
///
/// La ilustración original tiene tinta oscura sobre un papel gris claro uniforme (~215).
/// Convertir la luminancia de la tinta en canal alfa permite tintar las marcas con el color
/// del tema activo (`k.c.text_base`) para que funcione igual de bien en modo claro y oscuro.
pub fn app_background() -> &'static Pixels {
    static BG: OnceLock<Pixels> = OnceLock::new();
    BG.get_or_init(|| {
        let pixels = Pixels::new();
        if let Some((width, height, mut rgba)) = rune::image::png_rgba_bytes(BACKGROUND_PNG) {
            for px in rgba.as_chunks_mut::<4>().0 {
                let luma = (u32::from(px[0]) * 77
                    + u32::from(px[1]) * 150
                    + u32::from(px[2]) * 29)
                    >> 8;
                // El fondo gris claro (~212..220) queda completamente transparente; los puntos
                // oscuros del tramado alcanzan alfa completo para tintarse limpiamente.
                let ink = 200_u32.saturating_sub(luma);
                let alpha = ((ink * 255) / 145).min(255) as u8;
                px[0] = 255;
                px[1] = 255;
                px[2] = 255;
                px[3] = alpha;
            }
            pixels.set(width, height, rgba);
        }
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

        // Asegura que ambos `OnceLock<Pixels>` inicializan sin pánico.
        let _ = app_logo();
        let _ = app_background();
    }
}
