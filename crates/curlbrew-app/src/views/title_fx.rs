//! El estado vacío de "Actualizaciones pendientes": el nombre de la app y la bolita.
//!
//! La marca de Curlbrew no es un círculo: es un yin-yang, dos mitades en curva con un punto en
//! cada una. Por eso "curve view" no es aquí un adorno — todo lo que se dibuja son curvas, y el
//! conjunto gira sobre su propio centro.
//!
//! La bolita **espera quieta** hasta que alguien la toca. Al tocarla da un salto, se inclina y
//! arranca a girar; el giro sigue hasta el siguiente toque. Es la diferencia entre un adorno que
//! se mueve solo y algo con lo que se puede jugar.
//!
//! El giro no usa [`rune::LoopSpec`]: ese camino solo rota elementos con icono
//! (`LoopKind::Rotation` exige `n.vis.icon`), y la bolita es un `canvas` de arcos. Se avanza a
//! mano desde `tick`, con el mismo reloj del fotograma, y solo mientras hay algo que animar: en
//! reposo la app no pide ni un fotograma.
//!
//! Ver `docs/superpowers/plans/animation-todo-al-dia.md`.

use rune::{El, Live, Shape, canvas, text};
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

/// Una vuelta completa de la bolita cuando está girando.
const SPIN_PERIOD: f64 = 3.2;
/// Cuánto dura el salto del toque, cuánto se levanta y cuánto se inclina en su punto más alto.
const HOP: f64 = 0.46;
const HOP_LIFT: f32 = 9.0;
const HOP_TILT: f32 = 0.13;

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
    /// Ángulo de la bolita, en radianes.
    angle: f32,
    /// `true` cuando el usuario ya la tocó: desde entonces gira.
    spinning: bool,
    /// Instante del primer toque: el origen del giro. No cambia con los toques siguientes, para
    /// que el ángulo no salte al dar el salto.
    spun_from: Option<f64>,
    /// Instante en que empezó el salto; `None` si no hay salto en curso.
    hop_at: Option<f64>,
}

impl Default for TitleFx {
    fn default() -> Self {
        let mut fx = Self {
            pieces: Vec::new(),
            offsets: Vec::new(),
            detail_opacity: Live::new(0.0),
            detail_offset: Live::new(RISE_POINTS),
            started_at: None,
            applied: f64::NEG_INFINITY,
            angle: 0.0,
            spinning: false,
            spun_from: None,
            hop_at: None,
        };
        fx.restart();
        fx
    }
}

impl TitleFx {
    /// Vuelve a esconder las piezas para que la entrada se reproduzca en el siguiente fotograma.
    ///
    /// Se llama al arrancar y cada vez que se pasa de "hay actualizaciones" a "todo al día": la
    /// cascada es la recompensa de haber terminado. No toca el giro: si la bolita ya estaba
    /// girando, sigue girando.
    pub fn restart(&mut self) {
        self.pieces = WORDMARK.chars().map(|_| Live::new(0.0)).collect();
        self.offsets = WORDMARK.chars().map(|_| Live::new(RISE_POINTS)).collect();
        self.detail_opacity = Live::new(0.0);
        self.detail_offset = Live::new(RISE_POINTS);
        self.started_at = None;
        self.applied = f64::NEG_INFINITY;
    }

    /// El usuario tocó la bolita: salta, se inclina y arranca a girar.
    ///
    /// El primer toque la pone en marcha; los siguientes solo añaden el salto. El giro no se
    /// detiene solo.
    pub fn poke(&mut self, now: f64) {
        self.spinning = true;
        self.spun_from.get_or_insert(now);
        self.hop_at = Some(now);
        if self.started_at.is_none() {
            // Sin fotograma previo (nadie había animado nada) el salto necesita un ancla.
            self.started_at = Some(now);
        }
    }

    /// Cuánto dura la entrada completa, para saber cuándo pedir el último fotograma.
    fn entrance_end() -> f64 {
        WORDMARK.len() as f64 * STAGGER + DROP
    }

