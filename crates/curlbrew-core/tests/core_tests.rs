//! Integration tests for `curlbrew-core`.
//!
//! 1:1 port of `Tests/CellarCoreTests/CoreTests.swift` plus cancellation coverage for
//! `ProcessCommandRunner` and three `proptest` properties.

use curlbrew_core::{
    AppUpdateFailure, AppUpdateFeed, BinaryLocator, CancelToken, CommandDefaults, CommandRunning,
    InstalledPackage, Locating, OperationEvent, PackageKind, PackageKindFilter, PackageName,
    PackageOrdering, PackageSort, PackageUpgrade, PlannedCommand, ProcessCommandRunner,
    ProgressParser, ProviderId, SearchText, UpgradeBatch, UpgradeStep, VersionText,
};
use proptest::prelude::*;
use std::cmp::Ordering;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

fn release_json(version: &str, url: Option<&str>, prerelease: bool) -> String {
    let default = format!(
        "https://github.com/Izzy2024/curl-brew/releases/download/v{version}/Curlbrew-{version}.zip"
    );
    let download = url.unwrap_or(default.as_str());
    // Every fixture release carries a digest: the feed refuses releases without one.
    let digest = "a".repeat(64);
    format!(
        "{{\"tag_name\":\"v{version}\",\"prerelease\":{prerelease},\"assets\":[\
         {{\"name\":\"Curlbrew-{version}.dmg\",\
         \"browser_download_url\":\"https://github.com/Izzy2024/curl-brew/releases/download/v{version}/Curlbrew-{version}.dmg\"}},\
         {{\"name\":\"Curlbrew-{version}.zip\",\"digest\":\"sha256:{digest}\",\"browser_download_url\":\"{download}\"}}]}}"
    )
}

fn fixture(name: &str, version: &str, kind: PackageKind) -> InstalledPackage {
    InstalledPackage::new(name, version, ProviderId::homebrew(), kind)
}

fn upgrade_of(package: &InstalledPackage, available: &str) -> PackageUpgrade {
    PackageUpgrade::new(
        &package.name,
        package.provider.clone(),
        package.kind,
        &package.version,
        available,
        false,
    )
}

fn unique_missing_path() -> String {
    let directory = tempfile::tempdir().expect("tempdir");
    let path = directory.path().join("missing-exe");
    // Leak the directory so the path outlives this helper without existing on disk.
    std::mem::forget(directory);
    path.to_string_lossy().into_owned()
}

#[test]
fn accepts_package_names_and_rejects_flags() {
    assert!(PackageName::is_valid("wget"));
    assert!(PackageName::is_valid("python@3.12"));
    assert!(PackageName::is_valid("@scope/left-pad"));
    assert!(!PackageName::is_valid("--force"));
    assert!(!PackageName::is_valid("-g"));
    assert!(!PackageName::is_valid("../x"));
    assert!(!PackageName::is_valid(""));
}

#[test]
fn search_allows_words_but_not_control_characters() {
    assert_eq!(
        SearchText::normalize(" http client ").as_deref(),
        Some("http client")
    );
    assert_eq!(SearchText::normalize("bad\nname"), None);
    assert_eq!(SearchText::normalize("   "), None);
}

#[test]
fn locates_executable_on_given_path() {
    let directory = tempfile::tempdir().expect("tempdir");
    let binary = directory.path().join("echo-tool");
    std::fs::write(&binary, "#!/bin/sh\necho hi\n").expect("write binary");
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755))
        .expect("chmod binary");
    let locator = BinaryLocator::new(vec![directory.path().to_string_lossy().into_owned()]);
    assert_eq!(
        locator.locate("echo-tool").as_deref(),
        Some(binary.to_string_lossy().as_ref())
    );
    assert_eq!(locator.locate("missing-tool"), None);
}

#[test]
fn environment_path_keeps_homebrew_visible() {
    let merged = BinaryLocator::merged_search_paths("/usr/bin:/bin", "/Users/example");
    assert!(merged.contains(&"/opt/homebrew/bin".to_owned()));
    assert!(merged.contains(&"/Users/example/.bun/bin".to_owned()));
    assert_eq!(merged.first().map(String::as_str), Some("/usr/bin"));
}

