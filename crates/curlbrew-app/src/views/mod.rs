//! La ventana de Curlbrew: barra lateral, panel principal, registro y diálogos.
//!
//! El árbol se construye entero en cada fotograma a partir de [`AppState`]; las claves estables
//! (`.key(..)`) conservan la identidad de cada fila entre fotogramas, y los manejadores solo
//! encolan cambios (`&mut AppState`) que se aplican entre fotogramas.

mod dialogs;
mod installers;
mod log;
mod overview;
mod provider;
pub(crate) mod title_fx;

pub use dialogs::dialogs;

use curlbrew_core::PackageKind;
use rune::{Color, Cx, El, SurfaceFit, col, el, row, text};
use rune_kit::shell::{Sidebar, SidebarRow, SidebarSection, SidebarToggle, SplitView, Toolbar};
use rune_kit::{
    Badge, BadgeVariant, Button, ButtonVariant, ControlSize, Divider, IconButton,
    IconButtonVariant, Kit, Spinner,
};

use crate::assets;
use crate::state::{AppState, Section};
use crate::theme;

/// Vista raíz: cuerpo más capas de superposición.
pub fn app(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let k = theme::kit(s.is_dark(cx.system_dark()));
    let mut layer = Vec::new();
    let body = window(s, &k, cx);
    dialogs(s, &k, &mut layer);
    rune_kit::root(body, layer)
}

fn window(s: &AppState, k: &Kit, cx: &mut Cx<AppState>) -> El {
    let mut main = col().key("main-pane").w_full().h_full().min_h(0.0);
    if s.show_background {
        let tint = k.c.text_base.alpha(if k.dark { 0.18 } else { 0.17 });
        let backdrop = el()
            .key("app-background")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .pixels_fit(assets::app_background(), SurfaceFit::Fill)
            .pixels_tint(tint)
            .a11y_hidden();
        main = main.child(backdrop);
    }
    main = main
        .child(notice_banner(s, k))
        .child(content(s, k).grow(1.0).min_h(0.0))
        .child(log::log_panel(s, k));
    SplitView::new(main)
        .sidebar(&s.sidebar, |s: &mut AppState| &mut s.sidebar, sidebar(s, k))
        .toolbar(toolbar(s, k))
        .titlebar_inset(cx.titlebar_inset())
        .frame_inset(8.0)
        .toolbar_in_panel()
        .sidebar_padding(12.0, 4.0)
        .sidebar_toggle(
            SidebarToggle::new()
                .size(ControlSize::Large)
                .past_lights(16.0)
                .edge(18.0)
                .gap(4.0)
                .in_header()
                .unread(s.total_upgrade_count() > 0),
        )
        .reduced_motion(cx.is_reduced_motion())
        .build(k)
        .fill(k.c.bg_base)
}

fn content(s: &AppState, k: &Kit) -> El {
    match &s.section {
        Section::Overview => overview::overview(s, k),
        Section::Provider(id) => provider::provider(s, k, id),
        Section::Installers => installers::installers(s, k),
    }
}

// --- barra lateral -------------------------------------------------------------------------

