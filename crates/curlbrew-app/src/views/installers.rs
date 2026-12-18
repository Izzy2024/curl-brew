//! Instaladores oficiales por `curl`, con su estado y su comando a la vista.

use curlbrew_providers::{CurlInstallerStatus, CurlPresence};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, TextInput};

use super::{DETAIL_WIDTH, card, command_box, empty_state, field_row, icon_el, section_label};
use crate::state::{AppState, InstallerFilter};
use crate::theme;

/// La sección de instaladores.
pub fn installers(s: &AppState, k: &Kit) -> El {
    col()
        .key("installers")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(
            row()
                .w_full()
                .center_y()
                .px(16.0)
                .py(10.0)
                .child(section_label(
                    k,
                    "Solo el instalador oficial de cada herramienta",
                )),
        )
        .child(filter_bar(s, k))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .child(list(s, k))
                .child(detail(s, k)),
        )
}

fn filter_bar(s: &AppState, k: &Kit) -> El {
    let search = TextInput::new(&s.installer_query)
        .placeholder("Filtrar instaladores")
        .leading_icon(&theme::SEARCH)
        .on_edit(|s: &mut AppState| &mut s.installer_query)
        .build(k)
        .key("installer-query")
        .grow(1.0)
        .min_w(160.0);
    let mut filters = row().key("installer-filter").gap(6.0).center_y();
    for (label, filter, key) in [
        ("Todos", InstallerFilter::All, "installer-filter-all"),
        (
            "Instalados",
            InstallerFilter::Installed,
            "installer-filter-installed",
        ),
        (
            "Disponibles",
            InstallerFilter::Missing,
            "installer-filter-missing",
        ),
    ] {
        filters = filters.child(
            Button::new(label)
                .variant(if s.installer_filter == filter {
                    ButtonVariant::Contrast
                } else {
                    ButtonVariant::GhostMuted
                })
                .control_size(ControlSize::Mini)
                .on_press(move |s: &mut AppState| s.installer_filter = filter)
                .build(k)
                .key(key),
        );
    }
    row()
        .key("installer-filters")
        .w_full()
        .center_y()
        .gap(10.0)
        .px(16.0)
        .pb(10.0)
        .child(search)
        .child(filters)
}

fn list(s: &AppState, k: &Kit) -> El {
    let rows = s.filtered_installers();
    if rows.is_empty() {
        let (title, detail) = if s.installers.is_empty() {
            (
                "Sin instaladores",
                "El catálogo de instaladores está vacío en esta compilación.",
            )
        } else {
            (
                "Ningún instalador coincide",
                "Prueba con otro texto o cambia el filtro.",
            )
        };
        return col()
            .key("installer-list")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(empty_state(k, title, detail));
    }
    let mut body = col().w_full().gap(4.0).padding(12.0);
    for status in rows {
        body = body.child(installer_row(s, k, status));
    }
    k.scroll_bar(
        col()
            .key("installer-list")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body),
    )
    .grow(1.0)
    .min_h(0.0)
    .min_w(0.0)
}

fn installer_row(s: &AppState, k: &Kit, status: &CurlInstallerStatus) -> El {
    let selected = s.installer_selection.as_deref() == Some(status.id());
    let installed = matches!(status.presence, CurlPresence::Installed { .. });
    let (ink, icon) = if installed {
        (k.c.success.fg, &theme::CHECK)
    } else {
        (k.c.text_faint, &theme::INSTALLERS)
    };
    let id = status.id().to_owned();
    row()
        .key(format!("installer-{id}"))
        .w_full()
        .center_y()
        .gap(8.0)
        .padding(8.0)
        .radius(k.radius.md)
        .role("button")
        .label(format!(
            "{} {}",
            status.installer.name,
            presence_title(&status.presence)
        ))
        .fill(if selected { k.c.layer_02 } else { k.c.layer_01 })
        .border(
            1.0,
            if selected {
                k.c.border_active
            } else {
                k.c.border_weak
            },
        )
        .on_press(move |s: &mut AppState| s.select_installer(id.clone()))
        .child(
            k.interactive(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.0)
                    .child(icon_el(icon, ink, 14.0))
                    .child(
                        col()
                            .gap(1.0)
                            .grow(1.0)
                            .min_w(0.0)
                            .child(
                                text(status.installer.name.clone())
                                    .font(k.ty.ui_medium)
                                    .color(k.c.text_base)
                                    .truncate(),
                            )
                            .child(
                                text(presence_title(&status.presence))
                                    .font(k.ty.caption())
                                    .color(k.c.text_muted)
                                    .truncate(),
                            ),
                    ),
            ),
        )
}