#[test]
fn extra_paths_cover_the_linux_package_manager_directories() {
    let extra = BinaryLocator::extra_paths("/home/example");
    for expected in [
        "/opt/homebrew/bin",
        "/opt/homebrew/sbin",
        "/usr/local/bin",
        "/usr/bin",
        "/bin",
        "/home/linuxbrew/.linuxbrew/bin",
        "/home/linuxbrew/.linuxbrew/sbin",
        "/usr/local/sbin",
        "/usr/sbin",
        "/sbin",
        "/home/example/.local/bin",
        "/home/example/.local/share/pnpm",
        "/home/example/.bun/bin",
        "/home/example/.cargo/bin",
        "/home/example/.nix-profile/bin",
    ] {
        assert!(
            extra.iter().any(|path| path == expected),
            "falta {expected} en {extra:?}"
        );
    }
    // Todo absoluto: una entrada relativa dejaría que el cwd secuestre la búsqueda.
    assert!(extra.iter().all(|path| path.starts_with('/')));
    // Sin duplicados, para no escanear dos veces el mismo directorio.
    let mut unique = extra.clone();
    unique.sort();
    unique.dedup();
    assert_eq!(unique.len(), extra.len());
}

#[test]
fn linux_search_paths_reach_the_native_package_managers() {
    let merged = BinaryLocator::merged_search_paths("/usr/bin", "/home/example");
    assert!(merged.contains(&"/usr/sbin".to_owned()));
    assert!(merged.contains(&"/sbin".to_owned()));
    assert!(merged.contains(&"/home/linuxbrew/.linuxbrew/bin".to_owned()));
    assert!(merged.contains(&"/home/example/.local/share/pnpm".to_owned()));
    // Un directorio repetido en el PATH heredado no se añade dos veces.
    assert_eq!(merged.iter().filter(|path| *path == "/usr/bin").count(), 1);
}

#[test]
fn new_package_kinds_and_providers_are_stable_wire_names() {
    assert_eq!(PackageKind::SystemPackage.as_str(), "systemPackage");
    assert_eq!(PackageKind::Flatpak.as_str(), "flatpak");
    assert!(PackageKind::ALL.contains(&PackageKind::SystemPackage));
    assert!(PackageKind::ALL.contains(&PackageKind::Flatpak));
    assert_eq!(PackageKind::ALL.len(), 6);
    // Serde comparte el nombre con la UI: ambos extremos del protocolo ven la misma cadena.
    assert_eq!(
        serde_json::to_string(&PackageKind::SystemPackage).expect("serializar"),
        "\"systemPackage\""
    );
    assert_eq!(
        serde_json::to_string(&PackageKind::Flatpak).expect("serializar"),
        "\"flatpak\""
    );

    assert_eq!(ProviderId::APT, "apt");
    assert_eq!(ProviderId::DNF, "dnf");
    assert_eq!(ProviderId::PACMAN, "pacman");
    assert_eq!(ProviderId::FLATPAK, "flatpak");
    assert_eq!(ProviderId::apt().as_str(), "apt");
    assert_eq!(ProviderId::dnf().as_str(), "dnf");
    assert_eq!(ProviderId::pacman().as_str(), "pacman");
    assert_eq!(ProviderId::flatpak().as_str(), "flatpak");
    // La identidad incluye proveedor y tipo: un `flatpak` nunca colisiona con una fórmula.
    assert_ne!(
        curlbrew_core::package_identity(&ProviderId::flatpak(), PackageKind::Flatpak, "firefox"),
        curlbrew_core::package_identity(&ProviderId::homebrew(), PackageKind::Cask, "firefox")
    );
}

#[test]
fn echo_does_not_interpret_shell() {
    let directory = tempfile::tempdir().expect("tempdir");
    let marker = directory.path().join("marker");
    let argv = format!("$(touch {})", marker.to_string_lossy());
    let result = ProcessCommandRunner::new(false)
        .collect(&PlannedCommand::new(vec!["/bin/echo".into(), argv], "echo"));
    assert_eq!(result.exit_code, Some(0));
    assert!(result.stdout.contains("touch"));
    assert!(!marker.exists());
}