fn sidebar(s: &AppState, k: &Kit) -> El {
    let total = s.total_upgrade_count();
    let mut summary = SidebarRow::new("Resumen")
        .icon(&theme::OVERVIEW)
        .height(32.0)
        .selected(matches!(s.section, Section::Overview))
        .on_select(|s: &mut AppState, _| s.select_section(Section::Overview));
    if total > 0 {
        summary = summary.badge(total.to_string());
    }
    let session = SidebarSection::new("Gestores").key("nav-managers");
    let mut managers = session;
    for (id, name) in s.entries() {
        let count = s.upgrade_count(&id);
        let mut row = SidebarRow::new(name)
            .icon(theme::provider_icon(id.as_str()))
            .height(32.0)
            .selected(matches!(&s.section, Section::Provider(current) if *current == id))
            .on_select({
                let id = id.clone();
                move |s: &mut AppState, _| s.open_provider(id.clone())
            });
        if count > 0 {
            row = row.badge(count.to_string());
        }
        managers = managers.row(row.build(k).key(format!("nav-{}", id.as_str())));
    }
    let brand = row()
        .key("sidebar-brand")
        .w_full()
        .center_y()
        .gap(8.0)
        .px(6.0)
        .py(4.0)
        .child(
            el().key("sidebar-logo")
                .size(28.0, 28.0)
                .pixels_fit(assets::app_logo(), SurfaceFit::Fit)
                .a11y_hidden(),
        )
        .child(text("Curlbrew").font(k.ty.body_medium).color(k.c.text_base));
    Sidebar::new()
        .label("Curlbrew")
        .inset(0.0)
        .header_gap(4.0)
        .header_padding(2.0, 10.0)
        .row_gap(2.0)
        .header(brand)
        .header(summary.build(k).key("nav-overview"))
        .section(managers)
        .child(
            SidebarRow::new("Instaladores")
                .icon(&theme::INSTALLERS)
                .height(32.0)
                .selected(matches!(s.section, Section::Installers))
                .on_select(|s: &mut AppState, _| s.select_section(Section::Installers))
                .build(k)
                .key("nav-installers"),
        )
        .footer(sidebar_app_footer(s, k))
        .build(k)
}

/// Pie dedicado de la barra lateral para la versión y actualización de la propia app Curlbrew.
/// Así nunca compite visualmente con las actualizaciones de paquetes/dependencias.
fn sidebar_app_footer(s: &AppState, k: &Kit) -> El {
    let version = s.app_version().to_owned();
    let updating = s.is_checking_app_update || s.is_updating_app;
    let content = match &s.offered_update {
        Some(release) => col()
            .key("sidebar-app-footer")
            .w_full()
            .gap(6.0)
            .padding(10.0)
            .radius(k.radius.md)
            .fill(k.c.layer_01)
            .border(1.0, k.c.border_weak)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(6.0)
                    .child(
                        el().size(18.0, 18.0)
                            .pixels_fit(assets::app_logo(), SurfaceFit::Fit)
                            .a11y_hidden(),
                    )
                    .child(
                        text(format!("App v{} disponible", release.version))
                            .font(k.ty.small_medium)
                            .color(k.c.text_base)
                            .grow(1.0)
                            .truncate(),
                    ),
            )
            .child(
                Button::new("Actualizar app")
                    .variant(ButtonVariant::Submit)
                    .control_size(ControlSize::Mini)
                    .on_press(|s: &mut AppState| s.present_app_update())
                    .build(k)
                    .key("sidebar-app-update"),
            ),
        None => {
            let mut top = row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(
                    el().size(18.0, 18.0)
                        .pixels_fit(assets::app_logo(), SurfaceFit::Fit)
                        .a11y_hidden(),
                )
                .child(
                    text(format!("Curlbrew v{version}"))
                        .font(k.ty.small)
                        .color(k.c.text_muted)
                        .grow(1.0)
                        .truncate(),
                );
            if updating {
                top = top.child(Spinner::new().size(11.0).build(k));
            }
            let action_label = if s.is_checking_app_update {
                "Comprobando…"
            } else {
                "Comprobar versión"
            };
            col()
                .key("sidebar-app-footer")
                .w_full()
                .items_start()
                .gap(4.0)
                .px(6.0)
                .py(4.0)
                .child(top)
                .child(
                    Button::new(action_label)
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Mini)
                        .on_press(|s: &mut AppState| s.check_for_app_update(true))
                        .build(k)
                        .key("sidebar-app-update"),
                )
        }
    };
    col()
        .w_full()
        .gap(8.0)
        .pt(6.0)
        .pb(4.0)
        .child(Divider::horizontal().build(k))
        .child(content)
}

