//! Un gestor concreto: filtros, lista de paquetes y panel de detalle.

use curlbrew_core::{InstalledPackage, PackageKindFilter, PackageSort, ProviderId};
use rune::{El, ScrollSpec, col, row, text};
use rune_kit::{
    Button, ButtonVariant, ControlSize, Kit, SegmentedControl, Spinner, Switch, TextInput,
};

use super::{
    DETAIL_WIDTH, command_card, empty_state, field_row, icon_el, kind_badge, kind_title,
    section_label, upgrade_badge,
};
use crate::state::AppState;
use crate::theme;

/// Rótulos cortos del selector de orden: el título completo del core no cabe en un segmento.
const SORT_LABELS: [&str; 3] = ["Actualizaciones", "Nombre", "Versión"];

/// La sección de un gestor.
pub fn provider(s: &AppState, k: &Kit, id: &ProviderId) -> El {
    col()
        .key("provider")
        .w_full()
        .h_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(filter_bar(s, k, id))
        .child(
            row()
                .w_full()
                .grow(1.0)
                .min_w(0.0)
                .min_h(0.0)
                .child(package_list(s, k, id))
                .child(detail_panel(s, k, id)),
        )
}

fn filter_bar(s: &AppState, k: &Kit, id: &ProviderId) -> El {
    let available = s.is_available(id);
    let search = TextInput::new(&s.query)
        .placeholder("Filtrar instalados")
        .leading_icon(&theme::SEARCH)
        .on_edit(|s: &mut AppState| &mut s.query)
        .build(k)
        .key("filter-query")
        .grow(1.0)
        .min_w(120.0);
    let upper = row()
        .key("filter-search")
        .w_full()
        .min_w(0.0)
        .center_y()
        .gap(10.0)
        .child(search)
        .child(
            Switch::new(s.upgrades_only)
                .label("Solo actualizaciones")
                .control_size(ControlSize::Small)
                .on_toggle(|s: &mut AppState| s.upgrades_only = !s.upgrades_only)
                .build(k)
                .key("filter-upgrades"),
        )
        .child(
            Button::new("Instalar…")
                .icon(&theme::INSTALL)
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Small)
                .on_press({
                    let id = id.clone();
                    move |s: &mut AppState| s.begin_install(&id)
                })
                .build(k)
                .key("provider-install"),
        );
    // El orden y los tipos van en su propia línea: con el buscador y el interruptor no caben.
    let selected = PackageSort::ALL.iter().position(|sort| *sort == s.sort);
    let mut lower = row()
        .key("filter-order")
        .w_full()
        .min_w(0.0)
        .center_y()
        .gap(10.0)
        .child(
            SegmentedControl::new(&SORT_LABELS, selected)
                .label("Orden")
                .width(Some(384.0))
                .on_pick(|s: &mut AppState, index: usize, _tx: &mut rune::Tx| {
                    if let Some(sort) = PackageSort::ALL.get(index) {
                        s.sort = *sort;
                    }
                })
                .build(k)
                .key("filter-sort"),
        );
    let kinds = s.kinds_for(id);
    if kinds.len() > 1 {
        let mut chips = row().key("filter-kinds").gap(6.0).center_y().wrap();
        for (label, filter) in std::iter::once(("Todos".to_owned(), PackageKindFilter::All)).chain(
            kinds
                .into_iter()
                .map(|kind| (kind_title(kind).to_owned(), PackageKindFilter::Only(kind))),
        ) {
            let active = s.kind_filter == filter;
            chips = chips.child(
                Button::new(label.clone())
                    .variant(if active {
                        ButtonVariant::Contrast
                    } else {
                        ButtonVariant::GhostMuted
                    })
                    .control_size(ControlSize::Mini)
                    .on_press(move |s: &mut AppState| s.kind_filter = filter)
                    .build(k)
                    .key(format!("filter-kind-{label}")),
            );
        }
        lower = lower.child(chips);
    }
    col()
        .key("filters")
        .w_full()
        .min_w(0.0)
        .gap(8.0)
        .px(16.0)
        .py(10.0)
        .child(upper)
        .child(lower)
        .layer_opacity(if available { 1.0 } else { 0.7 })
}