#[test]
fn rejects_shell_interpreter() {
    let directory = tempfile::tempdir().expect("tempdir");
    let marker = directory.path().join("marker");
    let touch = format!("touch {}", marker.to_string_lossy());
    let result = ProcessCommandRunner::new(false).collect(&PlannedCommand::new(
        vec!["/bin/zsh".into(), "-lc".into(), touch],
        "no",
    ));
    assert_eq!(
        result.failure.as_deref(),
        Some("rechazado: el ejecutor directo no corre un shell")
    );
    assert!(!marker.exists());
}

#[test]
fn false_exits_non_zero() {
    let result = ProcessCommandRunner::new(false)
        .collect(&PlannedCommand::new(vec!["/usr/bin/false".into()], "false"));
    assert_eq!(result.exit_code, Some(1));
    assert_eq!(result.failure, None);
}

#[test]
fn empty_argv_fails_before_launch() {
    let result = ProcessCommandRunner::new(false).collect(&PlannedCommand::new(Vec::new(), ""));
    assert_eq!(result.failure.as_deref(), Some("comando vacío"));
    assert_eq!(result.exit_code, None);
}

#[test]
fn run_streaming_with_stdin_pipes_bytes_and_closes_eof() {
    let result = ProcessCommandRunner::new(false).collect_with_stdin(
        &PlannedCommand::new(vec!["/bin/cat".into()], "cat"),
        Some(b"secret-line\n"),
        &CancelToken::new(),
    );
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.failure, None);
    assert_eq!(result.stdout, "secret-line\n");
}

#[test]
fn newer_github_release_is_the_zip_from_this_repo() {
    let data = release_json("0.2.0", None, false);
    let release = AppUpdateFeed::release(data.as_bytes(), "0.1.0").expect("valid release");
    let release = release.expect("newer release");
    assert_eq!(release.version, "0.2.0");
    assert_eq!(release.asset_name, "Curlbrew-0.2.0.zip");
    assert_eq!(
        release.download_url,
        "https://github.com/Izzy2024/curl-brew/releases/download/v0.2.0/Curlbrew-0.2.0.zip"
    );
    assert_eq!(
        AppUpdateFeed::release(release_json("0.2.0", None, false).as_bytes(), "0.2.0"),
        Ok(None)
    );
    assert_eq!(
        AppUpdateFeed::release(release_json("0.2.0", None, false).as_bytes(), "0.10.0"),
        Ok(None)
    );
}

#[test]
fn version_ten_is_newer_than_nine() {
    let release = AppUpdateFeed::release(release_json("0.10.0", None, false).as_bytes(), "0.9.0")
        .expect("valid release")
        .expect("0.10.0 is newer than 0.9.0");
    assert_eq!(release.version, "0.10.0");
}

#[test]
fn foreign_prerelease_and_query_updates_are_refused() {
    let foreign = release_json(
        "0.3.0",
        Some("https://example.com/Curlbrew-0.3.0.zip"),
        false,
    );
    assert_eq!(
        AppUpdateFeed::release(foreign.as_bytes(), "0.1.0"),
        Err(AppUpdateFailure::NoZip("0.3.0".to_owned()))
    );
    let with_query = release_json(
        "0.3.0",
        Some(
            "https://github.com/Izzy2024/curl-brew/releases/download/v0.3.0/Curlbrew-0.3.0.zip?x=1",
        ),
        false,
    );
    assert_eq!(
        AppUpdateFeed::release(with_query.as_bytes(), "0.1.0"),
        Err(AppUpdateFailure::NoZip("0.3.0".to_owned()))
    );
    assert_eq!(
        AppUpdateFeed::release(release_json("9.0.0", None, true).as_bytes(), "0.1.0"),
        Ok(None)
    );
}