// --- barra de herramientas -----------------------------------------------------------------

fn toolbar(s: &AppState, k: &Kit) -> Toolbar {
    let mut actions = row().gap(8.0).center_y();
    actions = actions.child(
        Button::new("Fondo")
            .icon(&theme::BACKGROUND)
            .variant(if s.show_background {
                ButtonVariant::Neutral
            } else {
                ButtonVariant::Ghost
            })
            .control_size(ControlSize::Small)
            .on_press(|s: &mut AppState| s.toggle_background())
            .build(k)
            .key("toolbar-background"),
    );
    actions = actions.child(
        Button::new(format!("Tema: {}", s.theme_mode.label()))
            .icon(&theme::THEME)
            .variant(ButtonVariant::Neutral)
            .control_size(ControlSize::Small)
            .on_press(|s: &mut AppState| s.cycle_theme())
            .build(k)
            .key("toolbar-theme"),
    );
    if s.is_busy {
        actions = actions.child(
            Button::new("Detener")
                .icon(&theme::STOP)
                .variant(ButtonVariant::Danger)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut AppState| s.cancel())
                .build(k)
                .key("toolbar-stop"),
        );
    } else {
        actions = actions.child(
            Button::new("Recargar")
                .icon(&theme::RELOAD)
                .variant(ButtonVariant::Neutral)
                .control_size(ControlSize::Small)
                .on_press(|s: &mut AppState| s.start_reload())
                .build(k)
                .key("toolbar-reload"),
        );
    }
    Toolbar::new().title(s.section.title(s)).trailing(actions)
}

// --- piezas compartidas ---------------------------------------------------------------------

/// Ancho de la columna de detalle, para que lista y detalle no se peleen.
pub(crate) const DETAIL_WIDTH: f32 = 340.0;

/// Un aviso efímero en una píldora, encima del contenido.
fn notice_banner(s: &AppState, k: &Kit) -> El {
    let height = if s.notice.is_some() { 38.0 } else { 0.0 };
    let mut band = row().key("notice-band").w_full().h(height).center();
    if let Some(notice) = &s.notice {
        let (fill, ink, icon) = if notice.is_error {
            (k.c.danger.bg, k.c.danger.fg, &theme::ERROR)
        } else {
            (k.c.success.bg, k.c.success.fg, &theme::CHECK)
        };
        let pill = row()
            .key("notice")
            .center_y()
            .gap(8.0)
            .padding(8.0)
            .pl(12.0)
            .pr(6.0)
            .radius(999.0)
            .fill(fill)
            .border(1.0, ink.alpha(0.28))
            .child(icon_el(icon, ink, 13.0))
            .child(
                text(notice.text.clone())
                    .font(k.ty.ui_medium)
                    .color(ink)
                    .truncate(),
            )
            .child(
                IconButton::new(k.glyph.close)
                    .variant(IconButtonVariant::Ghost)
                    .control_size(ControlSize::Mini)
                    .label("Descartar el aviso")
                    .on_press(|s: &mut AppState| s.dismiss_notice())
                    .build(k)
                    .key("notice-dismiss"),
            );
        band = band.child(pill);
    }
    band
}

/// Un icono pintado en un color, al tamaño pedido.
pub(crate) fn icon_el(icon: &'static rune::Icon, color: Color, size: f32) -> El {
    rune::icon(icon, size).color(color)
}

/// Etiqueta de sección: mayúsculas pequeñas y color tenue.
pub(crate) fn section_label(k: &Kit, title: impl Into<String>) -> El {
    text(title.into().to_uppercase())
        .font(k.ty.small_medium)
        .color(k.c.text_faint)
        .w_full()
}

