//! Resumen: estado de cada gestor y actualizaciones pendientes de todos a la vez.

use curlbrew_core::{PackageUpgrade, ProviderId};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Spinner};

use super::{card, icon_el, kind_badge, section_label, title_fx};
use crate::state::{AppState, ProviderSnapshot};
use crate::theme;

/// El resumen completo, en una columna desplazable.
pub fn overview(s: &AppState, k: &Kit) -> El {
    let mut body = col().w_full().gap(16.0).padding(20.0).child(pending(s, k));
    body = body
        .child(section_label(k, "Gestores en este Mac"))
        .children(
            s.snapshots
                .iter()
                .map(|snapshot| manager_card(s, k, snapshot)),
        );
    k.scroll_bar(
        col()
            .key("overview")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body),
    )
}

fn pending(s: &AppState, k: &Kit) -> El {
    let groups = s.pending_upgrades();
    let total = s.total_upgrade_count();
    let pending = !groups.is_empty();
    let mut block = col().w_full().gap(10.0);
    let mut header = row().w_full().center_y().gap(8.0).child(
        text(format!("ACTUALIZACIONES PENDIENTES · {total}"))
            .font(k.ty.small_medium)
            .color(k.c.text_faint),
    );
    if s.is_checking_upgrades {
        header = header.child(Spinner::new().size(12.0).build(k));
    }
    header = header.child(rune::el().grow(1.0));
    if !groups.is_empty() {
        header = header.child(
            Button::new(format!("Actualizar todo ({total})"))
                .icon(&theme::UPDATE)
                .variant(ButtonVariant::Submit)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut AppState| s.propose_upgrade_all_managers())
                .build(k)
                .key("upgrade-all-global"),
        );
    }
    block = block.child(header);
    if !pending {
        // Con todo al día el hueco lo llena el nombre de la app con su animación, no un rótulo.
        return block.child(title_fx::title(k, &s.title_fx, s.clock));
    }
    for (id, upgrades) in groups {
        block = block.child(upgrade_group(s, k, &id, &upgrades));
    }
    block.child(
        text("Revisa el comando antes de ejecutarlo: cada botón abre la confirmación.")
            .font(k.ty.caption())
            .color(k.c.text_faint)
            .wrap(),
    )
}

fn upgrade_group(s: &AppState, k: &Kit, id: &ProviderId, upgrades: &[PackageUpgrade]) -> El {
    let name = s.display_name(id).to_owned();
    let head = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(icon_el(
            theme::provider_icon(id.as_str()),
            k.c.text_muted,
            14.0,
        ))
        .child(text(name).font(k.ty.body_medium).color(k.c.text_base))
        .child(rune::el().grow(1.0))
        .child(
            Button::new("Actualizar todo")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Mini)
                .on_press({
                    let id = id.clone();
                    move |s: &mut AppState| s.propose_upgrade_all(&id)
                })
                .build(k)
                .key(format!("upgrade-all-{}", id.as_str())),
        );
    let mut list = col().w_full().gap(6.0);
    for upgrade in upgrades {
        list = list.child(upgrade_row(s, k, upgrade));
    }
    card(k, s.show_background)
        .key(format!("upgrade-group-{}", id.as_str()))
        .child(head)
        .child(list)
}

fn upgrade_row(s: &AppState, k: &Kit, upgrade: &PackageUpgrade) -> El {
    let installed = s
        .packages
        .iter()
        .find(|p| p.id == upgrade.id)
        .map(|p| p.version.clone())
        .unwrap_or_else(|| upgrade.installed_version.clone());
    row()
        .key(format!(
            "upgrade-{}-{}",
            upgrade.kind.as_str(),
            upgrade.name
        ))
        .w_full()
        .center_y()
        .gap(8.0)
        .child(icon_el(&theme::UPDATE, k.c.warning.fg, 13.0))
        .child(
            text(upgrade.name.clone())
                .font(k.ty.ui_medium)
                .color(k.c.text_base)
                .shrink(),
        )
        .child(kind_badge(k, upgrade.kind))
        .child(
            text(format!("{installed} → {}", upgrade.available_version))
                .font(k.ty.mono)
                .color(k.c.text_muted)
                .shrink(),
        )
        .child(rune::el().grow(1.0))
        .child(
            Button::new("Actualizar")
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Mini)
                .on_press({
                    let upgrade = upgrade.clone();
                    move |s: &mut AppState| s.propose_upgrade_entry(&upgrade)
                })
                .build(k)
                .key(format!("upgrade-run-{}", upgrade.name)),
        )
}