    /// Avanza la entrada y el giro hasta `now`.
    ///
    /// Devuelve `true` mientras queden fotogramas por pintar. En reposo —entrada terminada,
    /// bolita quieta y ningún salto— devuelve `false` y la app deja de pedir frames.
    pub fn step(&mut self, now: f64) -> bool {
        let start = *self.started_at.get_or_insert(now);
        let mut busy = false;

        let elapsed = now - start;
        if elapsed > self.applied {
            self.applied = elapsed;
            // `eased` recibe progreso 0..1: el tiempo de cada pieza se normaliza por lo que dura
            // la caída, si no la curva se estira y las piezas se quedan a medias.
            for (index, (opacity, offset)) in self.pieces.iter().zip(&self.offsets).enumerate() {
                let t = eased((elapsed - index as f64 * STAGGER) / DROP);
                opacity.set(t);
                offset.set([0.0, -RISE * (1.0 - t)]);
            }
            let t = eased((elapsed - WORDMARK.len() as f64 * STAGGER) / DROP);
            self.detail_opacity.set(t);
            self.detail_offset.set([0.0, -RISE * (1.0 - t)]);
            if elapsed < Self::entrance_end() {
                busy = true;
            }
        }

        if self.spinning {
            // El ángulo se deriva del reloj en vez de acumularse fotograma a fotograma: así no se
            // desfasa con frames irregulares y el giro arranca exacto donde toca. Durante el
            // salto sigue girando: el arco se suma encima.
            let from = self.spun_from.unwrap_or(now);
            self.angle =
                ((now - from) / SPIN_PERIOD).rem_euclid(1.0) as f32 * std::f32::consts::TAU;
            busy = true;
        } else if self.hop_at.is_some() {
            // Sin giro todavía, pero el salto está en el aire y hay que pintarlo.
            busy = true;
        }

        if let Some(at) = self.hop_at {
            if now - at >= HOP {
                self.hop_at = None;
            } else {
                busy = true;
            }
        }
        busy
    }

    /// Altura y giro que la bolita presenta en `now`.
    ///
    /// El salto es un arco: sube, se inclina en el aire y cae de vuelta. Se calcula desde el
    /// tiempo transcurrido, así que no depende del ritmo de los fotogramas.
    pub fn pose(&self, now: f64) -> (f32, f32) {
        let Some(at) = self.hop_at else {
            return (0.0, self.angle);
        };
        let t = ((now - at) / HOP).clamp(0.0, 1.0) as f32;
        // sin(pi·t) es cero al salir y al volver, y uno en el punto más alto.
        let arc = (std::f32::consts::PI * t).sin();
        (-HOP_LIFT * arc, self.angle + HOP_TILT * arc)
    }

    /// `true` cuando la bolita gira (ya fue tocada al menos una vez).
    pub fn spinning(&self) -> bool {
        self.spinning
    }
}

/// Curva de la caída: arranca rápido y frena al llegar, con un golpe mínimo al final.
fn eased(x: f64) -> f32 {
    let t = x.clamp(0.0, 1.0);
    let c = std::f64::consts::PI * 1.15;
    let s = (t * c).sin() * (1.0 - t).powf(2.4);
    (1.0 - (1.0 - t).powi(3) + s * 0.06).clamp(0.0, 1.0) as f32
}

