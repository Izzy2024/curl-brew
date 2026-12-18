//! Pruebas headless de la interfaz: `rune::Runtime` sin abrir ventana.
//!
//! Este paquete solo publica un binario (`Curlbrew`), así que las pruebas de integración no
//! pueden importarlo como crate: en su lugar incluyen los mismos módulos de `src/` con `#[path]`.
//! Lo que se ejecuta es exactamente el código de la app, con gestores y ejecutores falsos.

#![forbid(unsafe_code)]

#[path = "../src/assets.rs"]
mod assets;
#[path = "../src/demo/mod.rs"]
mod demo;
// `AppState::setup` solo lo usa `main` (el arranque real); aquí se inyecta el estado ya poblado.
#[allow(dead_code)]
#[path = "../src/state/mod.rs"]
mod state;
#[path = "../src/theme.rs"]
mod theme;
#[path = "../src/updater/mod.rs"]
mod updater;
#[path = "../src/views/mod.rs"]
mod views;

use std::time::Duration;

use curlbrew_core::{PackageKind, PackageKindFilter, ProviderId};
use rune::{Env, Runtime, TextEdit};

use state::{AppState, InstallerFilter, ThemeMode};

const WINDOW: (f32, f32) = (1120.0, 760.0);

fn runtime(state: AppState) -> Runtime<AppState> {
    let dark = state.is_dark(true);
    let mut rt = Runtime::new(state, views::app, WINDOW, Env::new(dark, 2.0));
    rt.poll = Some(AppState::tick);
    rt.frame(0.0);
    rt
}

fn click(rt: &mut Runtime<AppState>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("no existe el botón {key}"));
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(0.0);
}