fn manager_card(s: &AppState, k: &Kit, snapshot: &ProviderSnapshot) -> El {
    let id = snapshot.id.clone();
    let upgrades = s.upgrade_count(&id);
    let clickable = col()
        .w_full()
        .gap(4.0)
        .role("button")
        .label(format!("Abrir {}", snapshot.name))
        .on_press({
            let id = id.clone();
            move |s: &mut AppState| s.open_provider(id.clone())
        })
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(icon_el(
                    theme::provider_icon(id.as_str()),
                    k.c.text_base,
                    16.0,
                ))
                .child(
                    text(snapshot.name.clone())
                        .font(k.ty.body_medium)
                        .color(k.c.text_base),
                )
                .child(rune::el().grow(1.0))
                .child(
                    text(format!("{} paquetes", snapshot.package_count))
                        .font(k.ty.ui)
                        .color(k.c.text_muted),
                ),
        )
        .child(
            text(snapshot.status_line(upgrades))
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .wrap(),
        );
    let mut box_el = card(k, s.show_background)
        .key(format!("manager-{}", id.as_str()))
        .child(k.interactive(clickable));
    if let Some(error) = &snapshot.load_error {
        box_el = box_el.child(manager_error_box(k, &id, error));
    }
    box_el
}

/// Caja de error seleccionable y copiable fuera del área clicable de la tarjeta del gestor,
/// con botón directo para copiar el error completo o los comandos sugeridos (p. ej. `brew trust`).
fn manager_error_box(k: &Kit, id: &ProviderId, error: &str) -> El {
    let full_error = error.to_owned();
    let suggested = extract_suggested_commands(error);
    let mut actions = col().w_full().items_start().gap(6.0).child(
        Button::new("Copiar error")
            .icon(&theme::COPY)
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Mini)
            .on_press_tx(move |s: &mut AppState, tx: &mut rune::Tx| {
                s.copy_text(tx, full_error.clone(), "Error copiado al portapapeles");
            })
            .build(k)
            .key(format!("manager-error-copy-{}", id.as_str())),
    );
    for (idx, cmd) in suggested.into_iter().take(2).enumerate() {
        let label = format!("Copiar `{cmd}`");
        actions = actions.child(
            Button::new(label)
                .icon(&theme::COPY)
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Mini)
                .on_press_tx(move |s: &mut AppState, tx: &mut rune::Tx| {
                    s.copy_text(tx, cmd.clone(), "Comando copiado al portapapeles");
                })
                .build(k)
                .key(format!("manager-error-cmd-{}-{idx}", id.as_str())),
        );
    }
    col()
        .key(format!("manager-error-{}", id.as_str()))
        .w_full()
        .gap(8.0)
        .padding(10.0)
        .radius(k.radius.md)
        .fill(k.c.danger.bg)
        .border(1.0, k.c.danger.fg.alpha(0.28))
        .child(
            row()
                .w_full()
                .gap(6.0)
                .items_start()
                .child(icon_el(&theme::WARNING, k.c.danger.fg, 13.0))
                .child(
                    text(error.to_owned())
                        .font(k.ty.mono)
                        .color(k.c.danger.fg)
                        .selectable(true)
                        .wrap()
                        .grow(1.0)
                        .shrink(),
                ),
        )
        .child(actions)
}

/// Extrae comandos entre acentos graves (como `` `brew trust --cask ...` ``) de un mensaje de error.
fn extract_suggested_commands(error: &str) -> Vec<String> {
    let mut commands = Vec::new();
    let mut rest = error;
    while let Some(start) = rest.find('`') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('`') else {
            break;
        };
        let candidate = after[..end].trim();
        if (candidate.starts_with("brew ")
            || candidate.starts_with("npm ")
            || candidate.starts_with("pnpm ")
            || candidate.starts_with("bun ")
            || candidate.starts_with("sudo "))
            && !candidate.contains('\n')
            && !candidate.contains('\r')
            && !commands.iter().any(|seen| seen == candidate)
        {
            commands.push(candidate.to_owned());
        }
        rest = &after[end + 1..];
    }
    commands
}
