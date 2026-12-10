//! Curlbrew: la interfaz gráfica de los gestores de paquetes de este Mac.
//!
//! `main` prepara la GPU, deja que `rune-mac` recuerde el marco de la ventana y arranca la app
//! con [`AppState`] real ([`AppState::production`]). Las escenas `--scene` usan los datos de
//! demostración de [`demo`] para que las capturas y las pruebas no dependan de qué tenga
//! instalado la máquina.

#![forbid(unsafe_code)]

mod assets;
mod demo;
mod state;
mod theme;
mod updater;
mod views;

use rune::{App, AppSpec, Chrome, KeyEvent, Tx};
use rune_mac::launch;
use state::AppState;

/// Tamaño de la ventana cuando no hay ninguno guardado.
const WINDOW_SIZE: (f32, f32) = (1120.0, 760.0);

fn main() {
    rune::prewarm_gpu();
    launch();
    let size = rune_mac::saved_size(state::FRAME_KEY).unwrap_or(WINDOW_SIZE);
    let spec = AppSpec::<AppState> {
        min_size: Some((880.0, 560.0)),
        scenes: &[
            ("overview", |s| *s = demo::scene("overview").state),
            ("dark-overview", |s| *s = demo::scene("dark-overview").state),
            ("provider", |s| *s = demo::scene("provider").state),
            ("confirm", |s| *s = demo::scene("confirm").state),
            ("installers", |s| *s = demo::scene("installers").state),
        ],
        setup: Some(AppState::setup),
        poll: Some(AppState::tick),
        on_key: Some(on_key),
        ..AppSpec::new("Curlbrew", size, AppState::production, views::app)
    };
    // Los semáforos, centrados en la banda de la barra de herramientas.
    let chrome = Chrome {
        full_size_content: true,
        traffic_lights: Some((16.0, 25.0)),
        drag_regions: true,
    };
    App::new(spec)
        .chrome(chrome)
        .on_reopen(|s: &mut AppState, has_visible: bool, _tx: &mut Tx| {
            // Cerrar la última ventana deja la app viva: el clic en el Dock la repone sin
            // duplicarla. Con una ventana ya visible, el evento solo la trae al frente.
            s.dismiss_notice();
            has_visible
        })
        .run();
}

/// Atajos de la ventana: ⌘R recarga y ⌘. detiene la operación en curso.
fn on_key(s: &mut AppState, event: &KeyEvent, _tx: &mut Tx) -> bool {
    if event.is_command('r') {
        s.start_reload();
        return true;
    }
    if event.is_command('.') {
        if s.is_busy {
            s.cancel();
        }
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn every_scene_renders_without_a_window() {
        for name in ["overview", "dark-overview", "provider", "confirm", "installers"] {
            let state = demo::scene(name).state;
            let dark = state.is_dark(true);
            let mut rt = Runtime::new(state, views::app, WINDOW_SIZE, Env::new(dark, 2.0));
            rt.poll = Some(AppState::tick);
            rt.frame(0.0);
            let json = rt.accessibility_json().to_string();
            // Con un modal abierto Rune poda el fondo del árbol de accesibilidad, así que la
            // escena de confirmación se comprueba por su propio diálogo.
            let needle = if name == "confirm" {
                "confirm-dialog"
            } else {
                "Curlbrew"
            };
            assert!(json.contains(needle), "escena {name}");
        }
    }
}