#[test]
fn bundle_check_requires_identifier_and_version() {
    let good = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>app.curlbrew.macos</string>
<key>CFBundleShortVersionString</key><string>0.2.0</string>
<key>CFBundleExecutable</key><string>Curlbrew</string>
</dict></plist>"#;
    assert!(AppUpdateFeed::validate_bundle(good, "0.2.0"));
    assert!(!AppUpdateFeed::validate_bundle(good, "0.3.0"));
}

#[test]
fn batch_keeps_going_after_one_failure() {
    let report = UpgradeBatch::report(&[
        UpgradeStep::new("Actualizar wget con Homebrew", false, ""),
        UpgradeStep::new(
            "Actualizar left-pad con npm",
            true,
            "npm error path /Users/admin/.npm/_cacache/index-v5/32/51/abc\nnpm error code EACCES",
        ),
        UpgradeStep::new("Actualizar copilot con npm", false, ""),
    ]);
    assert_eq!(report.succeeded_summaries.len(), 2);
    assert_eq!(
        report.failed_summaries,
        vec!["Actualizar left-pad con npm".to_owned()]
    );
    assert_eq!(
        report.notice(),
        "Actualizadas 2 de 3. Las demás siguen pendientes."
    );
    assert_eq!(report.cache_hint.as_deref(), Some(UpgradeBatch::CACHE_HINT));
}

#[test]
fn other_permission_errors_are_not_the_npm_cache() {
    assert!(!UpgradeBatch::is_cache_permission(
        "npm error code EACCES\nnpm error path /usr/local/lib/node_modules"
    ));
    let report = UpgradeBatch::report(&[UpgradeStep::new(
        "Actualizar uno con npm",
        true,
        "network timeout",
    )]);
    assert_eq!(report.notice(), "Falló · Actualizar uno con npm");
    assert_eq!(report.cache_hint, None);
}

#[test]
fn missing_executable_fails_before_launch() {
    let result = ProcessCommandRunner::new(false)
        .collect(&PlannedCommand::new(vec![unique_missing_path()], "missing"));
    assert!(result.failure.is_some());
    assert_eq!(result.exit_code, None);
}

#[test]
fn updates_sort_first_then_alphabetical() {
    let packages = [
        fixture("zlib", "1.0.0", PackageKind::Formula),
        fixture("git", "1.0.0", PackageKind::Formula),
        fixture("curl", "1.0.0", PackageKind::Formula),
        fixture("wget", "1.0.0", PackageKind::Formula),
    ];
    let upgrades: std::collections::HashMap<String, PackageUpgrade> = [
        upgrade_of(&packages[0], "2.0.0"),
        upgrade_of(&packages[2], "2.0.0"),
    ]
    .into_iter()
    .map(|upgrade| (upgrade.id.clone(), upgrade))
    .collect();
    let arranged = PackageOrdering::arrange(
        &packages,
        "",
        &upgrades,
        false,
        PackageKindFilter::All,
        PackageSort::UpdatesFirst,
    );
    let names: Vec<&str> = arranged.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["curl", "zlib", "git", "wget"]);
}

#[test]
fn updates_only_keeps_just_packages_with_upgrades() {
    let packages = [
        fixture("git", "1.0.0", PackageKind::Formula),
        fixture("curl", "1.0.0", PackageKind::Formula),
        fixture("wget", "1.0.0", PackageKind::Formula),
    ];
    let upgrades: std::collections::HashMap<String, PackageUpgrade> =
        [upgrade_of(&packages[1], "2.0.0")]
            .into_iter()
            .map(|upgrade| (upgrade.id.clone(), upgrade))
            .collect();
    let arranged = PackageOrdering::arrange(
        &packages,
        "",
        &upgrades,
        true,
        PackageKindFilter::All,
        PackageSort::UpdatesFirst,
    );
    let names: Vec<&str> = arranged.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["curl"]);
}

#[test]
fn query_and_kind_filter_combine() {
    let packages = [
        fixture("git", "1.0.0", PackageKind::Formula),
        fixture("git-lfs", "1.0.0", PackageKind::Formula),
        fixture("raycast", "1.0.0", PackageKind::Cask),
    ];
    let arranged = PackageOrdering::arrange(
        &packages,
        "git",
        &std::collections::HashMap::new(),
        false,
        PackageKindFilter::Only(PackageKind::Formula),
        PackageSort::UpdatesFirst,
    );
    let names: Vec<&str> = arranged.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["git", "git-lfs"]);
}

