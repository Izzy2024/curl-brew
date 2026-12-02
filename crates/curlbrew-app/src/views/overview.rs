//! Resumen: estado de cada gestor y actualizaciones pendientes de todos a la vez.

use curlbrew_core::{PackageUpgrade, ProviderId};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{Button, ButtonVariant, ControlSize, Kit, Spinner};

use super::{card, empty_state, icon_el, kind_badge, section_label};
use crate::state::{AppState, ProviderSnapshot};
use crate::theme;

/// El resumen completo, en una columna desplazable.
pub fn overview(s: &AppState, k: &Kit) -> El {
    let mut body = col().w_full().gap(16.0).padding(20.0).child(pending(s, k));
    body = body
        .child(section_label(k, "Gestores en este Mac"))
        .children(s.snapshots.iter().map(|snapshot| manager_card(s, k, snapshot)))
        .child(section_label(k, "Curlbrew"))
        .child(self_update_card(s, k));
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
    let mut block = col().w_full().gap(10.0);
    let mut header = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(section_label(
            k,
            format!(
                "Actualizaciones pendientes · {}",
                s.total_upgrade_count()
            ),
        ));
    if s.is_checking_upgrades {
        header = header.child(Spinner::new().size(12.0).build(k));
    }
    block = block.child(header);
    if groups.is_empty() {
        return block.child(empty_state(
            k,
            "Todo al día",
            "Ningún gestor tiene una versión nueva publicada.",
        ));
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

fn upgrade_group(
    s: &AppState,
    k: &Kit,
    id: &ProviderId,
    upgrades: &[PackageUpgrade],
) -> El {
    let name = s.display_name(id).to_owned();
    let head = row()
        .w_full()
        .center_y()
        .gap(8.0)
        .child(icon_el(theme::provider_icon(id.as_str()), k.c.text_muted, 14.0))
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
    card(k)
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
        .key(format!("upgrade-{}-{}", upgrade.kind.as_str(), upgrade.name))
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
    let mut inner = col().w_full().gap(4.0);
    inner = inner
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(icon_el(theme::provider_icon(id.as_str()), k.c.text_base, 16.0))
                .child(text(snapshot.name.clone()).font(k.ty.body_medium).color(k.c.text_base))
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
    if let Some(error) = &snapshot.load_error {
        inner = inner.child(
            row()
                .gap(6.0)
                .items_start()
                .child(icon_el(&theme::WARNING, k.c.danger.fg, 12.0))
                .child(
                    text(error.clone())
                        .font(k.ty.ui)
                        .color(k.c.danger.fg)
                        .wrap()
                        .grow(1.0),
                ),
        );
    }
    card(k)
        .key(format!("manager-{}", id.as_str()))
        .role("button")
        .label(format!("Abrir {}", snapshot.name))
        .on_press({
            let id = id.clone();
            move |s: &mut AppState| s.open_provider(id.clone())
        })
        .child(k.interactive(inner))
}

fn self_update_card(s: &AppState, k: &Kit) -> El {
    let version = s.app_version().to_owned();
    let mut body = col()
        .w_full()
        .gap(6.0)
        .child(
            row()
                .w_full()
                .center_y()
                .gap(8.0)
                .child(icon_el(&theme::APP, k.c.text_base, 16.0))
                .child(
                    text(format!("Curlbrew {version}"))
                        .font(k.ty.body_medium)
                        .color(k.c.text_base),
                )
                .child(rune::el().grow(1.0)),
        )
        .child(
            text("Una release de GitHub reemplaza esta copia; un push a main no llega solo.")
                .font(k.ty.caption())
                .color(k.c.text_faint)
                .wrap(),
        );
    body = match &s.offered_update {
        Some(release) => body
            .child(
                text(format!("Disponible {}", release.version))
                    .font(k.ty.ui)
                    .color(k.c.text_accent),
            )
            .child(
                Button::new(format!("Actualizar a {}", release.version))
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Small)
                    .on_press(|s: &mut AppState| s.present_app_update())
                    .build(k)
                    .key("overview-app-update"),
            ),
        None => body.child(
            Button::new(if s.is_checking_app_update {
                "Buscando…"
            } else {
                "Buscar actualización"
            })
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut AppState| s.check_for_app_update(true))
            .build(k)
            .key("overview-app-update"),
        ),
    };
    card(k).key("overview-self-update").child(body)
}
