//! Diálogos: confirmación de comandos, instalación, actualización de la app y errores.
//!
//! Todos son modales de Rune (`Dialog`), así que atrapan el foco y `Escape` los cierra; la capa
//! donde se montan la devuelve [`super::app`] para que se dibujen sobre el resto.

use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Dialog, Kit, Spinner, TextInput,
};

use super::{command_box, empty_state, icon_el, kind_badge};
use crate::state::AppState;
use crate::theme;

/// Monta los diálogos abiertos en `layer`.
pub fn dialogs(s: &AppState, k: &Kit, layer: &mut Vec<El>) {
    confirm(s, k, layer);
    install(s, k, layer);
    app_update(s, k, layer);
    error(s, k, layer);
}

fn confirm(s: &AppState, k: &Kit, layer: &mut Vec<El>) {
    let Some(pending) = &s.pending else { return };
    let script = pending.script();
    let batch = pending.is_batch();
    let mut body = col().w_full().items_start().gap(12.0).px(16.0).pb(16.0).child(
        text(if batch {
            format!("{} paquetes, cada uno con su comando", pending.commands.len())
        } else {
            pending
                .commands
                .first()
                .map(|c| c.summary.clone())
                .unwrap_or_default()
        })
        .font(k.ty.ui)
        .color(k.c.text_muted)
        .wrap(),
    );
    body = body.child(
        text(if batch {
            "Se ejecutarán estos comandos, uno por uno"
        } else {
            "Se ejecutará este comando"
        })
        .font(k.ty.caption())
        .color(k.c.text_faint),
    );
    let commands = command_box(k, &script).key("confirm-command");
    body = body.child(if batch {
        k.scroll_bar(
            col()
                .key("confirm-scroll")
                .w_full()
                .max_h(260.0)
                .scroll(ScrollSpec::default())
                .child(commands),
        )
    } else {
        commands
    });
    body = body.child(
        Button::new(if batch {
            "Copiar comandos"
        } else {
            "Copiar comando"
        })
        .icon(&theme::COPY)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Mini)
        .on_press_tx({
            let script = script.clone();
            move |s: &mut AppState, tx: &mut rune::Tx| {
                s.copy_text(tx, script.clone(), "Comando copiado");
            }
        })
        .build(k)
        .key("confirm-copy"),
    );
    if let Some(warning) = &pending.warning {
        body = body.child(
            row()
                .w_full()
                .gap(6.0)
                .items_start()
                .child(icon_el(&theme::WARNING, k.c.warning.fg, 13.0))
                .child(
                    text(warning.clone())
                        .font(k.ty.ui)
                        .color(k.c.warning.fg)
                        .wrap()
                        .grow(1.0),
                ),
        );
    }
    body = body.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .justify_end()
            .child(
                Button::new("Cancelar")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut AppState| s.cancel_pending())
                    .build(k)
                    .key("confirm-cancel"),
            )
            .child(
                Button::new("Ejecutar")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut AppState| s.start_execute())
                    .build(k)
                    .key("confirm-run"),
            ),
    );
    Dialog::new("confirm", pending.title.clone())
        .open(true)
        .fit()
        .width(560.0)
        .close_button(false)
        .child(body)
        .on_close(|s: &mut AppState| s.cancel_pending())
        .build(k, layer);
}

