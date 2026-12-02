//! Phase 0 Rune smoke shell for Curlbrew; full UI is owned by Lane 3 (`lane-ui`).

#![forbid(unsafe_code)]

use rune::{AppSpec, Cx, El, col, text};
use rune_kit::Kit;

#[derive(Default)]
struct State {
    framed: bool,
}

fn view(_s: &State, cx: &mut Cx<State>) -> El {
    let k = Kit::neutral(cx.system_dark());
    col()
        .w_full()
        .h_full()
        .center()
        .gap(12.0)
        .fill(k.c.bg_base)
        .child(
            text("Curlbrew · Rune")
                .font(k.ty.body_medium)
                .color(k.c.text_base),
        )
        .child(
            text("Fase 0 verificada: workspace Rust + Rune compilando en macOS arm64")
                .font(k.ty.ui)
                .color(k.c.text_muted),
        )
}

fn main() {
    rune::prewarm_gpu();
    rune_mac::launch();
    let size = rune_mac::saved_size("Curlbrew").unwrap_or((1040.0, 680.0));
    rune::run(AppSpec::<State> {
        poll: Some(|s, _, _| {
            if !s.framed {
                s.framed = rune_mac::remember_frame("Curlbrew");
            }
            false
        }),
        ..AppSpec::new("Curlbrew", size, State::default, view)
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};

    #[test]
    fn phase0_smoke_renders_without_window() {
        let env = Env {
            system_dark: true,
            scale: 2.0,
        };
        let mut rt = Runtime::new(State::default(), view, (960.0, 640.0), env);
        rt.frame(0.0);
        let json = rt.accessibility_json();
        assert!(json.to_string().contains("Curlbrew"));
    }
}