fn package_list(s: &AppState, k: &Kit, id: &ProviderId) -> El {
    let rows = s.packages_for(id);
    let mut body = col().w_full().min_w(0.0).gap(4.0).padding(12.0);
    if rows.is_empty() {
        let (title, detail) = if !s.is_available(id) {
            (
                "Este gestor no está instalado",
                "Puedes instalarlo desde Instaladores.",
            )
        } else if s.upgrades_only {
            ("No hay actualizaciones", "Todos los paquetes están al día.")
        } else {
            (
                "Nada en esta lista",
                "No hay paquetes que coincidan con el filtro.",
            )
        };
        return col()
            .key("package-list")
            .w_full()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .child(body.child(empty_state(k, title, detail)));
    }
    let pending: Vec<&InstalledPackage> = rows
        .iter()
        .filter(|package| s.upgrade_for(&package.id).is_some())
        .collect();
    let rest: Vec<&InstalledPackage> = rows
        .iter()
        .filter(|package| s.upgrade_for(&package.id).is_none())
        .collect();
    if !pending.is_empty() {
        body = body
            .child(section_label(
                k,
                format!("Actualizaciones disponibles · {}", pending.len()),
            ))
            .children(pending.iter().map(|package| package_row(s, k, package)));
    }
    if !rest.is_empty() {
        body = body
            .child(section_label(k, format!("Al día · {}", rest.len())))
            .children(rest.iter().map(|package| package_row(s, k, package)));
    }
    k.scroll_bar(
        col()
            .key("package-list")
            .w_full()
            .min_w(0.0)
            .grow(1.0)
            .min_h(0.0)
            .scroll(ScrollSpec::default())
            .child(body),
    )
    .grow(1.0)
    .min_w(0.0)
    .min_h(0.0)
}

fn package_row(s: &AppState, k: &Kit, package: &InstalledPackage) -> El {
    let selected = s.selected_package_id.as_deref() == Some(package.id.as_str());
    let upgrade = s.upgrade_for(&package.id);
    let mut content = row()
        .grow(1.0)
        .min_w(0.0)
        .center_y()
        .gap(8.0)
        .child(
            col()
                .gap(1.0)
                .grow(1.0)
                .min_w(0.0)
                .child(
                    text(package.name.clone())
                        .font(k.ty.ui_medium)
                        .color(k.c.text_base)
                        .truncate(),
                )
                .child(
                    text(package.version.clone())
                        .font(k.ty.mono)
                        .color(k.c.text_muted)
                        .truncate(),
                ),
        )
        .child(kind_badge(k, package.kind));
    if let Some(upgrade) = upgrade {
        content = content.child(upgrade_badge(
            k,
            &package.version,
            &upgrade.available_version,
        ));
    }
    let row_el = k.interactive(
        row()
            .key(format!(
                "package-{}-{}",
                package.kind.as_str(),
                package.name
            ))
            .w_full()
            .min_w(0.0)
            .center_y()
            .gap(8.0)
            .padding(8.0)
            .radius(k.radius.md)
            .role("button")
            .label(format!("{} {}", package.name, package.version))
            .fill(if selected { k.c.layer_02 } else { k.c.layer_01 })
            .border(
                1.0,
                if selected {
                    k.c.border_active
                } else {
                    k.c.border_weak
                },
            )
            .on_press({
                let package = package.clone();
                move |s: &mut AppState| s.select(Some(package.clone()))
            })
            .child(content),
    );
    match upgrade {
        Some(upgrade) => {
            let entry = upgrade.clone();
            row_el.child(
                Button::new("Actualizar")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Mini)
                    .on_press(move |s: &mut AppState| s.propose_upgrade_entry(&entry))
                    .build(k)
                    .key(format!("package-upgrade-{}", package.name)),
            )
        }
        None => row_el,
    }
}

