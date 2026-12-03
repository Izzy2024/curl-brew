//! El estado vacío de "Actualizaciones pendientes": el nombre de la app y la bolita.
//!
//! La marca de Curlbrew no es un círculo: es un yin-yang, dos mitades en curva con un punto en
//! cada una. Por eso "curve view" no es aquí un adorno — todo lo que se dibuja son curvas, y el
//! conjunto gira sobre su propio centro con la costura en movimiento.
//!
//! Cuando no hay nada que actualizar, la bolita gira despacio y el nombre entra en cascada. Cuando
//! hay actualizaciones pendientes, el giro se detiene y la bolita mira al primer gestor con
//! updates: el silencio es la información. Todo se congela bajo Reduce Motion.
//!
//! Animación declarativa, sin motor de física: cada pieza entra con un `Tween` de offset y
//! opacidad, y el giro usa [`rune::LoopSpec`], que el runtime evalúa en el reloj sin reconstruir
//! la vista. Ver `docs/superpowers/plans/animation-todo-al-dia.md`.

use rune::{El, Live, LoopSpec, canvas, text};
use rune_kit::Kit;

/// El nombre de la aplicación, como se escribe en la interfaz.
pub const WORDMARK: &str = "Curlbrew";

/// Cada cuánto cae una pieza del nombre.
const STAGGER: f64 = 0.032;
/// Lo que tarda una pieza en caer.
const DROP: f64 = 0.42;
/// Cuánto sube cada pieza antes de caer (puntos, se interpola a opacidad cero).
const RISE: f32 = 14.0;
const RISE_POINTS: [f32; 2] = [0.0, -RISE];

/// Una vuelta de la bolita en reposo, y la que hace con el puntero encima.
const SPIN_CALM: f64 = 14.0;
const SPIN_NEAR: f64 = 1.15;

/// Diámetro de la bolita, que fija la altura del bloque.
const BALL: f32 = 40.0;
/// El nombre se pinta más grande que cualquier token de la escala: es el protagonista del estado
/// vacío, no un rótulo más.
const NAME_SIZE: f32 = 26.0;
const NAME_WEIGHT: f32 = 600.0;
const NAME_LINE: f32 = 30.0;

/// Estado de la animación. Vive en `AppState` como los demás `Live`, para que sobreviva a los
/// rebuilds de la vista.
pub struct TitleFx {
    /// Opacidad de cada pieza del nombre (0 escondida, 1 puesta).
    pieces: Vec<Live<f32>>,
    /// Desplazamiento de cada pieza, en puntos.
    offsets: Vec<Live<[f32; 2]>>,
    /// Lo mismo para la línea de detalle, que llega la última.
    detail_opacity: Live<f32>,
    detail_offset: Live<[f32; 2]>,
    /// Instante del primer fotograma de la entrada; `None` hasta que la vista se pinta una vez.
    started_at: Option<f64>,
    /// Último avance aplicado, para no repetir trabajo en fotogramas sin cambios.
    applied: f64,
    /// El puntero está encima de la bolita: gira más rápido.
    hover: bool,
}

impl Default for TitleFx {
    fn default() -> Self {
        let mut fx = Self {
            pieces: Vec::new(),
            offsets: Vec::new(),
            detail_opacity: Live::new(0.0),
            detail_offset: Live::new([0.0, -RISE]),
            started_at: None,
            applied: f64::NEG_INFINITY,
            hover: false,
        };
        fx.restart();
        fx
    }
}

impl TitleFx {
    /// Vuelve a esconder las piezas para que la entrada se reproduzca en el siguiente fotograma.
    ///
    /// Se llama al arrancar y cada vez que se pasa de "hay actualizaciones" a "todo al día":
    /// la cascada es la recompensa de haber terminado.
    pub fn restart(&mut self) {
        self.pieces = WORDMARK.chars().map(|_| Live::new(0.0)).collect();
        self.offsets = WORDMARK.chars().map(|_| Live::new(RISE_POINTS)).collect();
        self.detail_opacity = Live::new(0.0);
        self.detail_offset = Live::new(RISE_POINTS);
        self.started_at = None;
        self.applied = f64::NEG_INFINITY;
    }

    /// Segundos por vuelta: rápida con el puntero encima, lenta en reposo.
    fn spin(&self) -> f64 {
        if self.hover { SPIN_NEAR } else { SPIN_CALM }
    }

    pub fn set_hover(&mut self, hover: bool) {
        self.hover = hover;
    }

    /// Cuánto dura la entrada completa, para saber cuándo pedir el último fotograma.
    fn entrance_end() -> f64 {
        WORDMARK.len() as f64 * STAGGER + DROP
    }