fn detail(s: &AppState, k: &Kit) -> El {
    let panel = col()
        .key("installer-detail")
        .w(DETAIL_WIDTH)
        .h_full()
        .min_h(0.0)
        .padding(16.0)
        .gap(12.0)
        .border(1.0, k.c.border_weak)
        .fill(k.c.layer_01);
    let Some(status) = s.selected_installer() else {
        return panel.child(empty_state(
            k,
            "Elige un instalador",
            "Verás el comando oficial antes de ejecutarlo.",
        ));
    };
    let installer = &status.installer;
    let installed = matches!(status.presence, CurlPresence::Installed { .. });
    let mut body = card(k, s.show_background)
        .key("installer-card")
        .items_start()
        .child(
            text(installer.name.clone())
                .font(k.ty.body_medium)
                .color(k.c.text_base),
        )
        .child(
            text(installer.summary.clone())
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .wrap(),
        )
        .child(field_row(k, "Estado", &presence_title(&status.presence)));
    if let CurlPresence::Installed { path, .. } = &status.presence {
        body = body.child(field_row(k, "Ruta", path));
    }
    body = body
        .child(
            text("Comando oficial")
                .font(k.ty.caption())
                .color(k.c.text_faint),
        )
        .child(command_box(k, &installer.command))
        .child(
            Button::new("Copiar comando")
                .icon(&theme::COPY)
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Mini)
                .on_press_tx({
                    let command = status.installer.command.clone();
                    move |s: &mut AppState, tx: &mut rune::Tx| {
                        s.copy_text(tx, command.clone(), "Comando copiado");
                    }
                })
                .build(k)
                .key("installer-copy"),
        )
        .child(
            text(installer.docs_url.clone())
                .font(k.ty.mono)
                .color(k.c.text_accent)
                .selectable(true)
                .truncate(),
        );
    let docs_url = installer.docs_url.trim();
    let installed_path = match &status.presence {
        CurlPresence::Installed { path, .. } if !path.is_empty() => Some(path.as_str()),
        _ => None,
    };
    if crate::state::valid_web_url(docs_url) || installed_path.is_some() {
        let mut quick_actions = row()
            .key("installer-quick-actions")
            .w_full()
            .gap(8.0)
            .center_y()
            .wrap();
        if crate::state::valid_web_url(docs_url) {
            let url = docs_url.to_owned();
            quick_actions = quick_actions.child(
                Button::new("Abrir web")
                    .icon(&theme::EXTERNAL)
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Mini)
                    .on_press(move |s: &mut AppState| s.open_web(&url))
                    .build(k)
                    .key("installer-open-web"),
            );
        }
        if let Some(path) = installed_path {
            let path = path.to_owned();
            quick_actions = quick_actions.child(
                Button::new("Mostrar en Finder")
                    .icon(&theme::FOLDER)
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Mini)
                    .on_press(move |s: &mut AppState| s.reveal_in_finder(&path))
                    .build(k)
                    .key("installer-reveal-finder"),
            );
        }
        body = body.child(quick_actions);
    }
    let mut actions = row().key("installer-actions").w_full().gap(8.0).center_y();
    actions = actions.child(
        Button::new(if installed { "Reinstalar" } else { "Instalar" })
            .icon(&theme::INSTALL)
            .variant(if installed {
                ButtonVariant::Outline
            } else {
                ButtonVariant::Submit
            })
            .control_size(ControlSize::Small)
            .on_press({
                let installer = installer.clone();
                move |s: &mut AppState| s.propose_script(&installer)
            })
            .build(k)
            .key("installer-install"),
    );
    if installed && installer.uninstall_command.is_some() {
        actions = actions.child(
            Button::new("Quitar")
                .icon(&theme::UNINSTALL)
                .variant(ButtonVariant::Danger)
                .control_size(ControlSize::Small)
                .on_press({
                    let installer = installer.clone();
                    move |s: &mut AppState| s.propose_remove_script(&installer)
                })
                .build(k)
                .key("installer-remove"),
        );
    }
    panel.child(body).child(actions)
}

/// Texto del estado de un instalador.
pub fn presence_title(presence: &CurlPresence) -> String {
    match presence {
        CurlPresence::Missing => "No instalado".to_owned(),
        CurlPresence::Installed {
            version: Some(version),
            ..
        } => format!("Instalado · {version}"),
        CurlPresence::Installed { version: None, .. } => "Instalado".to_owned(),
    }
}