#[test]
fn version_sort_is_numeric_not_lexical() {
    let packages = [
        fixture("a", "1.9.2", PackageKind::Formula),
        fixture("b", "1.10.0", PackageKind::Formula),
        fixture("c", "1.2.0", PackageKind::Formula),
    ];
    let arranged = PackageOrdering::arrange(
        &packages,
        "",
        &std::collections::HashMap::new(),
        false,
        PackageKindFilter::All,
        PackageSort::Version,
    );
    let names: Vec<&str> = arranged.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, vec!["b", "a", "c"]);
}

#[test]
fn version_compare_handles_uneven_lengths() {
    assert_eq!(VersionText::compare("1.10.0", "1.9.2"), Ordering::Greater);
    assert_eq!(VersionText::compare("1.0", "1.0.0"), Ordering::Less);
    assert_eq!(VersionText::compare("2.0.0", "2.0.0"), Ordering::Equal);
    assert_eq!(
        VersionText::compare("1.2.3-beta", "1.2.3"),
        Ordering::Greater
    );
}

#[test]
fn parses_homebrew_download_queue_progress_frames() {
    let active = ProgressParser::parse(
        "⠲ Bottle c-ares (1.34.9)          ##                Downloading  41.0KB/312.6KB",
    )
    .expect("active frame");
    assert_eq!(active.label, "Bottle c-ares (1.34.9)");
    assert_eq!(active.percent_text.as_deref(), Some("13%"));
    assert_eq!(
        active.transferred_text.as_deref(),
        Some("41.0 KB / 312.6 KB")
    );
    assert_eq!(active.remaining_text.as_deref(), Some("faltan 271.6 KB"));
    assert!(!active.is_finished);
    assert!(active.cli_bar_line.contains("13%"));
    assert!(active.cli_bar_line.contains("faltan 271.6 KB"));
    let active_fraction = active.fraction.expect("fraction");
    assert!((active_fraction - 41.0 / 312.6).abs() < 0.001);

    let unknown_total = ProgressParser::parse(
        "⠖ Bottle Manifest c-ares (1.34.9)                   Downloading   8.2KB/-------",
    )
    .expect("unknown total frame");
    assert_eq!(unknown_total.label, "Bottle Manifest c-ares (1.34.9)");
    assert_eq!(unknown_total.fraction, None);
    assert_eq!(unknown_total.percent_text, None);
    assert_eq!(unknown_total.remaining_text, None);
    assert_eq!(unknown_total.transferred_text.as_deref(), Some("8.2 KB"));
    assert!(!unknown_total.is_finished);
    assert!(unknown_total.cli_bar_line.contains("8.2 KB"));

    let done = ProgressParser::parse(
        "✔︎ Bottle c-ares (1.34.9)                            Downloaded  312.6KB/312.6KB",
    )
    .expect("done frame");
    assert_eq!(done.label, "Bottle c-ares (1.34.9)");
    assert_eq!(done.fraction, Some(1.0));
    assert_eq!(done.percent_text.as_deref(), Some("100%"));
    assert_eq!(
        done.transferred_text.as_deref(),
        Some("312.6 KB / 312.6 KB")
    );
    assert_eq!(done.remaining_text, None);
    assert!(done.is_finished);
    assert!(done.cli_bar_line.contains("100%"));
}

#[test]
fn parses_curl_progress_bar_and_meter_lines() {
    let bar = ProgressParser::parse(
        "###################################################                       72.1%",
    )
    .expect("curl bar");
    assert_eq!(bar.percent_text.as_deref(), Some("72%"));
    assert_eq!(bar.remaining_text.as_deref(), Some("falta 28%"));
    assert!(!bar.is_finished);
    assert!(bar.cli_bar_line.contains("72%"));
    let bar_fraction = bar.fraction.expect("fraction");
    assert!((bar_fraction - 0.721).abs() < 0.001);

    let meter = ProgressParser::parse(
        " 45  250M   45  112M    0     0  12.5M      0  0:00:20  0:00:09  0:00:11 13.1M",
    )
    .expect("curl meter");
    assert_eq!(meter.percent_text.as_deref(), Some("45%"));
    assert_eq!(meter.fraction, Some(0.45));
    assert!(!meter.is_finished);
    assert!(meter.transferred_text.is_some());
    assert!(
        meter
            .remaining_text
            .as_deref()
            .is_some_and(|text| text.contains("0:00:11"))
    );
    assert!(meter.cli_bar_line.contains("45%"));
}