fn detail_panel(s: &AppState, k: &Kit, id: &ProviderId) -> El {
    let panel = col()
        .key("detail")
        .w(DETAIL_WIDTH)
        .h_full()
        .min_h(0.0)
        .padding(16.0)
        .gap(12.0)
        .border(1.0, k.c.border_weak)
        .fill(k.c.layer_01);
    let Some(package) = s.selected_package().filter(|p| p.provider == *id) else {
        return panel.child(empty_state(
            k,
            "Elige un paquete",
            "El comando exacto se muestra antes de ejecutarlo.",
        ));
    };
    let mut body = col().w_full().min_w(0.0).gap(12.0);
    body = body
        .child(
            row()
                .w_full()
                .min_w(0.0)
                .center_y()
                .gap(8.0)
                .child(
                    text(package.name.clone())
                        .font(k.ty.body_medium)
                        .color(k.c.text_base)
                        .grow(1.0)
                        .min_w(0.0)
                        .truncate(),
                )
                .child(kind_badge(k, package.kind)),
        )
        .child(field_row(k, "Versión", &package.version))
        .child(field_row(k, "Gestor", s.display_name(&package.provider)));
    if let Some(upgrade) = s.upgrade_for(&package.id) {
        body = body.child(field_row(k, "Disponible", &upgrade.available_version));
        if upgrade.pinned {
            body = body.child(
                text("Está fijado. Homebrew puede saltarse la actualización.")
                    .font(k.ty.caption())
                    .color(k.c.text_muted)
                    .wrap(),
            );
        }
    }
    body = match (&s.details, &s.detail_error) {
        (Some(details), _) => {
            let mut block = body;
            if !details.summary.is_empty() {
                block = block.child(
                    text(details.summary.clone())
                        .font(k.ty.ui)
                        .color(k.c.text_muted)
                        .wrap(),
                );
            }
            if let Some(homepage) = &details.homepage {
                block = block.child(
                    text(homepage.clone())
                        .font(k.ty.mono)
                        .color(k.c.text_accent)
                        .selectable(true)
                        .truncate(),
                );
            }
            let location = details
                .location
                .clone()
                .or_else(|| package.location.clone());
            if let Some(location) = location {
                block = block.child(field_row(k, "Ruta", &location));
            }
            if !details.dependencies.is_empty() {
                block = block.child(field_row(
                    k,
                    "Dependencias",
                    &details.dependencies.join(", "),
                ));
            }
            block
        }
        (None, Some(error)) => body.child(
            row()
                .w_full()
                .min_w(0.0)
                .gap(6.0)
                .items_start()
                .child(icon_el(&theme::WARNING, k.c.danger.fg, 12.0))
                .child(
                    text(error.clone())
                        .font(k.ty.ui)
                        .color(k.c.danger.fg)
                        .wrap()
                        .grow(1.0)
                        .min_w(0.0),
                ),
        ),
        (None, None) => body.child(
            row()
                .gap(8.0)
                .center_y()
                .child(Spinner::new().size(12.0).build(k))
                .child(
                    text("Leyendo el detalle…")
                        .font(k.ty.ui)
                        .color(k.c.text_muted),
                ),
        ),
    };
    let homepage = s
        .details
        .as_ref()
        .and_then(|details| details.homepage.as_deref())
        .map(str::trim)
        .filter(|url| crate::state::valid_web_url(url));
    let location = s
        .details
        .as_ref()
        .and_then(|details| details.location.clone())
        .or_else(|| package.location.clone());
    if homepage.is_some() || location.as_deref().is_some_and(|path| !path.is_empty()) {
        let mut quick_actions = row()
            .key("detail-quick-actions")
            .w_full()
            .gap(8.0)
            .center_y()
            .wrap();
        if let Some(url) = homepage {
            let url = url.to_owned();
            quick_actions = quick_actions.child(
                Button::new("Abrir web")
                    .icon(&theme::EXTERNAL)
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Mini)
                    .on_press(move |s: &mut AppState| s.open_web(&url))
                    .build(k)
                    .key("detail-open-web"),
            );
        }
        if let Some(path) = location.as_deref().filter(|path| !path.is_empty()) {
            let path = path.to_owned();
            quick_actions = quick_actions.child(
                Button::new("Mostrar en Finder")
                    .icon(&theme::FOLDER)
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Mini)
                    .on_press(move |s: &mut AppState| s.reveal_in_finder(&path))
                    .build(k)
                    .key("detail-reveal-finder"),
            );
        }
        body = body.child(quick_actions);
    }
    if s.upgrade_for(&package.id).is_some()
        && let Some(preview) = s.preview(package, true)
    {
        body = body.child(command_card(
            k,
            s.show_background,
            "Actualizar ejecutaría",
            &preview,
            "detail-copy-upgrade",
        ));
    }
    if let Some(preview) = s.preview(package, false) {
        body = body.child(command_card(
            k,
            s.show_background,
            "Desinstalar ejecutaría",
            &preview,
            "detail-copy-uninstall",
        ));
    }
    let actions = row()
        .key("detail-actions")
        .w_full()
        .gap(8.0)
        .pt(10.0)
        .center_y()
        .border_sides([1.0, 0.0, 0.0, 0.0], k.c.border_weak)
        .child(
            Button::new("Actualizar")
                .icon(&theme::UPDATE)
                .variant(ButtonVariant::Submit)
                .control_size(ControlSize::Small)
                .on_press({
                    let package = (*package).clone();
                    move |s: &mut AppState| s.propose_upgrade(&package)
                })
                .build(k)
                .key("detail-upgrade"),
        )
        .child(
            Button::new("Desinstalar")
                .icon(&theme::UNINSTALL)
                .variant(ButtonVariant::Danger)
                .control_size(ControlSize::Small)
                .on_press({
                    let package = (*package).clone();
                    move |s: &mut AppState| s.propose_uninstall(&package)
                })
                .build(k)
                .key("detail-uninstall"),
        );
    panel
        .child(
            k.scroll_bar(
                col()
                    .key("detail-body")
                    .w_full()
                    .min_w(0.0)
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(ScrollSpec::default())
                    .child(body),
            )
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0),
        )
        .child(actions)
}