    /// Avanza la entrada hasta `now`. Devuelve `true` mientras queden fotogramas por pintar.
    ///
    /// El primer `now` arranca el reloj: así la entrada empieza en el fotograma en que la vista
    /// existe de verdad y no mientras los datos todavía se están cargando.
    pub fn step(&mut self, now: f64) -> bool {
        let start = *self.started_at.get_or_insert(now);
        let elapsed = now - start;
        if elapsed <= self.applied {
            return false;
        }
        self.applied = elapsed;
        // `eased` recibe progreso 0..1: el tiempo de cada pieza se normaliza por lo que dura la
        // caída, si no la curva se estira y las piezas se quedan a medias.
        for (index, (opacity, offset)) in self.pieces.iter().zip(&self.offsets).enumerate() {
            let t = eased((elapsed - index as f64 * STAGGER) / DROP);
            opacity.set(t);
            offset.set([0.0, -RISE * (1.0 - t)]);
        }
        let t = eased((elapsed - WORDMARK.len() as f64 * STAGGER) / DROP);
        self.detail_opacity.set(t);
        self.detail_offset.set([0.0, -RISE * (1.0 - t)]);
        elapsed < Self::entrance_end()
    }
}

/// Curva de la caída: arranca rápido y frena al llegar. Equivalente a
/// `cubic-bezier(.2,.9,.3,1.08)` en lo que importa — llega con un rebote mínimo.
fn eased(x: f64) -> f32 {
    let t = x.clamp(0.0, 1.0);
    // easeOutBack suave: se pasa un poco del 1 y vuelve, que es el golpe de la pieza al caer.
    let c = std::f64::consts::PI * 1.15;
    let s = (t * c).sin() * (1.0 - t).powf(2.4);
    (1.0 - (1.0 - t).powi(3) + s * 0.06).clamp(0.0, 1.0) as f32
}

/// Pinta el estado vacío completo: bolita, nombre y detalle.
///
/// Solo se llega aquí cuando no hay nada pendiente, así que la bolita siempre gira y la cascada
/// siempre corre: es la recompensa de haber terminado.
pub fn title(k: &Kit, fx: &TitleFx) -> El {
    let ink = k.c.text_base;
    let mut pieces = rune::row().gap(0.0).center_y();
    for (index, ch) in WORDMARK.chars().enumerate() {
        let mut cell = text(ch.to_string())
            .font(rune::TextStyle::new(NAME_SIZE, NAME_WEIGHT).lh(NAME_LINE))
            .color(ink)
            .live_opacity(&fx.pieces[index])
            .live_offset(&fx.offsets[index]);
        // La "C" abre la palabra: un punto de ajuste óptico a la izquierda.
        if index == 0 {
            cell = cell.ml(-1.0);
        }
        pieces = pieces.child(cell);
    }
    let name = pieces
        .key("title-wordmark")
        .min_h(NAME_LINE)
        .role("heading")
        .label(WORDMARK);

    // El giro lo evalúa el runtime en el reloj: no pide fotogramas propios ni reconstruye la
    // vista. Al pasar el puntero, el bloque se repinta con la vuelta rápida.
    let ball = canvas(ball_shape(ink, k.c.bg_deep))
        .key("title-ball")
        .size(BALL, BALL)
        .looping(LoopSpec::rotation(fx.spin()))
        .on_hover_change(|s: &mut crate::state::AppState, inside, _tx| {
            s.title_fx.set_hover(inside);
        })
        .a11y_hidden();

    rune::col()
        .key("title-fx")
        .w_full()
        .items_center()
        .gap(14.0)
        .py(30.0)
        .child(rune::row().center_y().gap(14.0).child(ball).child(name))
        .child(
            text("Ningún gestor tiene una versión nueva publicada.")
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .live_opacity(&fx.detail_opacity)
                .live_offset(&fx.detail_offset)
                .wrap(),
        )
}