#[test]
fn parses_pnpm_download_and_progress_lines() {
    let download =
        ProgressParser::parse("Downloading typescript@5.6.2: 12.34 MB/56.78 MB").expect("pnpm dl");
    assert_eq!(download.label, "typescript@5.6.2");
    assert_eq!(download.percent_text.as_deref(), Some("22%"));
    assert_eq!(
        download.transferred_text.as_deref(),
        Some("12.3 MB / 56.8 MB")
    );
    assert_eq!(download.remaining_text.as_deref(), Some("faltan 44.4 MB"));
    assert!(!download.is_finished);
    assert!(download.cli_bar_line.contains("22%"));

    let counts = ProgressParser::parse("Progress: resolved 20, reused 5, downloaded 8, added 0")
        .expect("pnpm progress");
    assert_eq!(counts.fraction, Some(0.65));
    assert_eq!(counts.percent_text.as_deref(), Some("65%"));
    assert_eq!(counts.transferred_text.as_deref(), Some("13 / 20 paquetes"));
    assert_eq!(counts.remaining_text.as_deref(), Some("faltan 7"));
    assert!(!counts.is_finished);
    assert!(counts.cli_bar_line.contains("65%"));
}

#[test]
fn strips_ansi_cursor_control_and_splits_carriage_return_frames() {
    let raw = "\u{001B}[?2026h\u{001B}[34m⠋\u{001B}[0m\u{001B}[K\r\u{001B}[34m⠲\u{001B}[0m Bottle c-ares (1.34.9) Downloading 41.0KB/312.6KB\u{001B}[K\u{001B}[1F\u{001B}[?2026l";
    let stripped = ProgressParser::strip_terminal_sequences(raw);
    assert!(!stripped.contains('\u{001B}'));
    assert!(!stripped.contains("[?2026h"));
    assert!(!stripped.contains("[1F"));

    let segments = ProgressParser::split_segments(raw);
    assert_eq!(
        segments,
        vec!["⠲ Bottle c-ares (1.34.9) Downloading 41.0KB/312.6KB".to_owned()]
    );
}

#[test]
fn distinguishes_non_error_stderr_progress_from_real_errors() {
    assert!(ProgressParser::is_non_error_stderr(
        "npm http fetch GET 200 https://registry.npmjs.org/typescript/-/typescript-5.6.2.tgz 300ms"
    ));
    assert!(ProgressParser::is_non_error_stderr(
        "  % Total    % Received % Xferd  Average Speed"
    ));
    assert!(ProgressParser::is_non_error_stderr("##O#-#"));
    assert!(ProgressParser::is_non_error_stderr(
        "########################################## 72.1%"
    ));
    assert!(!ProgressParser::is_non_error_stderr(
        "npm error code EACCES"
    ));
    assert!(!ProgressParser::is_non_error_stderr(
        "Error: Formula not found"
    ));
}

#[test]
fn runs_command_with_allocated_pty() {
    let result = ProcessCommandRunner::new(false).collect(
        &PlannedCommand::new(vec!["/bin/echo".into(), "pty-ok".into()], "pty echo").with_pty(true),
    );
    assert_eq!(result.exit_code, Some(0));
    assert_eq!(result.failure, None);
    assert!(result.stdout.contains("pty-ok"));
}