/// Avanza fotogramas hasta que `ready` se cumple, porque las operaciones corren en otro hilo.
fn wait_until(
    rt: &mut Runtime<AppState>,
    mut ready: impl FnMut(&Runtime<AppState>) -> bool,
) -> bool {
    for _ in 0..600 {
        rt.frame(1.0 / 60.0);
        if ready(rt) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    false
}

#[test]
fn proposing_an_upgrade_never_runs_a_command() {
    let demo = demo::demo();
    let runner = demo.runner.clone();
    let mut rt = runtime(demo.state);
    assert!(runner.ran().is_empty(), "arrancar no ejecuta nada");

    click(&mut rt, "upgrade-run-btop");

    let pending = rt
        .state
        .pending
        .as_ref()
        .expect("el botón tiene que abrir la confirmación");
    assert_eq!(pending.script(), "brew upgrade btop");
    assert_eq!(pending.title, "Actualizar btop");
    assert!(runner.ran().is_empty(), "proponer no ejecuta ningún comando");
    // El diálogo está montado y muestra el comando exacto.
    assert!(rt.find("confirm-dialog").is_some());
    assert!(rt.find("confirm-run").is_some());
    let json = rt.accessibility_json().to_string();
    assert!(json.contains("brew upgrade btop"), "el comando se ve en el diálogo");
    assert!(json.contains("Se ejecutará este comando"));
}

#[test]
fn proposing_an_uninstall_also_only_asks() {
    let demo = demo::scene("provider");
    let runner = demo.runner.clone();
    let mut rt = runtime(demo.state);
    assert!(runner.ran().is_empty());

    click(&mut rt, "detail-uninstall");

    let pending = rt.state.pending.as_ref().expect("confirmación abierta");
    assert_eq!(pending.script(), "brew uninstall btop");
    assert!(runner.ran().is_empty(), "proponer no ejecuta ningún comando");
    assert!(rt.find("confirm-run").is_some());
}

#[test]
fn confirming_runs_the_command_and_logs_it() {
    let demo = demo::scene("confirm");
    let runner = demo.runner.clone();
    let mut rt = runtime(demo.state);
    assert!(runner.ran().is_empty(), "la escena no ejecuta nada por sí sola");

    click(&mut rt, "confirm-run");

    let done = wait_until(&mut rt, |rt| {
        rt.state.pending.is_none() && !rt.state.log_lines.is_empty() && !runner.ran().is_empty()
    });
    assert!(done, "el comando tiene que terminar y dejar registro");
    assert_eq!(
        runner.ran(),
        vec![vec!["brew".to_owned(), "upgrade".to_owned(), "btop".to_owned()]]
    );
    let lines: Vec<String> = rt.state.log_lines.iter().map(|l| l.text.clone()).collect();
    assert!(
        lines.iter().any(|line| line == "$ brew upgrade btop"),
        "el registro enseña el comando ejecutado: {lines:?}"
    );
    assert!(
        lines.iter().any(|line| line.contains("terminó con código 0")),
        "el registro enseña el resultado: {lines:?}"
    );
    assert!(rt.find("confirm-dialog").is_none(), "el diálogo se cierra");
}

#[test]
fn the_install_dialog_searches_and_proposes_without_running() {
    let demo = demo::scene("provider");
    let runner = demo.runner.clone();
    let mut rt = runtime(demo.state);

    click(&mut rt, "provider-install");
    assert!(rt.state.install_presented, "el botón abre el diálogo");
    assert!(rt.find("install-query").is_some());
    assert!(runner.ran().is_empty());

    rt.update(|s, _| {
        s.install_query = TextEdit::new("docker");
        s.search_install();
    });
    let found = wait_until(&mut rt, |rt| !rt.state.install_results.is_empty());
    assert!(found, "la búsqueda tiene que traer resultados");
    assert!(rt.find("install-result-docker").is_some());

    // Instalar desde el diálogo pasa por la confirmación, no ejecuta.
    click(&mut rt, "install-run-docker");
    let pending = rt.state.pending.as_ref().expect("confirmación abierta");
    assert_eq!(pending.script(), "brew install docker");
    assert!(!rt.state.install_presented, "el diálogo de instalación se cierra");
    assert!(runner.ran().is_empty(), "instalar todavía no ejecuta nada");
}

#[test]
fn the_app_update_dialog_explains_a_copy_that_cannot_be_replaced() {
    let demo = demo::scene("overview");
    let mut rt = runtime(demo.state);
    rt.update(|s, _| {
        s.offered_update = Some(curlbrew_core::AppRelease {
            version: "1.1.0".to_owned(),
            tag: "v1.1.0".to_owned(),
            asset_name: "Curlbrew-1.1.0.zip".to_owned(),
            download_url: "https://github.com/Izzy2024/curl-brew/releases/download/v1.1.0/Curlbrew-1.1.0.zip".to_owned(),
            notes_url: "https://github.com/Izzy2024/curl-brew/releases/tag/v1.1.0".to_owned(),
            sha256: "a".repeat(64),
        });
    });
    rt.frame(0.0);
    // El binario de prueba no corre dentro de un `.app`, así que no se puede reemplazar.
    rt.update(|s, _| s.present_app_update());
    rt.frame(0.0);
    assert!(rt.state.error_message.is_some());
    assert!(rt.find("error-ok").is_some());

    // El diálogo de actualización, cuando se abre, enseña la URL de descarga.
    rt.update(|s, _| {
        s.dismiss_error();
        s.app_update_presented = true;
    });
    rt.frame(0.0);
    let json = rt.accessibility_json().to_string();
    assert!(json.contains("Curlbrew-1.1.0.zip"));
    assert!(rt.find("app-update-run").is_some());
    assert!(rt.find("app-update-cancel").is_some());
}

#[test]
fn app_update_lives_only_in_the_sidebar_footer() {
    let demo = demo::scene("overview");
    let mut rt = runtime(demo.state);
    assert!(rt.find("toolbar-app-update").is_none(), "no debe salir en la toolbar");
    assert!(rt.find("overview-app-update").is_none(), "no debe mezclarse en Resumen");
    assert!(rt.find("overview-self-update").is_none());
    assert!(rt.find("sidebar-app-footer").is_some());
    assert!(rt.find("sidebar-app-update").is_some());

    // Cuando aparece una versión nueva de la app, sigue confinada al pie de la barra lateral.
    rt.update(|s, _| {
        s.offered_update = Some(curlbrew_core::AppRelease {
            version: "1.2.0".to_owned(),
            tag: "v1.2.0".to_owned(),
            asset_name: "Curlbrew-1.2.0.zip".to_owned(),
            download_url: "https://github.com/Izzy2024/curl-brew/releases/download/v1.2.0/Curlbrew-1.2.0.zip".to_owned(),
            notes_url: "https://github.com/Izzy2024/curl-brew/releases/tag/v1.2.0".to_owned(),
            sha256: "a".repeat(64),
        });
    });
    rt.frame(0.0);
    assert!(rt.find("toolbar-app-update").is_none());
    assert!(rt.find("overview-app-update").is_none());
    assert!(rt.find("sidebar-app-update").is_some());
    let json = rt.accessibility_json().to_string();
    assert!(json.contains("App v1.2.0 disponible"));
    assert!(json.contains("Actualizar app"));
}

#[test]
fn global_upgrade_all_proposes_every_manager_at_once() {
    let demo = demo::scene("overview");
    let runner = demo.runner.clone();
    let mut rt = runtime(demo.state);
    assert!(rt.find("upgrade-all-global").is_some());

    click(&mut rt, "upgrade-all-global");

    let pending = rt
        .state
        .pending
        .as_ref()
        .expect("el botón global tiene que abrir la confirmación");
    assert_eq!(pending.commands.len(), 3, "btop + ffmpeg + typescript");
    assert_eq!(pending.title, "Actualizar todo (3 paquetes)");
    assert!(pending.warning.is_some());
    assert!(runner.ran().is_empty(), "nunca ejecuta antes de confirmar");
}

#[test]
fn manager_load_error_is_copyable_and_extracts_brew_trust_commands() {
    let demo = demo::scene("overview");
    let mut rt = runtime(demo.state);
    let err = "Error: Refusing to load cask nikitabobko/tap/aerospace from untrusted tap nikitabobko/tap.\nRun `brew trust --cask nikitabobko/tap/aerospace` or `brew trust nikitabobko/tap` to trust it.";
    rt.update(move |s, _| {
        if let Some(brew) = s
            .snapshots
            .iter_mut()
            .find(|snap| snap.id == ProviderId::homebrew())
        {
            brew.load_error = Some(err.to_owned());
        }
    });
    for _ in 0..60 {
        rt.frame(1.0 / 60.0);
    }
    assert!(rt.find("manager-error-homebrew").is_some());
    assert!(rt.find("manager-error-copy-homebrew").is_some());
    assert!(rt.find("manager-error-cmd-homebrew-0").is_some());
    assert!(rt.find("manager-error-cmd-homebrew-1").is_some());

    // Pulsar copiar error no navega fuera de Resumen.
    click(&mut rt, "manager-error-copy-homebrew");
    assert!(matches!(rt.state.section, state::Section::Overview));
    assert!(
        rt.state
            .notice
            .as_ref()
            .is_some_and(|n| n.text.contains("Error copiado"))
    );
}

#[test]
fn changing_section_clears_the_filters() {
    let demo = demo::scene("provider");
    let mut rt = runtime(demo.state);
    // Estado de filtros y selección de la sección del gestor de Homebrew.
    rt.update(|s, _| {
        s.query = TextEdit::new("curl");
        s.kind_filter = PackageKindFilter::Only(PackageKind::Formula);
        s.upgrades_only = true;
    });
    rt.frame(0.0);
    let btop = rt
        .state
        .packages
        .iter()
        .find(|p| p.name == "btop")
        .cloned()
        .expect("btop instalado");
    rt.update(move |s, _| s.select_now(Some(btop)));
    rt.frame(0.0);
    assert_eq!(rt.state.query.text, "curl");
    assert!(rt.state.selected_package_id.is_some());

    // Cambiar de gestor desde la barra lateral.
    click(&mut rt, "nav-npm");

    assert!(
        matches!(&rt.state.section, state::Section::Provider(id) if *id == ProviderId::npm()),
        "la sección cambia a npm"
    );
    assert_eq!(rt.state.query.text, "", "el buscador se limpia");
    assert_eq!(rt.state.kind_filter, PackageKindFilter::All);
    assert!(rt.state.selected_package_id.is_none(), "suelta la selección");
    assert!(rt.state.upgrades_only, "seguir dentro de un gestor conserva «solo actualizaciones»");

    // Y al salir de los gestores, el conmutador también se apaga.
    click(&mut rt, "nav-overview");
    assert!(!rt.state.upgrades_only);
    assert_eq!(rt.state.query.text, "");
}

#[test]
fn every_scene_renders_and_exposes_its_elements() {
    let expectations: [(&str, &[&str]); 5] = [
        (
            "overview",
            &[
                "Resumen",
                "Actualizaciones pendientes",
                "Homebrew",
                "btop",
                "Actualizar todo",
            ],
        ),
        ("dark-overview", &["Resumen", "Homebrew", "actualizaciones"]),
        (
            "provider",
            &["btop", "Solo actualizaciones", "Instalar", "Desinstalar"],
        ),
        (
            "confirm",
            &["Ejecutar", "Cancelar", "brew upgrade btop"],
        ),
        ("installers", &["Magpie", "Instalado", "Comando oficial"]),
    ];
    for (name, needles) in expectations {
        let demo = demo::scene(name);
        let mut rt = runtime(demo.state);
        rt.frame(0.0);
        let json = rt.accessibility_json().to_string().to_lowercase();
        for needle in needles {
            assert!(
                json.contains(&needle.to_lowercase()),
                "la escena {name} debería contener {needle:?}"
            );
        }
        // Y el panel de registro siempre está ahí.
        assert!(rt.find("log").is_some(), "escena {name} sin registro");
        assert!(rt.find("log-copy").is_some(), "escena {name} sin botón copiar");
    }
}

#[test]
fn dark_and_light_scenes_paint_different_backgrounds() {
    let light = demo::scene("overview");
    let mut light_rt = runtime(light.state);
    light_rt.set_system_dark(false);
    light_rt.frame(0.0);
    assert!(!light_rt.state.is_dark(false));

    let dark = demo::scene("dark-overview");
    let mut dark_rt = runtime(dark.state);
    dark_rt.frame(0.0);
    assert!(dark_rt.state.is_dark(false));
    // Cada modo deriva su propia paleta.
    assert_ne!(
        theme::kit(true).c.bg_base,
        theme::kit(false).c.bg_base
    );
}


#[test]
fn the_up_to_date_state_shows_the_app_name_and_the_ball() {
    let demo = demo::scene("overview");
    let mut rt = runtime(demo.state);
    // Sin actualizaciones pendientes, el hueco lo llena la marca: el nombre de la app.
    rt.update(|s, _| s.upgrades_by_id.clear());
    rt.frame(0.0);
    let json = rt.accessibility_json().to_string();
    assert!(json.contains("Curlbrew"), "el estado vacío pinta el nombre de la app");
    assert!(!json.contains("Todo al d\u{ed}a"), "el rótulo genérico ya no se usa");
    assert!(rt.find("title-fx").is_some(), "el bloque de la marca existe");
    assert!(rt.find("title-wordmark").is_some(), "el nombre tiene su nodo");
    assert!(rt.find("title-ball").is_some(), "y la bolita también");
}

#[test]
fn the_ball_waits_still_until_it_is_touched_then_spins() {
    let demo = demo::scene("overview");
    let mut rt = runtime(demo.state);
    rt.update(|s, _| s.upgrades_by_id.clear());
    rt.frame(0.0);
    assert!(
        !rt.state.title_fx.spinning(),
        "nace quieta: no es un adorno que se mueve solo"
    );

    // El toque la pone en marcha y la hace saltar.
    click(&mut rt, "title-ball");
    assert!(rt.state.title_fx.spinning(), "el toque arranca el giro");
    rt.frame(0.1);
    let angle_a = rt.state.title_fx.pose(rt.state.clock).1;
    rt.frame(1.2);
    let angle_b = rt.state.title_fx.pose(rt.state.clock).1;
    assert_ne!(angle_a, angle_b, "y el ángulo avanza con el reloj");

    // El salto termina, el giro no.
    rt.frame(hr_hop_end(&rt));
    assert!(
        rt.state.title_fx.pose(rt.state.clock).0.abs() < 1e-3,
        "ya está en el suelo"
    );
    assert!(rt.state.title_fx.spinning(), "pero sigue girando");
}

/// Un instante bastante después del salto de la bolita.
fn hr_hop_end(rt: &Runtime<AppState>) -> f64 {
    rt.state.clock + 1.0
}

#[test]
fn the_entrance_keeps_asking_for_frames_while_it_runs() {
    let demo = demo::scene("overview");
    let mut rt = runtime(demo.state);
    rt.update(|s, _| {
        s.upgrades_by_id.clear();
        s.title_fx.restart();
    });
    // A mitad de la cascada las piezas siguen cayendo: el árbol ya tiene el nombre y el
    // siguiente fotograma está pedido, así que no se queda a medias.
    rt.frame(0.05);
    let json = rt.accessibility_json().to_string();
    assert!(json.contains("Curlbrew"), "el nombre está en el árbol desde el principio");
    rt.frame(0.9);
    assert!(rt.find("title-wordmark").is_some(), "y sigue ahí al terminar");
}

#[test]
fn background_image_can_be_toggled_from_the_toolbar() {
    let demo = demo::scene("overview");
    let mut rt = runtime(demo.state);
    assert!(rt.state.show_background, "el fondo arranca activado");
    assert!(rt.find("app-background").is_some(), "la capa de fondo existe");
    assert!(rt.find("sidebar-logo").is_some(), "el logo se pinta en la barra lateral");

    click(&mut rt, "toolbar-background");
    assert!(!rt.state.show_background, "el botón oculta el fondo");
    assert!(rt.find("app-background").is_none(), "la capa de fondo desaparece al ocultarla");

    click(&mut rt, "toolbar-background");
    assert!(rt.state.show_background, "volver a pulsarlo la muestra otra vez");
    assert!(rt.find("app-background").is_some());
}

#[test]
fn theme_toolbar_cycles_through_all_modes() {
    let demo = demo::scene("overview");
    let mut rt = runtime(demo.state);
    assert!(rt.find("toolbar-theme").is_some());
    assert!(rt.accessibility_json().to_string().contains("Tema: Sistema"));

    click(&mut rt, "toolbar-theme");
    assert_eq!(rt.state.theme_mode, ThemeMode::Light);
    click(&mut rt, "toolbar-theme");
    assert_eq!(rt.state.theme_mode, ThemeMode::Dark);
    click(&mut rt, "toolbar-theme");
    assert_eq!(rt.state.theme_mode, ThemeMode::System);
}

#[test]
fn provider_quick_actions_only_preview_in_headless_mode() {
    let demo = demo::scene("provider");
    let runner = demo.runner.clone();
    let mut rt = runtime(demo.state);
    assert!(rt.find("detail-open-web").is_some());
    assert!(rt.find("detail-reveal-finder").is_some());

    click(&mut rt, "detail-open-web");
    assert!(rt.state.notice.as_ref().is_some_and(|notice| {
        !notice.is_error
            && notice.text == "Vista previa: abriría https://github.com/aristocratos/btop"
    }));
    click(&mut rt, "detail-reveal-finder");
    assert!(rt.state.notice.as_ref().is_some_and(|notice| {
        !notice.is_error
            && notice.text == "Vista previa: mostraría /opt/homebrew/Cellar/btop/1.4.0 en Finder"
    }));
    assert!(runner.ran().is_empty());
}

#[test]
fn installer_search_filters_and_quick_actions_work_headlessly() {
    let demo = demo::scene("installers");
    let runner = demo.runner.clone();
    let mut rt = runtime(demo.state);
    for key in [
        "installer-query",
        "installer-open-web",
        "installer-reveal-finder",
        "installer-filter-all",
        "installer-filter-installed",
        "installer-filter-missing",
    ] {
        assert!(rt.find(key).is_some(), "falta el control {key}");
    }

    click(&mut rt, "installer-query");
    click(&mut rt, "installer-open-web");
    assert!(
        rt.state
            .notice
            .as_ref()
            .is_some_and(|notice| notice.text == "Vista previa: abriría https://magpie.app/docs")
    );
    click(&mut rt, "installer-reveal-finder");
    assert!(rt.state.notice.as_ref().is_some_and(|notice| {
        notice.text == "Vista previa: mostraría /Applications/Magpie.app en Finder"
    }));

    click(&mut rt, "installer-filter-missing");
    assert_eq!(rt.state.installer_filter, InstallerFilter::Missing);
    assert!(rt.find("installer-magpie").is_none());
    assert!(rt.find("installer-ohmyzsh").is_some());

    rt.update(|s, _| s.installer_query = TextEdit::new("magpie"));
    rt.frame(0.0);
    assert!(
        rt.accessibility_json()
            .to_string()
            .contains("Ningún instalador coincide")
    );

    click(&mut rt, "installer-filter-all");
    assert_eq!(rt.state.installer_filter, InstallerFilter::All);
    assert!(rt.find("installer-magpie").is_some());
    assert!(rt.find("installer-ohmyzsh").is_none());
    assert!(runner.ran().is_empty());
}

#[test]
fn changing_section_resets_installer_search_and_filter() {
    let demo = demo::scene("installers");
    let mut rt = runtime(demo.state);
    rt.update(|s, _| {
        s.installer_query = TextEdit::new("magpie");
        s.installer_filter = InstallerFilter::Installed;
    });

    click(&mut rt, "nav-overview");

    assert_eq!(rt.state.installer_query.text, "");
    assert_eq!(rt.state.installer_filter, InstallerFilter::All);
}

/// Diagnóstico: vuelca el árbol con la geometría resuelta para revisarlo a ojo.
#[test]
#[ignore = "escribe /tmp/curlbrew-a11y.json"]
fn dump_up_to_date_layout() {
    let demo = demo::scene("overview");
    let mut rt = runtime(demo.state);
    rt.update(|s, _| s.upgrades_by_id.clear());
    rt.frame(0.0);
    rt.frame(0.7);
    let json = rt.accessibility_json().to_string();
    let out =
        std::env::var("CURLBREW_DUMP").unwrap_or_else(|_| "/tmp/curlbrew-a11y.json".to_owned());
    std::fs::write(&out, &json).expect("dump");
    println!("dump: {out}");
}