/// Pinta el estado vacío completo: bolita, nombre y detalle.
///
/// `now` es el reloj del fotograma, que decide la pose del salto y el ángulo del giro.
pub fn title(k: &Kit, fx: &TitleFx, now: f64) -> El {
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

    let (lift, turn) = fx.pose(now);
    let ball = canvas(ball_shape(ink, k.c.bg_deep))
        .key("title-ball")
        .size(BALL, BALL)
        .rotate(turn)
        .offset(0.0, lift)
        .on_press(|s: &mut crate::state::AppState| {
            s.title_fx.poke(s.clock);
        })
        .role("button")
        .label(if fx.spinning() {
            "La bolita de Curlbrew, girando. Tócala para que dé un salto."
        } else {
            "La bolita de Curlbrew. Tócala y se pone a girar."
        });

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
/// sube y otro que baja, y cada mitad lleva su punto en el centro. La quiralidad no es libre: se
/// elige para que coincida con `Resources/AppIcon.png` — media luna oscura a la derecha, punto
/// claro arriba.
fn ball_shape(ink: rune::Color, paper: rune::Color) -> Shape {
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
    let down = -dot_d;

    // Disco completo con el papel, y encima la media luna de tinta. Con la media luna hacia la
    // derecha el borde se recorre en sentido antihorario (`sweep = 0`), el arco de la mitad
    // superior sube (`1`) y el de la inferior baja (`0`). Barrer en 1/1/0 da la imagen
    // especular, que no es la marca.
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
    let dot_path =
        |y: f32| format!("M{c},{y} a{dot},{dot} 0 0 1 0,{dot_d} a{dot},{dot} 0 0 1 0,{down} z");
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
    fn the_ball_starts_still_and_stops_asking_for_frames() {
        let mut fx = TitleFx::default();
        assert!(!fx.spinning(), "nace quieta");
        assert_eq!(fx.pose(0.0).1, 0.0, "y sin giro");
        // El primer fotograma arranca el reloj de la cascada.
        assert!(fx.step(0.0));
        // Con la entrada terminada y la bolita quieta no queda nada que animar.
        assert!(!fx.step(TitleFx::entrance_end() + 1.0));
        assert!(
            !fx.step(TitleFx::entrance_end() + 2.0),
            "y no vuelve a pedir"
        );
    }

    #[test]
    fn poking_her_starts_the_spin_and_asks_for_frames_forever() {
        let mut fx = TitleFx::default();
        fx.poke(0.0);
        assert!(fx.spinning());
        // Muy por delante de la entrada y del salto: el giro sigue pidiendo fotogramas.
        assert!(fx.step(10.0), "el giro mantiene la animación viva");
        assert!(fx.step(20.0), "y sigue");
        assert_ne!(fx.pose(10.0).1, 0.0, "el ángulo ya se movió");
    }

    #[test]
    fn the_angle_comes_from_the_clock_not_from_the_frame_count() {
        let mut a = TitleFx::default();
        let mut b = TitleFx::default();
        a.poke(0.0);
        b.poke(0.0);
        // Llegar al mismo instante con pasos distintos da el mismo ángulo, porque el ángulo se
        // deriva del reloj y no se acumula por fotograma.
        a.step(0.5);
        a.step(1.0);
        b.step(1.0);
        assert!((a.pose(1.0).1 - b.pose(1.0).1).abs() < 1e-6);
    }

    #[test]
    fn a_full_turn_returns_to_the_start_angle() {
        let mut fx = TitleFx::default();
        fx.poke(0.0);
        let start = fx.pose(0.0).1;
        let after = fx.pose(SPIN_PERIOD).1;
        assert!((start - after).abs() < 1e-4, "{start} vs {after}");
    }

    #[test]
    fn the_hop_lifts_her_and_lands_her_back() {
        let mut fx = TitleFx::default();
        fx.poke(0.0);
        assert!((fx.pose(0.0).0).abs() < 1e-4, "sale del suelo");
        let mid = fx.pose(HOP / 2.0).0;
        assert!(mid < -1.0, "sube: {mid}");
        assert!(fx.pose(HOP).0.abs() < 1e-4, "y vuelve al suelo");
        // El salto se suelta solo; el giro se queda.
        fx.step(HOP + 0.01);
        assert!((fx.pose(HOP + 0.01).0).abs() < 1e-4, "ya no salta");
        assert!(fx.spinning(), "pero sigue girando");
    }

    #[test]
    fn poking_again_mid_hop_restarts_the_hop() {
        let mut fx = TitleFx::default();
        fx.poke(0.0);
        fx.step(0.3);
        fx.poke(0.3);
        assert!(fx.pose(0.3).0.abs() < 1e-4, "empieza en el suelo");
        assert!(fx.pose(0.3 + HOP / 2.0).0 < -1.0, "y sube otra vez");
    }

    #[test]
    fn poking_before_any_frame_still_animates() {
        let mut fx = TitleFx::default();
        fx.poke(5.0);
        assert!(fx.step(5.1), "el salto corre sin haber entrado antes");
        assert!(fx.pose(5.0 + HOP / 2.0).0 < -1.0);
    }

    #[test]
    fn restarting_keeps_the_spin() {
        let mut fx = TitleFx::default();
        fx.poke(0.0);
        fx.restart();
        assert!(fx.spinning(), "la cascada no para el giro");
        assert!(
            fx.pieces.iter().all(|p| p.get() == 0.0),
            "pero rearma el nombre"
        );
    }

    #[test]
    fn the_entrance_hides_every_piece_then_puts_them() {
        let mut fx = TitleFx::default();
        assert!(
            fx.pieces.iter().all(|p| p.get() == 0.0),
            "empieza escondido"
        );
        assert!(fx.step(0.0), "pide el siguiente fotograma");
        // La cascada dura `entrance_end()`: con "Curlbrew" son 8 piezas, 0,676 s.
        assert!(
            TitleFx::entrance_end() > 0.5,
            "no ha terminado a media caída"
        );
        fx.step(TitleFx::entrance_end());
        assert!(fx.pieces.iter().all(|p| p.get() == 1.0), "termina puesto");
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