#[test]
fn rejects_leading_slash_and_relative_path_entries() {
    assert!(!PackageName::is_valid("/etc/passwd"));
    let merged = BinaryLocator::merged_search_paths(".:./bin:/usr/bin", "/Users/example");
    assert!(!merged.contains(&".".to_owned()));
    assert!(!merged.contains(&"./bin".to_owned()));
    assert_eq!(merged.first().map(String::as_str), Some("/usr/bin"));
    let isolated = CommandDefaults::isolated_directory().expect("directorio aislado");
    assert_ne!(isolated, "/private/tmp");
    let mode = std::fs::metadata(isolated)
        .expect("isolated directory")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700);
}

#[test]
fn release_parses_valid_sha256_digest_and_ignores_malformed_one() {
    let digest = "a".repeat(64);
    let with_digest = format!(
        "{{\"tag_name\":\"v0.4.0\",\"prerelease\":false,\"assets\":[\
         {{\"name\":\"Curlbrew-0.4.0.zip\",\"digest\":\"sha256:{digest}\",\
         \"browser_download_url\":\"https://github.com/Izzy2024/curl-brew/releases/download/v0.4.0/Curlbrew-0.4.0.zip\"}}]}}"
    );
    let release = AppUpdateFeed::release(with_digest.as_bytes(), "0.3.0")
        .expect("valid release")
        .expect("newer release");
    assert_eq!(release.sha256, digest);

    // Un digest mal formado es tan inútil como no tener ninguno: la release se rechaza.
    let bad_digest = concat!(
        r#"{"tag_name":"v0.4.0","prerelease":false,"assets":["#,
        r#"{"name":"Curlbrew-0.4.0.zip","digest":"sha256:not-hex","#,
        r#""browser_download_url":"https://github.com/Izzy2024/curl-brew/releases/download/v0.4.0/Curlbrew-0.4.0.zip"}]}"#,
    );
    assert_eq!(
        AppUpdateFeed::release(bad_digest.as_bytes(), "0.3.0"),
        Err(AppUpdateFailure::NoDigest("0.4.0".to_owned()))
    );

    // Y una release sin digest tampoco se ofrece.
    let no_digest = concat!(
        r#"{"tag_name":"v0.4.0","prerelease":false,"assets":["#,
        r#"{"name":"Curlbrew-0.4.0.zip","#,
        r#""browser_download_url":"https://github.com/Izzy2024/curl-brew/releases/download/v0.4.0/Curlbrew-0.4.0.zip"}]}"#,
    );
    assert_eq!(
        AppUpdateFeed::release(no_digest.as_bytes(), "0.3.0"),
        Err(AppUpdateFailure::NoDigest("0.4.0".to_owned()))
    );
}

#[test]
fn cancel_before_launch_skips_execution() {
    let directory = tempfile::tempdir().expect("tempdir");
    let marker = directory.path().join("marker");
    let touch = format!("{}", marker.to_string_lossy());
    let cancel = CancelToken::new();
    cancel.cancel();
    let result = ProcessCommandRunner::new(false).collect_with_cancel(
        &PlannedCommand::new(vec!["/usr/bin/touch".into(), touch], "touch"),
        &cancel,
    );
    assert_eq!(result.failure.as_deref(), Some("cancelado"));
    assert_eq!(result.exit_code, None);
    assert!(!marker.exists());
}

#[test]
fn cancel_during_started_event_fails_before_spawn() {
    let directory = tempfile::tempdir().expect("tempdir");
    let marker = directory.path().join("marker");
    let touch = format!("{}", marker.to_string_lossy());
    let cancel = CancelToken::new();
    let runner = ProcessCommandRunner::new(false);
    let command = PlannedCommand::new(vec!["/usr/bin/touch".into(), touch], "touch");
    let mut failure = None;
    let mut finished = false;
    runner.run_streaming(&command, &cancel, &mut |event| match event {
        OperationEvent::Started => cancel.cancel(),
        OperationEvent::Failed(message) => failure = Some(message),
        OperationEvent::Finished(_) => finished = true,
        OperationEvent::Stdout(_) | OperationEvent::Stderr(_) => {}
    });
    assert_eq!(failure.as_deref(), Some("cancelado"));
    assert!(!finished);
    assert!(!marker.exists());
}