/// La bolita: un yin-yang de dos mitades, dibujado con arcos y círculos.
///
/// El contorno son dos semicírculos de radio `r`; el eje son dos arcos de radio `r/2`, uno que
/// sube y otro que baja, y cada mitad lleva su punto en el centro. Se declara en un `view_box`
/// del tamaño del layout para que la curva no se vea facetada en pantallas densas.
fn ball_shape(ink: rune::Color, paper: rune::Color) -> rune::Shape {
    use rune::Shape;
    let r = BALL / 2.0;
    let c = r;
    let d = r * 2.0;
    let half = r / 2.0;
    let dot = r / 4.0;
    let dot_d = dot * 2.0;
    // `format!` no interpola un menos delante de la expresión: los desplazamientos negativos se
    // calculan aquí y se pasan como valor.
    let back = -d;
    let up_r = -r;

    // Disco completo con la tinta, y encima la media luna de papel.
    //
    // El sentido de los arcos no es simétrico y hay que elegirlo: con la media luna hacia la
    // derecha —como el AppIcon— el borde se recorre en sentido antihorario (`sweep = 0`), el
    // arco de la mitad superior sube (`1`) y el de la inferior baja (`0`). Barrer en 1/1/0 da la
    // imagen especular, que no es la marca.
    let disc = format!(
        "M{c},{y} a{r},{r} 0 0 1 0,{d} a{r},{r} 0 0 1 0,{back} z",
        y = c - r
    );
    let yin = format!(
        "M{c},{y} a{r},{r} 0 0 0 0,{d} a{half},{half} 0 0 1 0,{up_r} a{half},{half} 0 0 0 0,{up_r} z",
        y = c - r,
    );
    // Los puntos van centrados en cada mitad: el oscuro en la clara (arriba), el claro en la
    // oscura (abajo).
    let dot_path = |y: f32| {
        format!(
            "M{c},{y} a{dot},{dot} 0 0 1 0,{dot_d} a{dot},{dot} 0 0 1 0,{down} z",
            down = -dot_d
        )
    };
    let dot_light = c - half - dot;
    let dot_dark = c + half - dot;

    Shape::new()
        .fill_svg(&disc, paper)
        .fill_svg(&yin, ink)
        .fill_svg(&dot_path(dot_light), ink)
        .fill_svg(&dot_path(dot_dark), paper)
        .view_box(BALL, BALL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wordmark_is_the_app_name() {
        assert_eq!(WORDMARK, "Curlbrew");
    }

    #[test]
    fn the_entrance_hides_every_piece_then_puts_them() {
        let mut fx = TitleFx::default();
        assert!(
            fx.pieces.iter().all(|p| p.get() == 0.0),
            "empieza escondido"
        );
        // La cascada dura varios fotogramas, así que el primero pide el siguiente.
        assert!(fx.step(0.0), "pide el siguiente fotograma");
        // La cascada dura `entrance_end()`: con "Curlbrew" son 8 piezas, 0,676 s.
        assert!(
            TitleFx::entrance_end() > 0.5,
            "no ha terminado a media caída"
        );
        fx.step(TitleFx::entrance_end());
        assert!(fx.pieces.iter().all(|p| p.get() == 1.0), "termina puesto");
        assert!(
            !fx.step(TitleFx::entrance_end() + 1.0),
            "deja de pedir fotogramas"
        );
    }

    #[test]
    fn pieces_arrive_in_order() {
        let mut fx = TitleFx::default();
        fx.step(0.0);
        fx.step(STAGGER * 2.0);
        let first = fx.pieces[0].get();
        let last = fx.pieces[WORDMARK.len() - 1].get();
        assert!(
            first > last,
            "la primera pieza va por delante: {first} vs {last}"
        );
    }

    #[test]
    fn restarting_runs_the_entrance_again() {
        let mut fx = TitleFx::default();
        fx.step(0.0);
        fx.step(TitleFx::entrance_end());
        assert!(fx.pieces.iter().all(|p| p.get() == 1.0));

        fx.restart();
        assert!(
            fx.pieces.iter().all(|p| p.get() == 0.0),
            "vuelve a esconderse"
        );
        assert!(fx.step(0.7), "y pide fotogramas otra vez");
    }

    #[test]
    fn hovering_speeds_the_ball_up_and_leaving_slows_it_down() {
        let mut fx = TitleFx::default();
        assert_eq!(fx.spin(), SPIN_CALM);
        fx.set_hover(true);
        assert_eq!(fx.spin(), SPIN_NEAR);
        fx.set_hover(false);
        assert_eq!(fx.spin(), SPIN_CALM);
    }

    #[test]
    fn the_spin_is_always_a_positive_period() {
        let mut fx = TitleFx::default();
        assert!(fx.spin() > 0.0);
        fx.set_hover(true);
        assert!(fx.spin() > 0.0, "un periodo cero dividiría en el reloj");
    }

    #[test]
    fn the_easing_lands_exactly_on_one_and_never_overshoots_the_bounds() {
        assert_eq!(eased(-1.0), 0.0);
        assert_eq!(eased(0.0), 0.0);
        assert!((eased(1.0) - 1.0).abs() < 1e-6);
        assert!((eased(2.0) - 1.0).abs() < 1e-6);
        for i in 0..=100 {
            let v = eased(f64::from(i) / 100.0);
            assert!((0.0..=1.0).contains(&v), "{v} fuera de rango");
        }
    }

    #[test]
    fn the_ball_is_a_yin_yang_not_a_plain_disc() {
        let shape = ball_shape(rune::Color::WHITE, rune::Color::BLACK);
        assert!(!shape.is_empty(), "la bolita dibuja algo");
        assert!(shape.overlaps(), "las dos mitades se solapan en el eje");
    }
}
