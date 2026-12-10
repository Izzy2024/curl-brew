//! Registro en vivo de comandos y descargas.

use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Progress, Spinner};

use super::icon_el;
use crate::state::AppState;
use crate::theme;

/// Alto del panel según haya una descarga en curso.
const HEIGHT_IDLE: f32 = 142.0;
const HEIGHT_ACTIVE: f32 = 172.0;

/// El panel inferior: cabecera con acciones, barra de progreso y líneas monoespaciadas.
pub fn log_panel(s: &AppState, k: &Kit) -> El {
    let height = if s.active_progress.is_some() {
        HEIGHT_ACTIVE
    } else {
        HEIGHT_IDLE
    };
    let has_lines = !s.log_lines.is_empty();
    let mut header = row()
        .key("log-header")
        .w_full()
        .center_y()
        .gap(8.0)
        .child(icon_el(&theme::APP, k.c.text_muted, 13.0))
        .child(
            text("Registro")
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        );
    if s.is_busy || s.is_checking_upgrades || s.is_updating_app {
        header = header.child(Spinner::new().size(12.0).build(k));
    }
    if let Some(step) = &s.active_step_text {
        header = header.child(
            text(step.clone())
                .font(k.ty.mono)
                .color(k.c.text_muted),
        );
    }
    header = header
        .child(rune::el().grow(1.0))
        .child(
            Button::new("Copiar")
                .icon(&theme::COPY)
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Mini)
                .on_press_tx(|s: &mut AppState, tx: &mut rune::Tx| s.copy_log(tx))
                .build(k)
                .key("log-copy"),
        )
        .child(
            Button::new("Limpiar")
                .icon(&theme::CLEAR)
                .variant(ButtonVariant::GhostMuted)
                .control_size(ControlSize::Mini)
                .on_press(|s: &mut AppState| s.clear_log())
                .build(k)
                .key("log-clear"),
        );
    // Los botones solo tienen sentido con algo en el registro.
    let header = if has_lines {
        header
    } else {
        header.layer_opacity(0.55)
    };

    let mut panel = col()
        .key("log")
        .w_full()
        .h(height)
        .min_h(0.0)
        .gap(6.0)
        .px(14.0)
        .py(8.0)
        .fill(if s.show_background {
            k.c.layer_01.alpha(0.88)
        } else {
            k.c.layer_01
        })
        .border(1.0, k.c.border_weak)
        .child(header);
    if let Some(progress) = &s.active_progress {
        panel = panel.child(progress_block(k, progress));
    }
    panel.child(lines(s, k))
}

fn progress_block(k: &Kit, progress: &curlbrew_core::DownloadProgress) -> El {
    let mut facts = row().key("log-progress").w_full().center_y().gap(8.0).child(
        text(progress.label.clone())
            .font(k.ty.ui_medium)
            .color(k.c.text_base)
            .truncate()
            .grow(1.0),
    );
    for fact in [
        progress.transferred_text.as_ref(),
        progress.remaining_text.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        facts = facts.child(
            text(fact.clone())
                .font(k.ty.mono)
                .color(k.c.text_muted),
        );
    }
    if let Some(percent) = &progress.percent_text {
        facts = facts.child(
            text(percent.clone())
                .font(k.ty.ui_medium)
                .color(k.c.text_base),
        );
    }
    col()
        .w_full()
        .gap(4.0)
        .child(facts)
        .child(Progress::new(progress.fraction.map(|value| value as f32)).build(k))
}

fn lines(s: &AppState, k: &Kit) -> El {
    let viewport = col()
        .key("log-lines")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(2.0)
        .scroll(ScrollSpec::stick_bottom())
        .selectable(true);
    if s.log_lines.is_empty() {
        return k.scroll_bar(viewport.child(
            text("Los comandos aparecen aquí antes y durante la ejecución.")
                .font(k.ty.mono)
                .color(k.c.text_faint)
                .selectable(true),
        ));
    }
    let mut list = viewport;
    for (index, line) in s.log_lines.iter().enumerate() {
        list = list.child(
            text(line.text.clone())
                .key(format!("log-line-{index}"))
                .font(k.ty.mono)
                .color(if line.is_error {
                    k.c.danger.fg
                } else {
                    k.c.text_base
                })
                .selectable(true)
                .wrap()
                .w_full(),
        );
    }
    k.scroll_bar(list)
}