fn kill_expectations(result: &curlbrew_core::CommandResult, elapsed: Duration) {
    // SIGTERM shows up as a negative exit code; the run must end promptly either way.
    assert!(elapsed < Duration::from_secs(10), "cancel took {elapsed:?}");
    assert_ne!(result.exit_code, Some(0));
}

#[test]
fn cancel_kills_long_running_process_quickly() {
    let cancel = CancelToken::new();
    let runner = ProcessCommandRunner::new(false);
    let command = PlannedCommand::new(vec!["/bin/sleep".into(), "30".into()], "sleep");
    let thread_cancel = cancel.clone();
    let started = Instant::now();
    let handle = std::thread::spawn(move || runner.collect_with_cancel(&command, &thread_cancel));
    std::thread::sleep(Duration::from_millis(200));
    cancel.cancel();
    let result = handle.join().expect("runner thread panicked");
    kill_expectations(&result, started.elapsed());
}

#[test]
fn cancel_kills_process_with_allocated_pty() {
    let cancel = CancelToken::new();
    let runner = ProcessCommandRunner::new(false);
    let command =
        PlannedCommand::new(vec!["/bin/sleep".into(), "30".into()], "sleep").with_pty(true);
    let thread_cancel = cancel.clone();
    let started = Instant::now();
    let handle = std::thread::spawn(move || runner.collect_with_cancel(&command, &thread_cancel));
    std::thread::sleep(Duration::from_millis(200));
    cancel.cancel();
    let result = handle.join().expect("runner thread panicked");
    kill_expectations(&result, started.elapsed());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// `PackageName::is_valid` never accepts strings that start with `-`, `.` or `/`, nor
    /// strings containing `..`, `//` or spaces.
    #[test]
    fn package_names_never_accept_dangerous_inputs(
        name in proptest::string::string_regex(r"[-./ @aA9_]{1,12}").unwrap()
    ) {
        let dangerous = name.starts_with('-')
            || name.starts_with('.')
            || name.starts_with('/')
            || name.contains("..")
            || name.contains("//")
            || name.contains(' ');
        if dangerous {
            prop_assert!(!PackageName::is_valid(&name));
        }
    }

    /// `VersionText::compare` is reflexive and antisymmetric, and numeric chunks
    /// compare numerically (`1.10.0` > `1.9.2`).
    #[test]
    fn version_compare_is_consistent_and_numeric(
        a in 0u64..1_000, b in 0u64..1_000, c in 0u64..1_000,
        d in 0u64..1_000, e in 0u64..1_000, f in 0u64..1_000,
        junk in proptest::string::string_regex(r"[0-9._A-Za-z]{1,10}").unwrap()
    ) {
        let left = format!("{a}.{b}.{c}");
        let right = format!("{d}.{e}.{f}");
        prop_assert_eq!(VersionText::compare(&left, &left), Ordering::Equal);
        prop_assert_eq!(VersionText::compare(&left, &right), (a, b, c).cmp(&(d, e, f)));
        prop_assert_eq!(
            VersionText::compare(&right, &left),
            VersionText::compare(&left, &right).reverse()
        );
        prop_assert_eq!(VersionText::compare(&junk, &junk), Ordering::Equal);
        prop_assert_eq!(
            VersionText::compare(&junk, &left),
            VersionText::compare(&left, &junk).reverse()
        );
    }

    /// `PlannedCommand::display` never leaves arguments with spaces, quotes or empty
    /// arguments unquoted.
    #[test]
    fn display_quotes_arguments_with_spaces_or_empty(
        args in proptest::collection::vec(
            proptest::string::string_regex(r#"[a z"'\\-]{0,8}"#).unwrap(),
            0..5
        )
    ) {
        let command = PlannedCommand::new(args.clone(), "summary");
        let display = command.display();
        for arg in &args {
            let needs_quotes = arg.is_empty()
                || arg.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'');
            if needs_quotes {
                let escaped = arg.replace('\\', "\\\\").replace('"', "\\\"");
                prop_assert!(
                    display.contains(&format!("\"{escaped}\"")),
                    "{arg:?} left unquoted in {display:?}"
                );
            }
        }
    }
}