fn install(s: &AppState, k: &Kit, layer: &mut Vec<El>) {
    if !s.install_presented {
        return;
    }
    let Some(provider) = s.install_provider.clone() else {
        return;
    };
    let title = format!("Instalar en {}", s.display_name(&provider));
    let mut search_row = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(
                TextInput::new(&s.install_query)
                    .placeholder("Nombre del paquete")
                    .leading_icon(&theme::SEARCH)
                    .on_edit(|s: &mut AppState| &mut s.install_query)
                    .on_submit(|s: &mut AppState, _tx: &mut rune::Tx| s.search_install())
                    .build(k)
                    .key("install-query")
                    .grow(1.0),
            )
            .child(
                Button::new("Buscar")
                    .variant(ButtonVariant::Neutral)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut AppState| s.search_install())
                    .build(k)
                    .key("install-search"),
            );
    if s.install_busy {
        search_row = search_row.child(Spinner::new().size(14.0).build(k));
    }
    // El cuerpo del diálogo tiene alto fijo (368 pt), así que la lista de resultados puede
    // crecer hasta lo que quede y desplazarse.
    let mut body = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(10.0)
        .px(16.0)
        .pb(16.0)
        .child(search_row);
    if let Some(error) = &s.install_error {
        body = body.child(
            text(error.clone())
                .font(k.ty.ui)
                .color(k.c.danger.fg)
                .wrap(),
        );
    }
    let results = col()
        .key("install-results")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(6.0)
        .scroll(ScrollSpec::default());
    let results = if s.install_results.is_empty() {
        results.child(empty_state(
            k,
            "Sin resultados todavía",
            "Escribe un nombre y pulsa Buscar.",
        ))
    } else {
        let mut list = results;
        for package in &s.install_results {
            list = list.child(
                row()
                    .key(format!("install-result-{}", package.name))
                    .w_full()
                    .center_y()
                    .gap(10.0)
                    .padding(8.0)
                    .radius(k.radius.md)
                    .fill(k.c.layer_02)
                    .child(
                        col()
                            .gap(2.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .child(
                                row()
                                    .gap(6.0)
                                    .center_y()
                                    .child(
                                        text(package.name.clone())
                                            .font(k.ty.ui_medium)
                                            .color(k.c.text_base)
                                            .shrink(),
                                    )
                                    .child(kind_badge(k, package.kind))
                                    .child(
                                        text(package.version.clone())
                                            .font(k.ty.mono)
                                            .color(k.c.text_muted)
                                            .shrink(),
                                    ),
                            )
                            .child(
                                text(package.summary.clone())
                                    .font(k.ty.caption())
                                    .color(k.c.text_muted)
                                    .truncate(),
                            ),
                    )
                    .child(
                        Button::new("Instalar")
                            .variant(ButtonVariant::Outline)
                            .control_size(ControlSize::Mini)
                            .on_press({
                                let provider = provider.clone();
                                let reference = package.package_ref();
                                move |s: &mut AppState| {
                                    s.propose_install(&provider, &reference);
                                    s.close_install();
                                }
                            })
                            .build(k)
                            .key(format!("install-run-{}", package.name)),
                    ),
            );
        }
        list
    };
    body = body.child(k.scroll_bar(results).grow(1.0).min_h(0.0));
    body = body.child(
        row()
            .w_full()
            .justify_end()
            .child(
                Button::new("Cerrar")
                    .variant(ButtonVariant::Ghost)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut AppState| s.close_install())
                    .build(k)
                    .key("install-close"),
            ),
    );
    Dialog::new("install", title)
        .open(true)
        .width(560.0)
        .child(body)
        .on_close(|s: &mut AppState| s.close_install())
        .build(k, layer);
}

fn app_update(s: &AppState, k: &Kit, layer: &mut Vec<El>) {
    if !s.app_update_presented {
        return;
    }
    let Some(release) = &s.offered_update else {
        return;
    };
    let title = format!("Actualizar Curlbrew a {}", release.version);
    let body = col()
        .w_full()
        .gap(12.0)
        .px(16.0)
        .pb(16.0)
        .child(
            text("Se descarga el zip de la release, se comprueba que sea el bundle esperado y se reemplaza esta copia. Después se vuelve a abrir.")
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .wrap(),
        )
        .child(command_box(k, &release.download_url))
        .child(
            row()
                .w_full()
                .gap(8.0)
                .justify_end()
                .child(
                    Button::new("Cancelar")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut AppState| s.close_app_update())
                        .build(k)
                        .key("app-update-cancel"),
                )
                .child(
                    Button::new("Actualizar")
                        .icon(&theme::UPDATE)
                        .variant(ButtonVariant::Submit)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut AppState| s.install_offered_update())
                        .build(k)
                        .key("app-update-run"),
                ),
        );
    Dialog::new("app-update", title)
        .open(true)
        .fit()
        .width(560.0)
        .close_button(false)
        .child(body)
        .on_close(|s: &mut AppState| s.close_app_update())
        .build(k, layer);
}

fn error(s: &AppState, k: &Kit, layer: &mut Vec<El>) {
    let Some(message) = &s.error_message else { return };
    let body = col()
        .w_full()
        .gap(12.0)
        .px(16.0)
        .pb(16.0)
        .child(
            row()
                .w_full()
                .gap(8.0)
                .items_start()
                .child(icon_el(&theme::ERROR, k.c.danger.fg, 16.0))
                .child(
                    text(message.clone())
                        .font(k.ty.ui)
                        .color(k.c.text_base)
                        .wrap()
                        .grow(1.0),
                ),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .child(
                    Button::new("Entendido")
                        .variant(ButtonVariant::Neutral)
                        .control_size(ControlSize::Small)
                        .on_press(|s: &mut AppState| s.dismiss_error())
                        .build(k)
                        .key("error-ok"),
                ),
        );
    Dialog::new("error", "No se pudo completar")
        .open(true)
        .fit()
        .width(480.0)
        .close_button(false)
        .child(body)
        .on_close(|s: &mut AppState| s.dismiss_error())
        .build(k, layer);
}