/// Tarjeta con borde y radio del kit.
///
/// La translucidez solo tiene sentido con la ilustración detrás: con el fondo apagado la tarjeta
/// vuelve a ser opaca, para no pagar composición por un hueco que se ve igual.
pub(crate) fn card(k: &Kit, show_background: bool) -> El {
    let fill = if show_background {
        k.c.layer_01.alpha(0.89)
    } else {
        k.c.layer_01
    };
    col()
        .gap(10.0)
        .padding(14.0)
        .w_full()
        .radius(k.radius.lg)
        .fill(fill)
        .border(1.0, k.c.border_weak)
}

/// Caja monoespaciada seleccionable para comandos y rutas.
pub(crate) fn command_box(k: &Kit, command: &str) -> El {
    col()
        .w_full()
        .padding(10.0)
        .radius(k.radius.md)
        .fill(k.c.layer_02)
        .child(
            text(command.to_owned())
                .font(k.ty.mono)
                .color(k.c.text_base)
                .selectable(true)
                .wrap(),
        )
}

/// Tarjeta con un comando exacto a la vista y su botón de copiar.
pub(crate) fn command_card(
    k: &Kit,
    show_background: bool,
    title: &str,
    command: &str,
    key: &str,
) -> El {
    let command = command.to_owned();
    card(k, show_background)
        .key(format!("{key}-card"))
        .items_start()
        .gap(6.0)
        .child(
            text(title.to_owned())
                .font(k.ty.caption())
                .color(k.c.text_faint),
        )
        .child(command_box(k, &command))
        .child(
            Button::new("Copiar comando")
                .icon(&theme::COPY)
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Mini)
                .on_press_tx(move |s: &mut AppState, tx: &mut rune::Tx| {
                    s.copy_text(tx, command.clone(), "Comando copiado");
                })
                .build(k)
                .key(key.to_owned()),
        )
}

/// Etiqueta y valor en una línea, con el valor a la derecha.
pub(crate) fn field_row(k: &Kit, label: &str, value: &str) -> El {
    row()
        .w_full()
        .gap(12.0)
        .items_start()
        .child(
            text(label.to_owned())
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .w(96.0)
                .shrink(),
        )
        .child(
            text(value.to_owned())
                .font(k.ty.ui)
                .color(k.c.text_base)
                .grow(1.0)
                .shrink()
                .selectable(true)
                .wrap(),
        )
}

/// Insignia pequeña con el tipo de paquete.
pub(crate) fn kind_badge(k: &Kit, kind: PackageKind) -> El {
    Badge::new(kind_title(kind))
        .variant(BadgeVariant::Subtle)
        .build(k)
}

/// Nombre legible de un tipo de paquete.
pub(crate) fn kind_title(kind: PackageKind) -> &'static str {
    match kind {
        PackageKind::Formula => "Fórmula",
        PackageKind::Cask => "Cask",
        PackageKind::GlobalPackage => "Global",
        PackageKind::Tool => "Herramienta",
        PackageKind::SystemPackage => "Sistema",
        PackageKind::Flatpak => "Flatpak",
    }
}

/// Insignia de actualización disponible: `instalada → disponible`.
pub(crate) fn upgrade_badge(k: &Kit, installed: &str, available: &str) -> El {
    row()
        .center_y()
        .gap(4.0)
        .px(7.0)
        .py(2.0)
        .radius(999.0)
        .fill(k.c.warning.bg)
        .child(icon_el(&theme::UPDATE, k.c.warning.fg, 11.0))
        .child(
            text(format!("{installed} → {available}"))
                .font(k.ty.small_medium)
                .color(k.c.warning.fg),
        )
}

/// Mensaje de lista vacía.
pub(crate) fn empty_state(k: &Kit, title: &str, detail: &str) -> El {
    col()
        .key("empty")
        .w_full()
        .py(28.0)
        .center()
        .gap(6.0)
        .child(
            text(title.to_owned())
                .font(k.ty.body_medium)
                .color(k.c.text_base),
        )
        .child(
            text(detail.to_owned())
                .font(k.ty.ui)
                .color(k.c.text_muted)
                .wrap(),
        )
}
