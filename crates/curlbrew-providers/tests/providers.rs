//! Ports of `Tests/CellarProvidersTests/` (18 tests) plus a catalog status test.
//!
//! Fixtures are read from the Swift tree with `CARGO_MANIFEST_DIR`, mirroring the `#filePath`
//! approach of `LiveFormatTests.swift`.

use curlbrew_core::{
    BinaryLocator, CancelToken, CommandDefaults, CommandResult, CommandRunning, InstalledPackage,
    OperationEvent, PackageKind, PackageProvider, PackageRef, PlannedCommand, ProviderAvailability,
    ProviderFailure, ProviderId, ProcessCommandRunner, Script, ScriptedRunner, StaticLocator,
};
use curlbrew_providers::{
    AllowlistedShellRunner, AptProvider, BunProvider, CargoProvider, CommandText, CurlCatalog,
    CurlPresence, DependencyJSON, DnfProvider, FlatpakProvider, HomebrewJSON, HomebrewList,
    HomebrewProvider, JSUpgrades, NpmProvider, PacmanProvider, ProviderCatalog, RegistrySearch,
    default_shell,
};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

/// Clonable [`ScriptedRunner`] handle so a provider can own the runner and the test can still read
/// the commands that ran.
#[derive(Clone, Default)]
struct SharedRunner(Arc<ScriptedRunner>);

impl SharedRunner {
    fn new() -> Self {
        Self::default()
    }

    fn set<S: AsRef<str>>(&self, argv: &[S], script: Script) {
        self.0.set(argv, script);
    }

    fn ran(&self) -> Vec<Vec<String>> {
        self.0.ran()
    }
}

impl CommandRunning for SharedRunner {
    fn run_streaming(
        &self,
        command: &PlannedCommand,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        self.0.run_streaming(command, cancel, on_event);
    }
}

fn locator(pairs: &[(&str, &str)]) -> StaticLocator {
    StaticLocator::new(
        pairs
            .iter()
            .map(|(name, path)| ((*name).to_owned(), (*path).to_owned()))
            .collect(),
    )
}

fn names(packages: &[InstalledPackage]) -> Vec<&str> {
    packages
        .iter()
        .map(|package| package.name.as_str())
        .collect()
}

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../Tests/Fixtures")
        .join(name);
    std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("no se pudo leer {}: {error}", path.display()))
}

fn argv_strings(argv: &[String]) -> Vec<String> {
    argv.to_vec()
}

#[test]
fn lists_formulae_and_casks_without_a_shell() {
    let runner = SharedRunner::new();
    runner.set(&["brew", "--version"], Script::ok("Homebrew 7.0.12\n"));
    runner.set(
        &["brew", "list", "--formula", "--versions"],
        Script::ok("wget 1.25.0\nllvm 18.1.8 17.0.6\n==> Formulae\n"),
    );
    runner.set(
        &["brew", "list", "--cask", "--versions"],
        Script::ok("firefox 120.0\n"),
    );
    let provider = HomebrewProvider::new(
        locator(&[("brew", "/opt/homebrew/bin/brew")]),
        runner.clone(),
    );

    assert_eq!(
        provider.availability(),
        ProviderAvailability::Available {
            version: "Homebrew 7.0.12".to_owned(),
            binary: "/opt/homebrew/bin/brew".to_owned(),
        }
    );

    let packages = provider.installed().expect("fórmulas y casks");
    assert_eq!(names(&packages), ["wget", "llvm", "firefox"]);
    assert_eq!(packages[1].version, "18.1.8, 17.0.6");
    assert_eq!(packages[2].kind, PackageKind::Cask);

    let install = provider
        .plan_install(&PackageRef::new("wget", PackageKind::Formula))
        .expect("plan de instalación");
    assert_eq!(
        install.argv,
        [
            "/opt/homebrew/bin/brew",
            "install",
            "--formula",
            "--",
            "wget"
        ]
    );
    assert_eq!(
        install.working_directory.as_deref(),
        CommandDefaults::isolated_directory()
    );
    assert!(
        provider
            .plan_install(&PackageRef::new("--force", PackageKind::Formula))
            .is_none()
    );

    let batch = provider.plan_upgrade_commands(&[
        InstalledPackage::new(
            "wget",
            "1.21.4",
            ProviderId::homebrew(),
            PackageKind::Formula,
        ),
        InstalledPackage::new("firefox", "120", ProviderId::homebrew(), PackageKind::Cask),
    ]);
    assert_eq!(
        batch
            .iter()
            .map(|command| argv_strings(&command.argv))
            .collect::<Vec<_>>(),
        vec![
            vec![
                "/opt/homebrew/bin/brew".to_owned(),
                "upgrade".to_owned(),
                "--cask".to_owned(),
                "--".to_owned(),
                "firefox".to_owned(),
            ],
            vec![
                "/opt/homebrew/bin/brew".to_owned(),
                "upgrade".to_owned(),
                "--formula".to_owned(),
                "--".to_owned(),
                "wget".to_owned(),
            ],
        ]
    );
    assert!(!runner.ran().iter().any(|argv| {
        argv.first()
            .is_some_and(|first| first == "/bin/zsh" || first == "zsh")
    }));
}

#[test]
fn parses_outdated_json() {
    let json = r#"{"formulae":[{"name":"wget","installed_versions":["1.21.4"],"current_version":"1.25.0","pinned":false}],
     "casks":[{"name":"firefox","installed_versions":["120"],"current_version":"121"}]}"#;
    let upgrades = HomebrewJSON::upgrades(json).expect("outdated");
    assert_eq!(
        upgrades
            .iter()
            .map(|upgrade| upgrade.name.as_str())
            .collect::<Vec<_>>(),
        ["wget", "firefox"]
    );
    assert_eq!(upgrades[0].available_version, "1.25.0");
    assert_eq!(upgrades[0].installed_version, "1.21.4");
    assert_eq!(upgrades[1].kind, PackageKind::Cask);
}

#[test]
fn info_json_reads_description() {
    let json = r#"{"formulae":[{"name":"wget","desc":"Internet file retriever","homepage":"https://www.gnu.org/software/wget/","pinned":false,"dependencies":["libidn2"]}],"casks":[]}"#;
    let details = HomebrewJSON::details(json, PackageKind::Formula).expect("info");
    assert_eq!(details.summary, "Internet file retriever");
    assert_eq!(details.dependencies, ["libidn2"]);
    assert_eq!(
        details.homepage.as_deref(),
        Some("https://www.gnu.org/software/wget/")
    );
    assert!(!details.pinned);
}

#[test]
fn npm_and_pnpm_parse_global_json() {
    let npm = r#"{"name":"lib","dependencies":{"left-pad":{"version":"1.3.0"},"corepack":{"version":"0.36.0"}}}"#;
    let npm_packages = DependencyJSON::packages(npm, &ProviderId::npm()).expect("npm ls");
    assert_eq!(names(&npm_packages), ["corepack", "left-pad"]);
    assert_eq!(
        npm_packages
            .iter()
            .find(|package| package.name == "left-pad")
            .map(|package| package.version.as_str()),
        Some("1.3.0")
    );

    let pnpm = r#"[{"path":"/Users/example/Library/pnpm/global/v11","dependencies":{"typescript":{"version":"5.6.2"}}}]"#;
    let pnpm_packages = DependencyJSON::packages(pnpm, &ProviderId::pnpm()).expect("pnpm list");
    assert_eq!(names(&pnpm_packages), ["typescript"]);
    assert_eq!(
        pnpm_packages[0].location.as_deref(),
        Some("/Users/example/Library/pnpm/global/v11/node_modules/typescript")
    );
}

#[test]
fn outdated_object_and_array() {
    let npm = r#"{"left-pad":{"current":"1.0.0","wanted":"1.0.1","latest":"1.0.2"}}"#;
    let upgrades = JSUpgrades::parse(npm, &ProviderId::npm()).expect("npm outdated");
    assert_eq!(upgrades.len(), 1);
    assert_eq!(upgrades[0].available_version, "1.0.2");
    assert!(
        JSUpgrades::parse("{}", &ProviderId::pnpm())
            .expect("pnpm outdated")
            .is_empty()
    );
    let array = r#"[{"packageName":"typescript","current":"5.0.0","latest":"5.6.2"}]"#;
    assert_eq!(
        JSUpgrades::parse(array, &ProviderId::pnpm())
            .expect("pnpm outdated array")
            .iter()
            .map(|upgrade| upgrade.name.as_str())
            .collect::<Vec<_>>(),
        ["typescript"]
    );
}

#[test]
fn registry_search_parser() {
    let json = r#"{"objects":[{"package":{"name":"left-pad","version":"1.3.0","description":"Pad a string"}}]}"#;
    let results = RegistrySearch::parse(json, &ProviderId::npm(), PackageKind::GlobalPackage)
        .expect("registro npm");
    assert_eq!(
        results
            .iter()
            .map(|package| package.name.as_str())
            .collect::<Vec<_>>(),
        ["left-pad"]
    );
    assert_eq!(results[0].summary, "Pad a string");
    assert_eq!(results[0].version, "1.3.0");
}

#[test]
fn npm_plan_uses_global_flag_and_rejects_flags_as_names() {
    let runner = SharedRunner::new();
    runner.set(&["npm", "--version"], Script::ok("11.19.1\n"));
    let provider = NpmProvider::new(locator(&[("npm", "/opt/homebrew/bin/npm")]), runner);

    let plan = provider
        .plan_install(&PackageRef::new("@scope/pkg", PackageKind::GlobalPackage))
        .expect("npm install");
    assert_eq!(
        plan.argv,
        [
            "/opt/homebrew/bin/npm",
            "install",
            "--global",
            "--",
            "@scope/pkg"
        ]
    );
    assert!(
        provider
            .plan_uninstall(&InstalledPackage::new(
                "--save",
                "1",
                ProviderId::npm(),
                PackageKind::GlobalPackage,
            ))
            .is_none()
    );

    let upgrade = provider
        .plan_upgrade(Some(&InstalledPackage::new(
            "@github/copilot",
            "1.0.85",
            ProviderId::npm(),
            PackageKind::GlobalPackage,
        )))
        .expect("npm install @latest");
    assert_eq!(
        upgrade.argv,
        [
            "/opt/homebrew/bin/npm",
            "install",
            "--global",
            "--",
            "@github/copilot@latest"
        ]
    );

    let all = provider
        .plan_upgrade_list(&[
            InstalledPackage::new(
                "left-pad",
                "1.0.0",
                ProviderId::npm(),
                PackageKind::GlobalPackage,
            ),
            InstalledPackage::new(
                "@github/copilot",
                "1.0.85",
                ProviderId::npm(),
                PackageKind::GlobalPackage,
            ),
        ])
        .expect("npm install varios");
    assert_eq!(
        all.argv,
        [
            "/opt/homebrew/bin/npm",
            "install",
            "--global",
            "--",
            "@github/copilot@latest",
            "left-pad@latest"
        ]
    );

    let each = provider.plan_upgrade_commands(&[
        InstalledPackage::new(
            "left-pad",
            "1.0.0",
            ProviderId::npm(),
            PackageKind::GlobalPackage,
        ),
        InstalledPackage::new(
            "@github/copilot",
            "1.0.85",
            ProviderId::npm(),
            PackageKind::GlobalPackage,
        ),
    ]);
    assert_eq!(
        each.iter()
            .map(|command| argv_strings(&command.argv))
            .collect::<Vec<_>>(),
        vec![
            vec![
                "/opt/homebrew/bin/npm".to_owned(),
                "install".to_owned(),
                "--global".to_owned(),
                "--".to_owned(),
                "@github/copilot@latest".to_owned(),
            ],
            vec![
                "/opt/homebrew/bin/npm".to_owned(),
                "install".to_owned(),
                "--global".to_owned(),
                "--".to_owned(),
                "left-pad@latest".to_owned(),
            ],
        ]
    );

    assert!(provider.plan_upgrade(None).is_none());
    assert!(provider.plan_upgrade_list(&[]).is_none());
    assert!(
        provider
            .plan_upgrade(Some(&InstalledPackage::new(
                "--force",
                "1",
                ProviderId::npm(),
                PackageKind::GlobalPackage,
            )))
            .is_none()
    );

    assert_eq!(
        provider.availability(),
        ProviderAvailability::Available {
            version: "11.19.1".to_owned(),
            binary: "/opt/homebrew/bin/npm".to_owned(),
        }
    );
}

#[test]
fn bun_reads_only_its_global_manifest() {
    let root = tempfile::tempdir().expect("directorio temporal");
    let package_dir = root.path().join("node_modules/prettier");
    std::fs::create_dir_all(&package_dir).expect("node_modules/prettier");
    std::fs::write(
        root.path().join("package.json"),
        r#"{"dependencies":{"prettier":"^3.0.0"}}"#,
    )
    .expect("package.json global");
    std::fs::write(
        package_dir.join("package.json"),
        r#"{"name":"prettier","version":"3.3.3","description":"formatter"}"#,
    )
    .expect("package.json de prettier");

    let provider = BunProvider::with_global_root(
        locator(&[("bun", "/Users/example/.bun/bin/bun")]),
        SharedRunner::new(),
        root.path(),
    );
    let packages = provider.installed().expect("manifiesto global de bun");
    assert_eq!(names(&packages), ["prettier"]);
    assert_eq!(packages[0].version, "3.3.3");

    let details = provider.details(&packages[0]).expect("ficha de prettier");
    assert_eq!(details.summary, "formatter");

    assert_eq!(
        provider
            .plan_install(&PackageRef::new("prettier", PackageKind::GlobalPackage))
            .expect("bun add")
            .argv,
        [
            "/Users/example/.bun/bin/bun",
            "add",
            "--global",
            "--",
            "prettier"
        ]
    );
    assert!(
        provider
            .upgrades()
            .expect("bun no ejecuta outdated")
            .is_empty()
    );
}

#[test]
fn catalog_rejects_tampered_commands_and_allows_official_ones() {
    let official = CurlCatalog::entries()
        .into_iter()
        .find(|entry| entry.id == "nvm")
        .expect("nvm en el catálogo");
    let plan = CurlCatalog::plan(&official).expect("plan oficial de nvm");
    // El intérprete depende del SO: `zsh` en macOS, `bash`/`sh` en Linux.
    assert_eq!(
        plan.argv,
        [default_shell(), "-lc", official.command.as_str()]
    );

    let mut tampered = official.clone();
    tampered.command.push_str("; rm -rf /");
    assert!(CurlCatalog::plan(&tampered).is_none());

    let runner = SharedRunner::new();
    let shell = AllowlistedShellRunner::new(CurlCatalog::commands(), runner.clone());
    let rejected = shell.collect(&PlannedCommand::new(
        vec![
            default_shell().to_owned(),
            "-lc".to_owned(),
            "echo pwn".to_owned(),
        ],
        "no",
    ));
    assert_eq!(
        rejected.failure,
        Some(AllowlistedShellRunner::<SharedRunner>::REJECTED.to_owned())
    );
    assert!(runner.ran().is_empty());

    let _ = shell.collect(&plan);
    assert_eq!(runner.ran(), vec![plan.argv.clone()]);
}

#[test]
fn every_installer_command_is_a_single_curl_line() {
    let entries = CurlCatalog::entries();
    let mut ids: Vec<&str> = entries.iter().map(|entry| entry.id.as_str()).collect();
    ids.sort_unstable();
    let unique = ids.len();
    ids.dedup();
    assert_eq!(unique, ids.len(), "ids de instalador repetidos");

    for entry in &entries {
        assert!(entry.command.contains("curl"), "{} no usa curl", entry.id);
        assert!(
            !entry.command.contains('\n'),
            "{} tiene saltos de línea",
            entry.id
        );
        assert!(
            !entry.command.contains('\r'),
            "{} tiene retornos de carro",
            entry.id
        );
        assert!(
            entry.binary.is_some() || entry.home_relative_file.is_some(),
            "{} no tiene sonda",
            entry.id
        );
        assert!(
            CurlCatalog::plan(entry).is_some(),
            "{} no planifica",
            entry.id
        );
    }

    assert_eq!(
        entries
            .iter()
            .find(|entry| entry.id == "nvm")
            .map(|entry| entry.command.as_str()),
        Some("curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.41.0/install.sh | bash")
    );
}

#[test]
fn curl_catalog_includes_starship_mise_and_zed() {
    let entries = CurlCatalog::entries();
    let ids: Vec<&str> = entries.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(
        &ids[ids.len() - 3..],
        ["starship", "mise", "zed"],
        "los tres instaladores nuevos van al final sin alterar el orden existente"
    );

    let starship = entries
        .iter()
        .find(|entry| entry.id == "starship")
        .expect("starship en el catálogo");
    assert_eq!(starship.command, "curl -sS https://starship.rs/install.sh | sh");
    assert_eq!(starship.name, "Starship");
    assert_eq!(starship.docs_url, "https://starship.rs/guide/");
    assert_eq!(starship.binary.as_deref(), Some("starship"));
    assert!(CurlCatalog::plan(starship).is_some());

    let mise = entries
        .iter()
        .find(|entry| entry.id == "mise")
        .expect("mise en el catálogo");
    assert_eq!(mise.command, "curl https://mise.run | sh");
    assert_eq!(mise.name, "mise");
    assert_eq!(mise.docs_url, "https://mise.jdx.dev/getting-started.html");
    assert_eq!(mise.binary.as_deref(), Some("mise"));
    assert_eq!(mise.probe_paths, ["~/.local/bin/mise"]);
    assert!(CurlCatalog::plan(mise).is_some());

    let zed = entries
        .iter()
        .find(|entry| entry.id == "zed")
        .expect("zed en el catálogo");
    assert_eq!(zed.command, "curl -f https://zed.dev/install.sh | sh");
    assert_eq!(zed.name, "Zed");
    assert_eq!(zed.docs_url, "https://zed.dev/docs/installation");
    assert_eq!(zed.binary.as_deref(), Some("zed"));
    assert_eq!(
        zed.probe_paths,
        [
            "/Applications/Zed.app/Contents/MacOS/zed",
            "~/Applications/Zed.app/Contents/MacOS/zed"
        ]
    );
    assert!(CurlCatalog::plan(zed).is_some());

    let commands = CurlCatalog::commands();
    for command in [&starship.command, &mise.command, &zed.command] {
        assert!(commands.contains(command));
    }
}

#[test]
fn magpie_stays_on_its_official_install_and_uninstall_lines() {
    let magpie = CurlCatalog::entries()
        .into_iter()
        .find(|entry| entry.id == "magpie")
        .expect("magpie en el catálogo");
    assert_eq!(
        magpie.command,
        "curl -fsSL https://usemagpie.ai/install.sh | sh"
    );
    let uninstall = magpie
        .uninstall_command
        .clone()
        .expect("desinstalador de magpie");
    assert_eq!(
        uninstall,
        "curl -fsSL https://usemagpie.ai/install.sh | sh -s -- --uninstall"
    );

    let install = CurlCatalog::plan(&magpie).expect("instalación oficial");
    let remove = CurlCatalog::plan_uninstall(&magpie).expect("desinstalación oficial");
    assert_eq!(
        install.argv,
        [default_shell(), "-lc", magpie.command.as_str()]
    );
    assert_eq!(remove.argv, [default_shell(), "-lc", uninstall.as_str()]);
    let commands = CurlCatalog::commands();
    assert!(commands.contains(&magpie.command));
    assert!(commands.contains(&uninstall));

    let mut tampered = magpie.clone();
    tampered.uninstall_command = Some(format!("{uninstall}; rm -rf /"));
    assert!(CurlCatalog::plan_uninstall(&tampered).is_none());

    let home = "/Users/example";
    assert_eq!(
        CurlCatalog::expand_home("~/Applications/magpie.app/Contents/MacOS/magpie", home),
        "/Users/example/Applications/magpie.app/Contents/MacOS/magpie"
    );
    let paths = [
        "/Applications/magpie.app/Contents/MacOS/magpie".to_owned(),
        "~/.local/bin/magpie".to_owned(),
    ];
    let found = CurlCatalog::first_executable(&paths, home, |path| {
        path == "/Users/example/.local/bin/magpie"
    });
    assert_eq!(found.as_deref(), Some("/Users/example/.local/bin/magpie"));

    let root = tempfile::tempdir().expect("directorio temporal");
    let contents = root.path().join("magpie.app/Contents");
    std::fs::create_dir_all(contents.join("MacOS")).expect("Contents/MacOS");
    std::fs::write(
        contents.join("Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict><key>CFBundleShortVersionString</key><string>9.9.9</string></dict></plist>
"#,
    )
    .expect("Info.plist");
    let executable = contents.join("MacOS/magpie");
    std::fs::write(&executable, "").expect("ejecutable de magpie");
    assert_eq!(
        CurlCatalog::bundle_version(&executable.to_string_lossy()),
        Some("9.9.9".to_owned())
    );
}

#[test]
fn homebrew_list_accepts_real_formula_output() {
    let text = fixture("brew-list-formula.txt");
    let packages = HomebrewList::parse(&text, PackageKind::Formula);

    let lines = text.lines().filter(|line| !line.trim().is_empty()).count();
    assert_eq!(packages.len(), lines);
    assert_eq!(packages.len(), 30);
    assert!(
        packages
            .iter()
            .all(|package| package.kind == PackageKind::Formula
                && package.provider == ProviderId::homebrew())
    );
    assert!(
        !packages
            .iter()
            .any(|package| package.version == "desconocida")
    );

    assert_eq!(
        packages.first().map(|package| package.name.as_str()),
        Some("acli")
    );
    assert_eq!(
        packages.first().map(|package| package.version.as_str()),
        Some("1.3.19-stable")
    );

    let by_name: HashMap<&str, &str> = packages
        .iter()
        .map(|package| (package.name.as_str(), package.version.as_str()))
        .collect();
    assert_eq!(by_name.get("ca-certificates").copied(), Some("2026-11-05"));
    assert_eq!(by_name.get("cocoapods").copied(), Some("1.17.0_1"));
    assert_eq!(by_name.get("icu4c@78").copied(), Some("78.3_1"));
    assert_eq!(by_name.get("icu4c@79").copied(), Some("79.1"));
    assert_eq!(by_name.get("hdrhistogram_c").copied(), Some("0.12.1"));
    assert_eq!(by_name.get("c-ares").copied(), Some("1.34.9"));
}

#[test]
fn homebrew_upgrades_accept_real_outdated_json() {
    let data = fixture("brew-outdated.json");
    let upgrades = HomebrewJSON::upgrades(&data).expect("outdated real");
    assert!(upgrades.is_empty());

    let root: serde_json::Value = serde_json::from_str(&data).expect("JSON real");
    assert!(root["formulae"].is_array());
    assert!(root["casks"].is_array());
}

#[test]
fn npm_list_accepts_real_global_json() {
    let data = fixture("npm-ls-global.json");
    let packages = DependencyJSON::packages(&data, &ProviderId::npm()).expect("npm ls real");

    assert_eq!(packages.len(), 20);
    assert!(
        packages
            .iter()
            .all(|package| package.kind == PackageKind::GlobalPackage
                && package.provider == ProviderId::npm())
    );
    assert!(
        !packages
            .iter()
            .any(|package| package.version == "desconocida")
    );

    let mut sorted = names(&packages);
    sorted.sort_by(|left, right| {
        left.to_lowercase()
            .cmp(&right.to_lowercase())
            .then_with(|| left.cmp(right))
    });
    assert_eq!(names(&packages), sorted);

    let by_name: HashMap<&str, &str> = packages
        .iter()
        .map(|package| (package.name.as_str(), package.version.as_str()))
        .collect();
    assert_eq!(
        by_name.get("@anthropic-ai/claude-code").copied(),
        Some("2.1.273")
    );
    assert_eq!(by_name.get("@deepseek-ai/dsh").copied(), Some("0.2.1-rc.5"));
    assert_eq!(
        by_name.get("@earendil-works/pi-coding-agent").copied(),
        Some("0.99.2")
    );
}

#[test]
fn pnpm_list_accepts_real_global_json() {
    let data = fixture("pnpm-list-global.json");
    let packages = DependencyJSON::packages(&data, &ProviderId::pnpm()).expect("pnpm list real");
    assert!(packages.is_empty());

    let root: serde_json::Value = serde_json::from_str(&data).expect("JSON real");
    let entries = root.as_array().expect("arreglo de pnpm");
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0]["path"].as_str(),
        Some("/Users/admin/Library/pnpm/global/v11")
    );
    assert_eq!(
        entries[0]["dependencies"]
            .as_object()
            .map(serde_json::Map::len),
        Some(0)
    );
}

#[test]
fn pnpm_upgrades_accept_real_outdated_json() {
    let data = fixture("pnpm-outdated.json");
    let upgrades = JSUpgrades::parse(&data, &ProviderId::pnpm()).expect("pnpm outdated real");
    assert!(upgrades.is_empty());
}

#[test]
fn homebrew_cask_failure_is_reported_and_not_swallowed() {
    let formulae_text = fixture("brew-list-formula.txt");
    let stderr = fixture("brew-list-cask.stderr.txt");
    assert!(stderr.contains("untrusted tap"));

    let runner = SharedRunner::new();
    runner.set(
        &["brew", "list", "--formula", "--versions"],
        Script::ok(formulae_text.clone()),
    );
    runner.set(
        &["brew", "list", "--cask", "--versions"],
        Script::default().with_stderr(stderr).with_exit_code(1),
    );
    let provider = HomebrewProvider::new(locator(&[("brew", "/opt/homebrew/bin/brew")]), runner);

    let expected = HomebrewList::parse(&formulae_text, PackageKind::Formula);
    assert_eq!(expected.len(), 30);

    let failure: ProviderFailure = provider
        .installed()
        .expect_err("la lista de casks debía fallar");
    assert_eq!(failure.provider, ProviderId::homebrew());
    assert!(
        failure.message.contains("untrusted tap"),
        "mensaje: {}",
        failure.message
    );
    assert!(!failure.partial.is_empty());
    assert_eq!(names(&failure.partial), names(&expected));
    assert!(
        failure
            .partial
            .iter()
            .all(|package| package.kind == PackageKind::Formula
                && package.provider == ProviderId::homebrew())
    );
}

#[test]
fn failure_message_removes_ansi_color_codes() {
    let stderr = fixture("brew-list-cask.stderr.txt");
    assert!(stderr.contains("\u{1b}[31m"));

    let result = CommandResult {
        stdout: String::new(),
        stderr,
        exit_code: Some(1),
        failure: None,
    };
    let message = CommandText::failure_message(&result);

    assert!(!message.contains('\u{1b}'));
    assert!(!message.contains("[31m"));
    assert!(message.contains("Refusing to load cask"));
    assert!(message.contains("untrusted tap"));
    // Not truncated to the first line: the `brew trust` hint survives.
    assert!(message.contains("brew trust"));
}

#[test]
fn status_probes_paths_files_and_binaries() {
    let root = tempfile::tempdir().expect("directorio temporal");
    let home = root.path().to_string_lossy().into_owned();
    let nvm_init = root.path().join(".nvm/nvm.sh");
    std::fs::create_dir_all(nvm_init.parent().expect("directorio de nvm")).expect("~/.nvm");
    std::fs::write(&nvm_init, "").expect("nvm.sh");

    let runner = SharedRunner::new();
    runner.set(
        &["/opt/homebrew/bin/uv", "--version"],
        Script::ok("uv 0.4.0\nsegunda línea\n"),
    );
    runner.set(
        &["/opt/homebrew/bin/deno", "--version"],
        Script::default().with_stderr("deno roto").with_exit_code(1),
    );
    let locator = locator(&[
        ("uv", "/opt/homebrew/bin/uv"),
        ("deno", "/opt/homebrew/bin/deno"),
    ]);

    let statuses = CurlCatalog::status(&locator, &runner, &home);
    assert_eq!(statuses.len(), CurlCatalog::entries().len());

    let nvm = statuses
        .iter()
        .find(|status| status.id() == "nvm")
        .expect("nvm en el estado");
    assert_eq!(
        nvm.presence,
        CurlPresence::Installed {
            path: nvm_init.to_string_lossy().into_owned(),
            version: None,
        }
    );

    let uv = statuses
        .iter()
        .find(|status| status.id() == "uv")
        .expect("uv en el estado");
    assert_eq!(
        uv.presence,
        CurlPresence::Installed {
            path: "/opt/homebrew/bin/uv".to_owned(),
            version: Some("uv 0.4.0".to_owned()),
        }
    );

    let deno = statuses
        .iter()
        .find(|status| status.id() == "deno")
        .expect("deno en el estado");
    assert_eq!(
        deno.presence,
        CurlPresence::Installed {
            path: "/opt/homebrew/bin/deno".to_owned(),
            version: None,
        }
    );

    assert!(
        statuses
            .iter()
            .any(|status| status.presence == CurlPresence::Missing)
    );
}

#[test]
fn availability_reports_missing_and_failed_binaries() {
    use curlbrew_providers::ProviderProbe;
    use std::collections::BTreeMap;

    let runner = SharedRunner::new();
    assert_eq!(
        ProviderProbe::availability("brew", &locator(&[]), &runner, BTreeMap::new()),
        ProviderAvailability::Missing {
            expected_binary: "brew".to_owned(),
        }
    );

    runner.set(
        &["/opt/homebrew/bin/brew", "--version"],
        Script::default().with_failure("brew roto"),
    );
    assert_eq!(
        ProviderProbe::availability(
            "brew",
            &locator(&[("brew", "/opt/homebrew/bin/brew")]),
            &runner,
            BTreeMap::new(),
        ),
        ProviderAvailability::Failed {
            message: "brew roto".to_owned(),
        }
    );

    runner.set(
        &["/opt/homebrew/bin/brew", "--version"],
        Script::default()
            .with_stderr("sin permiso")
            .with_exit_code(1),
    );
    assert_eq!(
        ProviderProbe::availability(
            "brew",
            &locator(&[("brew", "/opt/homebrew/bin/brew")]),
            &runner,
            BTreeMap::new(),
        ),
        ProviderAvailability::Failed {
            message: "sin permiso".to_owned(),
        }
    );
}

#[test]
fn command_json_accepts_empty_stdout_and_partial_json_only_when_allowed() {
    use curlbrew_providers::CommandJSON;

    let provider = ProviderId::npm();
    let empty = CommandResult {
        stdout: "  \n".to_owned(),
        exit_code: Some(0),
        ..CommandResult::default()
    };
    assert_eq!(
        CommandJSON::data(&empty, &provider, false).expect("stdout vacío con exit 0"),
        "{}"
    );

    let failed = CommandResult {
        exit_code: Some(1),
        stderr: "boom".to_owned(),
        ..CommandResult::default()
    };
    assert_eq!(
        CommandJSON::data(&failed, &provider, true).expect("acepta exit no cero"),
        "{}"
    );
    assert_eq!(
        CommandJSON::data(&failed, &provider, false)
            .expect_err("exit no cero sin permiso")
            .message,
        "boom"
    );

    let invalid = CommandResult {
        stdout: "no es json".to_owned(),
        ..CommandResult::default()
    };
    assert!(CommandJSON::data(&invalid, &provider, false).is_err());
}

#[test]
fn ansi_stripping_keeps_incomplete_sequences() {
    assert_eq!(
        CommandText::stripping_ansi_sequences("\u{1b}[31mError:\u{1b}[0m texto"),
        "Error: texto"
    );
    // Incomplete CSI: the ESC is kept and scanning continues.
    assert_eq!(
        CommandText::stripping_ansi_sequences("a\u{1b}[31"),
        "a\u{1b}[31"
    );
}

#[test]
fn registry_search_runs_curl_with_a_percent_encoded_query() {
    let runner = SharedRunner::new();
    runner.set(
        &[
            "/usr/bin/curl",
            "-fsSL",
            "--max-time",
            "20",
            "https://registry.npmjs.org/-/v1/search?text=left%20pad&size=15",
        ],
        Script::ok(
            r#"{"objects":[{"package":{"name":"left-pad","version":"1.3.0","description":"Pad"}}]}"#,
        ),
    );
    let provider = NpmProvider::new(
        locator(&[("npm", "/opt/homebrew/bin/npm"), ("curl", "/usr/bin/curl")]),
        runner.clone(),
    );
    let results = provider
        .search("left pad")
        .expect("búsqueda en el registro");
    assert_eq!(results.len(), 1);
    assert_eq!(results[0].name, "left-pad");
    assert_eq!(runner.ran().len(), 1);

    assert!(provider.search("   ").is_err());
}

#[test]
fn cargo_sparse_index_urls_follow_the_official_layout() {
    assert_eq!(
        CargoProvider::<StaticLocator, SharedRunner>::sparse_index_url("a").as_deref(),
        Some("https://index.crates.io/1/a")
    );
    assert_eq!(
        CargoProvider::<StaticLocator, SharedRunner>::sparse_index_url("SD").as_deref(),
        Some("https://index.crates.io/2/sd")
    );
    assert_eq!(
        CargoProvider::<StaticLocator, SharedRunner>::sparse_index_url("Bat").as_deref(),
        Some("https://index.crates.io/3/b/bat")
    );
    assert_eq!(
        CargoProvider::<StaticLocator, SharedRunner>::sparse_index_url("serde").as_deref(),
        Some("https://index.crates.io/se/rd/serde")
    );
    assert_eq!(
        CargoProvider::<StaticLocator, SharedRunner>::sparse_index_url("RipGrep").as_deref(),
        Some("https://index.crates.io/ri/pg/ripgrep")
    );
    for invalid in ["--force", "foo.bar", "foo/bar", "", "a b"] {
        assert_eq!(
            CargoProvider::<StaticLocator, SharedRunner>::sparse_index_url(invalid),
            None,
            "nombre inválido aceptado: {invalid}"
        );
    }
}

#[test]
fn cargo_installed_parses_fixture_and_resolves_binaries() {
    let root = tempfile::tempdir().expect("directorio temporal");
    let bin = root.path().join("bin");
    std::fs::create_dir_all(&bin).expect("cargo_home/bin");
    let rg = bin.join("rg");
    std::fs::write(&rg, "").expect("binario rg");

    let runner = SharedRunner::new();
    runner.set(
        &["cargo", "install", "--list"],
        Script::ok(fixture("cargo-install-list.txt")),
    );
    let provider = CargoProvider::with_cargo_home(
        locator(&[("cargo", "/opt/homebrew/bin/cargo")]),
        runner.clone(),
        root.path(),
    );

    let packages = provider.installed().expect("cargo install --list");
    assert_eq!(
        names(&packages),
        [
            "bat",
            "cargo-audit",
            "cargo-edit",
            "local-tool",
            "ripgrep",
            "sd"
        ]
    );
    assert!(
        packages
            .iter()
            .all(|package| package.kind == PackageKind::Tool
                && package.provider == ProviderId::cargo())
    );
    let by_name: HashMap<&str, &InstalledPackage> = packages
        .iter()
        .map(|package| (package.name.as_str(), package))
        .collect();
    assert_eq!(by_name["ripgrep"].version, "14.1.1");
    assert_eq!(by_name["ripgrep"].summary, "Binarios: rg");
    assert_eq!(
        by_name["ripgrep"].location.as_deref(),
        Some(rg.to_string_lossy().into_owned().as_str())
    );
    assert_eq!(by_name["bat"].version, "0.24.0");
    assert_eq!(by_name["bat"].summary, "Binarios: bat");
    assert_eq!(by_name["bat"].location, None);
    assert_eq!(
        by_name["cargo-edit"].summary,
        "Binarios: cargo-add, cargo-rm, cargo-set-version, cargo-upgrade"
    );
    assert_eq!(
        by_name["local-tool"].summary,
        "Origen: /private/tmp/local-tool · Binarios: local-tool"
    );

    let local_root = tempfile::tempdir().expect("directorio local");
    let source = local_root.path().join("local-tool");
    std::fs::create_dir_all(&source).expect("origen local");
    let runner = SharedRunner::new();
    runner.set(
        &["cargo", "install", "--list"],
        Script::ok(format!(
            "local-tool v0.1.0 ({}):\n    local-tool\n",
            source.display()
        )),
    );
    let provider = CargoProvider::with_cargo_home(
        locator(&[("cargo", "/opt/homebrew/bin/cargo")]),
        runner,
        root.path(),
    );
    let packages = provider.installed().expect("crate local");
    assert_eq!(
        packages[0].location.as_deref(),
        Some(source.to_string_lossy().into_owned().as_str())
    );
}

#[test]
fn cargo_installed_reports_missing_binary() {
    let provider = CargoProvider::with_cargo_home(
        locator(&[]),
        SharedRunner::new(),
        "/tmp/cargo-home",
    );
    let failure = provider.installed().expect_err("cargo ausente");
    assert_eq!(failure.provider, ProviderId::cargo());
    assert_eq!(failure.message, "Cargo no está instalado");
}

#[test]
fn cargo_upgrades_use_sparse_index_and_tolerate_failures() {
    let runner = SharedRunner::new();
    runner.set(
        &["cargo", "install", "--list"],
        Script::ok(
            "broken v1.0.0:\n    broken\n\
             local-tool v0.1.0 (/private/tmp/local-tool):\n    local-tool\n\
             old v1.0.0:\n    old\n\
             ripgrep v14.1.1:\n    rg\n\
             same v1.2.0:\n    same\n",
        ),
    );
    runner.set(
        &[
            "/usr/bin/curl",
            "-fsSL",
            "--max-time",
            "15",
            "https://index.crates.io/br/ok/broken",
        ],
        Script::default().with_stderr("404 Not Found").with_exit_code(22),
    );
    runner.set(
        &[
            "/usr/bin/curl",
            "-fsSL",
            "--max-time",
            "15",
            "https://index.crates.io/3/o/old",
        ],
        Script::ok(
            "{\"vers\":\"1.0.0\",\"yanked\":false}\n{\"vers\":\"1.1.0\",\"yanked\":false}\n",
        ),
    );
    runner.set(
        &[
            "/usr/bin/curl",
            "-fsSL",
            "--max-time",
            "15",
            "https://index.crates.io/ri/pg/ripgrep",
        ],
        Script::ok(
            "{\"vers\":\"15.0.0\",\"yanked\":true}\n\
             {\"vers\":\"15.0.0-alpha.1\",\"yanked\":false}\n\
             {\"vers\":\"14.1.1\",\"yanked\":false}\n\
             {\"vers\":\"14.2.0\",\"yanked\":false}\n",
        ),
    );
    runner.set(
        &[
            "/usr/bin/curl",
            "-fsSL",
            "--max-time",
            "15",
            "https://index.crates.io/sa/me/same",
        ],
        Script::ok("{\"vers\":\"1.2.0\",\"yanked\":false}\n"),
    );
    let provider = CargoProvider::with_cargo_home(
        locator(&[("cargo", "/opt/homebrew/bin/cargo"), ("curl", "/usr/bin/curl")]),
        runner.clone(),
        "/tmp/cargo-home",
    );

    let upgrades = provider.upgrades().expect("actualizaciones de cargo");
    assert_eq!(
        upgrades
            .iter()
            .map(|upgrade| upgrade.name.as_str())
            .collect::<Vec<_>>(),
        ["old", "ripgrep"]
    );
    assert_eq!(upgrades[0].installed_version, "1.0.0");
    assert_eq!(upgrades[0].available_version, "1.1.0");
    assert_eq!(upgrades[1].installed_version, "14.1.1");
    assert_eq!(upgrades[1].available_version, "14.2.0");
    assert!(
        upgrades
            .iter()
            .all(|upgrade| upgrade.available_version != "15.0.0-alpha.1"),
        "una instalación estable no debe subir a una pre-release"
    );
    assert!(
        upgrades
            .iter()
            .all(|upgrade| upgrade.kind == PackageKind::Tool
                && upgrade.provider == ProviderId::cargo()
                && !upgrade.pinned)
    );
    assert!(
        !runner.ran().iter().any(|argv| argv.join(" ").contains("local-tool")),
        "el crate local no debe consultar el índice"
    );
}

#[test]
fn cargo_upgrades_allow_prereleases_only_when_installed_is_a_prerelease() {
    let runner = SharedRunner::new();
    runner.set(
        &["cargo", "install", "--list"],
        Script::ok(
            "beta-tool v2.0.0-rc.1:\n    beta-tool\n\
             stable-tool v1.0.0:\n    stable-tool\n",
        ),
    );
    runner.set(
        &[
            "/usr/bin/curl",
            "-fsSL",
            "--max-time",
            "15",
            "https://index.crates.io/be/ta/beta-tool",
        ],
        Script::ok(
            "{\"vers\":\"2.1.0-rc.2\",\"yanked\":false}\n",
        ),
    );
    runner.set(
        &[
            "/usr/bin/curl",
            "-fsSL",
            "--max-time",
            "15",
            "https://index.crates.io/st/ab/stable-tool",
        ],
        Script::ok(
            "{\"vers\":\"1.2.0-alpha.1\",\"yanked\":false}\n\
             {\"vers\":\"1.1.0\",\"yanked\":false}\n",
        ),
    );
    let provider = CargoProvider::with_cargo_home(
        locator(&[("cargo", "/opt/homebrew/bin/cargo"), ("curl", "/usr/bin/curl")]),
        runner,
        "/tmp/cargo-home",
    );
    let upgrades = provider.upgrades().expect("actualizaciones con pre-release");
    assert_eq!(
        upgrades
            .iter()
            .map(|upgrade| (upgrade.name.as_str(), upgrade.available_version.as_str()))
            .collect::<Vec<_>>(),
        [("beta-tool", "2.1.0-rc.2"), ("stable-tool", "1.1.0")]
    );
}

#[test]
fn cargo_upgrades_skip_curl_when_nothing_is_installed() {
    let runner = SharedRunner::new();
    runner.set(&["cargo", "install", "--list"], Script::ok(""));
    let provider = CargoProvider::with_cargo_home(
        locator(&[("cargo", "/opt/homebrew/bin/cargo")]),
        runner.clone(),
        "/tmp/cargo-home",
    );
    assert!(provider.upgrades().expect("sin instalados").is_empty());
    assert_eq!(runner.ran().len(), 1);
}

#[test]
fn cargo_search_queries_crates_io_with_curl() {
    let runner = SharedRunner::new();
    runner.set(
        &[
            "/usr/bin/curl",
            "-fsSL",
            "--max-time",
            "20",
            "-A",
            "curlbrew (https://github.com/Izzy2024/curl-brew)",
            "https://crates.io/api/v1/crates?q=left%20pad&per_page=15",
        ],
        Script::ok(
            r#"{"crates":[
                {"name":"left-pad","max_stable_version":"1.3.0","description":"Pad\na string"},
                {"name":"left-pad-rs","max_stable_version":"","newest_version":"0.2.0","description":"Other"},
                {"name":"--force","max_stable_version":"9.0.0","description":"bad"}
            ]}"#,
        ),
    );
    let provider = CargoProvider::with_cargo_home(
        locator(&[("curl", "/usr/bin/curl")]),
        runner.clone(),
        "/tmp/cargo-home",
    );
    let results = provider.search("left pad").expect("búsqueda en crates.io");
    assert_eq!(
        results
            .iter()
            .map(|package| package.name.as_str())
            .collect::<Vec<_>>(),
        ["left-pad", "left-pad-rs"]
    );
    assert_eq!(results[0].version, "1.3.0");
    assert_eq!(results[0].summary, "Pad a string");
    assert_eq!(results[0].kind, PackageKind::Tool);
    assert_eq!(results[0].provider, ProviderId::cargo());
    assert_eq!(results[1].version, "0.2.0");
    assert!(provider.search("   ").is_err());
}

#[test]
fn cargo_details_skip_registry_for_local_or_git_installs() {
    let runner = SharedRunner::new();
    let provider = CargoProvider::with_cargo_home(
        locator(&[("curl", "/usr/bin/curl")]),
        runner.clone(),
        "/tmp/cargo-home",
    );
    let local = InstalledPackage::new(
        "local-tool",
        "0.1.0",
        ProviderId::cargo(),
        PackageKind::Tool,
    )
    .with_summary("Origen: /private/tmp/local-tool · Binarios: local-tool")
    .with_location(Some("/private/tmp/local-tool".to_owned()));
    let details = provider.details(&local).expect("ficha local");
    assert_eq!(details.summary, local.summary);
    assert_eq!(details.location, local.location);
    assert_eq!(details.homepage, None);
    assert!(details.dependencies.is_empty());
    assert!(!details.pinned);

    let git = InstalledPackage::new(
        "git-tool",
        "0.2.0",
        ProviderId::cargo(),
        PackageKind::Tool,
    )
    .with_summary("Origen: git+https://github.com/example/git-tool · Binarios: git-tool");
    let details = provider.details(&git).expect("ficha git");
    assert_eq!(
        details.homepage.as_deref(),
        Some("https://github.com/example/git-tool")
    );
    assert_eq!(details.summary, git.summary);
    assert!(
        runner.ran().is_empty(),
        "las instalaciones locales/git no deben consultar crates.io"
    );
}

#[test]
fn cargo_details_reads_registry_metadata() {
    let runner = SharedRunner::new();
    runner.set(
        &[
            "/usr/bin/curl",
            "-fsSL",
            "--max-time",
            "20",
            "-A",
            "curlbrew (https://github.com/Izzy2024/curl-brew)",
            "https://crates.io/api/v1/crates/ripgrep",
        ],
        Script::ok(
            r#"{"crate":{"description":"Line-oriented search tool","homepage":"","repository":"https://github.com/BurntSushi/ripgrep"}}"#,
        ),
    );
    let provider = CargoProvider::with_cargo_home(
        locator(&[("curl", "/usr/bin/curl")]),
        runner.clone(),
        "/tmp/cargo-home",
    );
    let package = InstalledPackage::new(
        "ripgrep",
        "14.1.1",
        ProviderId::cargo(),
        PackageKind::Tool,
    )
    .with_summary("Binarios: rg")
    .with_location(Some("/Users/example/.cargo/bin/rg".to_owned()));
    let details = provider.details(&package).expect("ficha de registro");
    assert_eq!(details.summary, "Line-oriented search tool");
    assert_eq!(
        details.homepage.as_deref(),
        Some("https://github.com/BurntSushi/ripgrep")
    );
    assert_eq!(details.location, package.location);
    assert!(details.dependencies.is_empty());
    assert!(!details.pinned);

    let runner = SharedRunner::new();
    let provider = CargoProvider::with_cargo_home(
        locator(&[("curl", "/usr/bin/curl")]),
        runner,
        "/tmp/cargo-home",
    );
    let invalid = InstalledPackage::new(
        "--force",
        "1.0.0",
        ProviderId::cargo(),
        PackageKind::Tool,
    );
    assert!(provider.details(&invalid).is_err());

    let runner = SharedRunner::new();
    let provider = CargoProvider::with_cargo_home(
        locator(&[("curl", "/usr/bin/curl")]),
        runner.clone(),
        "/tmp/cargo-home",
    );
    let non_crate = InstalledPackage::new(
        "owner/tool",
        "1.0.0",
        ProviderId::cargo(),
        PackageKind::Tool,
    );
    assert!(provider.details(&non_crate).is_err());
    assert!(
        runner.ran().is_empty(),
        "un nombre fuera del alfabeto de crate no debe construir URL ni invocar curl"
    );
}

#[test]
fn cargo_plans_argv_without_shell_and_rejects_malicious_names() {
    let runner = SharedRunner::new();
    runner.set(
        &["/opt/homebrew/bin/cargo", "--version"],
        Script::ok("cargo 1.90.0\n"),
    );
    let provider = CargoProvider::with_cargo_home(
        locator(&[("cargo", "/opt/homebrew/bin/cargo")]),
        runner.clone(),
        "/tmp/cargo-home",
    );

    assert_eq!(
        provider.availability(),
        ProviderAvailability::Available {
            version: "cargo 1.90.0".to_owned(),
            binary: "/opt/homebrew/bin/cargo".to_owned(),
        }
    );

    let install = provider
        .plan_install(&PackageRef::new("ripgrep", PackageKind::Tool))
        .expect("cargo install");
    assert_eq!(
        install.argv,
        [
            "/opt/homebrew/bin/cargo",
            "install",
            "--locked",
            "--",
            "ripgrep"
        ]
    );
    assert_eq!(
        install.working_directory.as_deref(),
        CommandDefaults::isolated_directory()
    );
    assert!(
        provider
            .plan_install(&PackageRef::new("--force", PackageKind::Tool))
            .is_none()
    );

    let registry = InstalledPackage::new(
        "ripgrep",
        "14.1.1",
        ProviderId::cargo(),
        PackageKind::Tool,
    )
    .with_summary("Binarios: rg");
    let upgrade = provider
        .plan_upgrade(Some(&registry))
        .expect("actualizar desde el registro");
    assert_eq!(
        upgrade.argv,
        [
            "/opt/homebrew/bin/cargo",
            "install",
            "--locked",
            "--",
            "ripgrep"
        ]
    );
    assert!(provider.plan_upgrade(None).is_none());

    let local = InstalledPackage::new(
        "local-tool",
        "0.1.0",
        ProviderId::cargo(),
        PackageKind::Tool,
    )
    .with_summary("Origen: /private/tmp/local-tool · Binarios: local-tool");
    assert!(
        provider.plan_upgrade(Some(&local)).is_none(),
        "un crate local no se actualiza como si fuera del registro"
    );
    assert!(
        provider
            .plan_upgrade(Some(&InstalledPackage::new(
                "--force",
                "1.0.0",
                ProviderId::cargo(),
                PackageKind::Tool,
            )))
            .is_none()
    );

    let uninstall = provider.plan_uninstall(&registry).expect("cargo uninstall");
    assert_eq!(
        uninstall.argv,
        [
            "/opt/homebrew/bin/cargo",
            "uninstall",
            "--",
            "ripgrep"
        ]
    );
    assert!(
        provider
            .plan_uninstall(&InstalledPackage::new(
                "--force",
                "1.0.0",
                ProviderId::cargo(),
                PackageKind::Tool,
            ))
            .is_none()
    );
    assert!(!runner.ran().iter().any(|argv| {
        argv.first()
            .is_some_and(|first| first.ends_with("sh") && first.contains('/'))
    }));
}

#[test]
fn catalog_keeps_expected_provider_order() {
    use curlbrew_core::{BinaryLocator, ProcessCommandRunner};
    use curlbrew_providers::ProviderCatalog;

    let providers =
        ProviderCatalog::make_all(BinaryLocator::default(), ProcessCommandRunner::default());
    assert_eq!(
        providers
            .iter()
            .map(|provider| provider.id())
            .collect::<Vec<_>>(),
        [
            ProviderId::homebrew(),
            ProviderId::npm(),
            ProviderId::pnpm(),
            ProviderId::bun(),
            ProviderId::cargo(),
        ]
    );
}

// ---------------------------------------------------------------------------------------------
// Ronda 2: core multiplataforma (`apt`, `dnf`, `pacman`, `flatpak`).
// ---------------------------------------------------------------------------------------------

/// `dpkg-query` format argument, byte-identical to the one the provider passes.
fn dpkg_format() -> &'static str {
    r"-f=${Package}\t${Version}\t${binary:Summary}\n"
}

/// `dnf repoquery` format argument.
fn repoquery_format() -> &'static str {
    r"%{name}\t%{evr}\t%{summary}\n"
}

/// `rpm -qa` format argument.
fn rpm_format() -> &'static str {
    r"%{NAME}\t%{VERSION}-%{RELEASE}\n"
}

/// Creates an executable file so `BinaryLocator` can find it for real.
fn executable_in(directory: &Path, name: &str) {
    use std::os::unix::fs::PermissionsExt;
    let path = directory.join(name);
    std::fs::write(&path, b"#!/bin/sh\nexit 0\n").expect("escribir binario");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).expect("chmod 755");
}

fn upgrade_names(upgrades: &[curlbrew_core::PackageUpgrade]) -> Vec<&str> {
    upgrades
        .iter()
        .map(|upgrade| upgrade.name.as_str())
        .collect()
}

fn remote_names(packages: &[curlbrew_core::RemotePackage]) -> Vec<&str> {
    packages
        .iter()
        .map(|package| package.name.as_str())
        .collect()
}

/// Runner that records every [`PlannedCommand`] it is asked to run, so a test can assert on the
/// environment and PTY flags instead of only on argv.
#[derive(Clone, Default)]
struct Recorder(Arc<std::sync::Mutex<Vec<PlannedCommand>>>);

impl Recorder {
    fn new() -> Self {
        Self::default()
    }

    fn commands(&self) -> Vec<PlannedCommand> {
        self.0.lock().expect("recorder").clone()
    }
}

impl CommandRunning for Recorder {
    fn run_streaming(
        &self,
        command: &PlannedCommand,
        _cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        self.0.lock().expect("recorder").push(command.clone());
        on_event(OperationEvent::Started);
        on_event(OperationEvent::Finished(0));
    }
}

fn apt_locator() -> StaticLocator {
    locator(&[
        ("apt", "/usr/bin/apt"),
        ("apt-cache", "/usr/bin/apt-cache"),
        ("apt-mark", "/usr/bin/apt-mark"),
        ("dpkg-query", "/usr/bin/dpkg-query"),
        ("sudo", "/usr/bin/sudo"),
    ])
}

#[test]
fn apt_lists_manually_installed_packages_and_skips_multiarch_names() {
    let runner = SharedRunner::new();
    runner.set(
        &["apt-mark", "showmanual"],
        Script::ok("apt\nbash\ngit\nhtop\npython3\nvim\nzlib1g\n"),
    );
    runner.set(
        &["dpkg-query", "-W", dpkg_format()],
        Script::ok(fixture("linux-dpkg-query.txt")),
    );
    let provider = AptProvider::with_privileges(apt_locator(), runner.clone(), false);

    let packages = provider.installed().expect("inventario de APT");
    assert_eq!(
        names(&packages),
        ["apt", "bash", "git", "htop", "python3", "vim", "zlib1g"]
    );
    assert!(
        packages
            .iter()
            .all(|package| package.kind == PackageKind::SystemPackage)
    );
    assert!(
        packages
            .iter()
            .all(|package| package.provider == ProviderId::apt())
    );
    // `apt-mark showmanual` filtra las dependencias automáticas.
    assert!(!names(&packages).contains(&"coreutils"));
    // `libc6:amd64` y `libc6:i386` no pasan la validación de nombres: no hay fila `libc6`.
    assert!(!names(&packages).contains(&"libc6"));
    // Dos versiones instaladas de `python3`: gana la mayor.
    let python = packages
        .iter()
        .find(|package| package.name == "python3")
        .expect("python3");
    assert_eq!(python.version, "3.12.3-0ubuntu2");
    let bash = packages
        .iter()
        .find(|package| package.name == "bash")
        .expect("bash");
    assert_eq!(bash.summary, "GNU Bourne-Again SHell");
}

#[test]
fn apt_without_apt_mark_falls_back_to_the_full_dpkg_listing() {
    let runner = SharedRunner::new();
    runner.set(
        &["dpkg-query", "-W", dpkg_format()],
        Script::ok("bash\t5.2.21-2ubuntu4\tGNU Bourne-Again SHell\ncoreutils\t9.4-3ubuntu6\tutilidades\n"),
    );
    let provider = AptProvider::with_privileges(
        locator(&[
            ("apt", "/usr/bin/apt"),
            ("dpkg-query", "/usr/bin/dpkg-query"),
        ]),
        runner.clone(),
        false,
    );

    let packages = provider.installed().expect("inventario sin apt-mark");
    assert_eq!(names(&packages), ["bash", "coreutils"]);
    assert!(
        !runner
            .ran()
            .iter()
            .any(|argv| argv.first().is_some_and(|first| first == "/usr/bin/apt-mark"))
    );
}

#[test]
fn apt_without_dpkg_query_reports_the_missing_binary() {
    let provider = AptProvider::with_privileges(
        locator(&[("apt", "/usr/bin/apt")]),
        SharedRunner::new(),
        false,
    );
    let failure = provider.installed().expect_err("sin dpkg-query");
    assert_eq!(failure.provider, ProviderId::apt());
    assert!(failure.message.contains("dpkg-query"));
}

#[test]
fn apt_upgrades_parse_the_listing_and_ignore_its_banner() {
    let runner = SharedRunner::new();
    runner.set(
        &["apt", "list", "--upgradable"],
        Script::ok(fixture("linux-apt-upgradable.txt")),
    );
    let provider = AptProvider::with_privileges(apt_locator(), runner, false);

    let upgrades = provider.upgrades().expect("actualizaciones de APT");
    assert_eq!(
        upgrade_names(&upgrades),
        ["base-files", "bash", "curl", "libc6-i386", "libpython3.12t64"]
    );
    assert_eq!(upgrades[0].installed_version, "13ubuntu10.1");
    assert_eq!(upgrades[0].available_version, "13ubuntu10.2");
    assert_eq!(upgrades[0].kind, PackageKind::SystemPackage);
    assert!(!upgrades[0].pinned);
}

#[test]
fn apt_plans_elevate_with_sudo_n_unless_root() {
    let user = AptProvider::with_privileges(apt_locator(), SharedRunner::new(), false);
    let htop = InstalledPackage::new("htop", "3.3.0", ProviderId::apt(), PackageKind::SystemPackage);

    let install = user
        .plan_install(&PackageRef::new("htop", PackageKind::SystemPackage))
        .expect("plan de instalación");
    assert_eq!(
        install.argv,
        [
            "/usr/bin/sudo",
            "-n",
            "/usr/bin/apt",
            "install",
            "-y",
            "--",
            "htop"
        ]
    );
    assert!(install.allocate_pty, "la transacción corre en PTY");

    assert_eq!(
        user.plan_upgrade(Some(&htop)).expect("actualizar uno").argv,
        [
            "/usr/bin/sudo",
            "-n",
            "/usr/bin/apt",
            "install",
            "--only-upgrade",
            "-y",
            "--",
            "htop"
        ]
    );
    assert_eq!(
        user.plan_upgrade(None).expect("actualizar todo").argv,
        ["/usr/bin/sudo", "-n", "/usr/bin/apt", "upgrade", "-y"]
    );
    assert_eq!(
        user.plan_uninstall(&htop).expect("desinstalar").argv,
        [
            "/usr/bin/sudo",
            "-n",
            "/usr/bin/apt",
            "remove",
            "-y",
            "--",
            "htop"
        ]
    );
    assert!(
        user.plan_install(&PackageRef::new("--force", PackageKind::SystemPackage))
            .is_none()
    );

    // Sin `sudo` no hay plan: mejor no ofrecer la acción que quedarse esperando una contraseña.
    let without_sudo = AptProvider::with_privileges(
        locator(&[("apt", "/usr/bin/apt")]),
        SharedRunner::new(),
        false,
    );
    assert!(
        without_sudo
            .plan_install(&PackageRef::new("htop", PackageKind::SystemPackage))
            .is_none()
    );

    // Como root no se usa `sudo` en absoluto.
    let root = AptProvider::with_privileges(
        locator(&[("apt", "/usr/bin/apt")]),
        SharedRunner::new(),
        true,
    );
    assert_eq!(
        root.plan_install(&PackageRef::new("htop", PackageKind::SystemPackage))
            .expect("plan como root")
            .argv,
        ["/usr/bin/apt", "install", "-y", "--", "htop"]
    );
}

#[test]
fn apt_batch_upgrade_is_a_single_transaction() {
    let runner = SharedRunner::new();
    runner.set(
        &["apt", "list", "--upgradable"],
        Script::ok(fixture("linux-apt-upgradable.txt")),
    );
    let provider = AptProvider::with_privileges(apt_locator(), runner, false);
    let upgrades = provider.upgrades().expect("actualizaciones");
    let packages: Vec<InstalledPackage> = upgrades
        .iter()
        .map(|upgrade| {
            InstalledPackage::new(
                upgrade.name.clone(),
                upgrade.installed_version.clone(),
                ProviderId::apt(),
                PackageKind::SystemPackage,
            )
        })
        .collect();

    let commands = provider.plan_upgrade_commands(&packages);
    assert_eq!(commands.len(), 1, "una sola transacción atómica");
    assert_eq!(
        commands[0].argv,
        ["/usr/bin/sudo", "-n", "/usr/bin/apt", "upgrade", "-y"]
    );
    assert!(provider.plan_upgrade_commands(&[]).is_empty());
}

#[test]
fn apt_search_and_details_parse_apt_cache_output() {
    let runner = SharedRunner::new();
    runner.set(
        &["apt-cache", "search", "--", "vim"],
        Script::ok("vim - Vi IMproved - enhanced vi editor\nvim-tiny - compact version\n"),
    );
    runner.set(
        &["apt-cache", "show", "--", "vim"],
        Script::ok(
            "Package: vim\nVersion: 2:9.1.0016-1ubuntu7.5\nHomepage: https://www.vim.org/\n\
             Depends: vim-common (= 2:9.1.0016-1ubuntu7.5), vim-runtime (= 2:9.1.0016), libc6 (>= 2.34) | libc6.1, libtinfo6\n\
             Description-en: Vi IMproved - enhanced vi editor\n Vim is a text editor.\n\n\
             Package: vim-tiny\nVersion: 2:9.1.0016-1ubuntu7.5\nHomepage: file:///etc/passwd\n\
             Description-en: compact version\n",
        ),
    );
    runner.set(
        &["apt-cache", "show", "--", "vim-tiny"],
        Script::ok(
            "Package: vim-tiny\nVersion: 2:9.1.0016-1ubuntu7.5\nHomepage: file:///etc/passwd\n\
             Description-en: compact version\n",
        ),
    );
    let provider = AptProvider::with_privileges(apt_locator(), runner, false);

    let found = provider.search("vim").expect("búsqueda");
    assert_eq!(remote_names(&found), ["vim", "vim-tiny"]);
    assert_eq!(found[0].summary, "Vi IMproved - enhanced vi editor");
    assert_eq!(found[0].kind, PackageKind::SystemPackage);

    let vim = InstalledPackage::new("vim", "2:9.1", ProviderId::apt(), PackageKind::SystemPackage);
    let details = provider.details(&vim).expect("ficha");
    assert_eq!(
        details.summary,
        "Vi IMproved - enhanced vi editor Vim is a text editor."
    );
    assert_eq!(details.homepage.as_deref(), Some("https://www.vim.org/"));
    assert_eq!(
        details.dependencies,
        ["vim-common", "vim-runtime", "libc6", "libtinfo6"]
    );

    // Una URL que no es http(s) nunca llega a la UI.
    let tiny = InstalledPackage::new(
        "vim-tiny",
        "2:9.1",
        ProviderId::apt(),
        PackageKind::SystemPackage,
    );
    assert_eq!(provider.details(&tiny).expect("ficha").homepage, None);
}

#[test]
fn apt_search_is_capped_at_fifty_rows() {
    let runner = SharedRunner::new();
    let output: String = (0..80)
        .map(|index| format!("paquete{index} - descripción {index}\n"))
        .collect();
    runner.set(&["apt-cache", "search", "--", "paquete"], Script::ok(output));
    let provider = AptProvider::with_privileges(apt_locator(), runner, false);

    assert_eq!(provider.search("paquete").expect("búsqueda").len(), 50);
}

#[test]
fn dnf_lists_user_installed_packages_collapsing_kernel_core() {
    let runner = SharedRunner::new();
    runner.set(
        &["dnf", "repoquery", "--userinstalled", "--qf", repoquery_format()],
        Script::ok(fixture("linux-dnf-userinstalled.txt")),
    );
    let provider = DnfProvider::with_privileges(
        locator(&[("dnf", "/usr/bin/dnf"), ("rpm", "/usr/bin/rpm")]),
        runner,
        false,
    );

    let packages = provider.installed().expect("inventario de DNF");
    assert_eq!(
        names(&packages),
        [
            "curl",
            "dnf",
            "git",
            "kernel-core",
            "python3",
            "vim-enhanced",
            "zlib-ng-compat"
        ]
    );
    let kernel = packages
        .iter()
        .find(|package| package.name == "kernel-core")
        .expect("kernel-core");
    assert_eq!(kernel.version, "6.11.4-301.fc41");
    assert!(
        packages
            .iter()
            .all(|package| package.kind == PackageKind::SystemPackage)
    );
}

#[test]
fn dnf_check_update_zero_means_no_updates() {
    let runner = SharedRunner::new();
    runner.set(
        &["dnf", "check-update", "-q"],
        Script::ok("").with_exit_code(0),
    );
    let provider = DnfProvider::with_privileges(
        locator(&[("dnf", "/usr/bin/dnf"), ("rpm", "/usr/bin/rpm")]),
        runner,
        false,
    );

    assert!(provider.upgrades().expect("sin actualizaciones").is_empty());
}

#[test]
fn dnf_check_update_hundred_parses_updates_with_installed_versions() {
    let runner = SharedRunner::new();
    runner.set(
        &["dnf", "check-update", "-q"],
        Script::ok(fixture("linux-dnf-check-update.txt")).with_exit_code(100),
    );
    runner.set(
        &["rpm", "-qa", "--qf", rpm_format()],
        Script::ok(
            "curl\t8.9.1-2.fc41\ndnf\t4.21.1-2.fc41\nkernel\t6.11.4-301.fc41\n\
             vim-enhanced\t9.1.815-1.fc41\nvim-minimal\t9.1.815-1.fc41\n",
        ),
    );
    let provider = DnfProvider::with_privileges(
        locator(&[("dnf", "/usr/bin/dnf"), ("rpm", "/usr/bin/rpm")]),
        runner,
        false,
    );

    let upgrades = provider.upgrades().expect("actualizaciones de DNF");
    assert_eq!(
        upgrade_names(&upgrades),
        ["curl", "dnf", "kernel", "vim-enhanced", "vim-minimal"]
    );
    assert_eq!(upgrades[0].installed_version, "8.9.1-2.fc41");
    assert_eq!(upgrades[0].available_version, "8.9.1-3.fc41");
    assert_eq!(upgrades[2].installed_version, "6.11.4-301.fc41");
    assert_eq!(upgrades[2].available_version, "6.11.5-300.fc41");
}

#[test]
fn dnf_check_update_any_other_exit_code_is_a_failure() {
    let runner = SharedRunner::new();
    runner.set(
        &["dnf", "check-update", "-q"],
        Script::ok("").with_exit_code(1).with_stderr("Error: no space left"),
    );
    let provider = DnfProvider::with_privileges(
        locator(&[("dnf", "/usr/bin/dnf"), ("rpm", "/usr/bin/rpm")]),
        runner,
        false,
    );

    let failure = provider.upgrades().expect_err("fallo real");
    assert_eq!(failure.provider, ProviderId::dnf());
    assert_eq!(failure.message, "Error: no space left");
}

#[test]
fn dnf_plans_elevate_with_sudo_n_unless_root() {
    let user = DnfProvider::with_privileges(
        locator(&[("dnf", "/usr/bin/dnf"), ("sudo", "/usr/bin/sudo")]),
        SharedRunner::new(),
        false,
    );
    let htop = InstalledPackage::new("htop", "3.3.0", ProviderId::dnf(), PackageKind::SystemPackage);

    assert_eq!(
        user.plan_install(&PackageRef::new("htop", PackageKind::SystemPackage))
            .expect("instalar")
            .argv,
        [
            "/usr/bin/sudo",
            "-n",
            "/usr/bin/dnf",
            "install",
            "-y",
            "--",
            "htop"
        ]
    );
    assert_eq!(
        user.plan_upgrade(Some(&htop)).expect("actualizar uno").argv,
        [
            "/usr/bin/sudo",
            "-n",
            "/usr/bin/dnf",
            "upgrade",
            "-y",
            "--",
            "htop"
        ]
    );
    assert_eq!(
        user.plan_upgrade(None).expect("actualizar todo").argv,
        ["/usr/bin/sudo", "-n", "/usr/bin/dnf", "upgrade", "-y"]
    );
    assert_eq!(
        user.plan_uninstall(&htop).expect("desinstalar").argv,
        [
            "/usr/bin/sudo",
            "-n",
            "/usr/bin/dnf",
            "remove",
            "-y",
            "--",
            "htop"
        ]
    );
    assert_eq!(
        user.plan_upgrade_commands(std::slice::from_ref(&htop)).len(),
        1,
        "una sola transacción"
    );
    assert!(user.plan_upgrade_commands(&[]).is_empty());

    let root = DnfProvider::with_privileges(
        locator(&[("dnf", "/usr/bin/dnf")]),
        SharedRunner::new(),
        true,
    );
    assert_eq!(
        root.plan_install(&PackageRef::new("htop", PackageKind::SystemPackage))
            .expect("plan como root")
            .argv,
        ["/usr/bin/dnf", "install", "-y", "--", "htop"]
    );
}

#[test]
fn dnf_search_and_details_read_dnf_and_rpm() {
    let runner = SharedRunner::new();
    runner.set(
        &["dnf", "search", "-q", "--", "vim"],
        Script::ok(
            "Last metadata expiration check: 0:01:12 ago on Tue 10 Dec 2024.\n\
             vim.x86_64 : The VIM editor (vi clone) without GUI\n\
             vim-enhanced.x86_64 : A version of the VIM editor\n",
        ),
    );
    runner.set(
        &["rpm", "-qi", "--", "vim"],
        Script::ok(
            "Name        : vim\nVersion     : 9.1.815\nSummary     : The VIM editor (vi clone) without GUI\n\
             URL         : https://www.vim.org/\n",
        ),
    );
    runner.set(
        &["rpm", "-qi", "--", "vim-enhanced"],
        Script::ok("Name        : vim-enhanced\nSummary     : A version of the VIM editor\nURL         : ftp://vim.org/\n"),
    );
    let provider = DnfProvider::with_privileges(
        locator(&[("dnf", "/usr/bin/dnf"), ("rpm", "/usr/bin/rpm")]),
        runner,
        false,
    );

    let found = provider.search("vim").expect("búsqueda");
    assert_eq!(remote_names(&found), ["vim", "vim-enhanced"]);
    assert_eq!(found[0].summary, "The VIM editor (vi clone) without GUI");

    let vim = InstalledPackage::new("vim", "9.1.815", ProviderId::dnf(), PackageKind::SystemPackage);
    let details = provider.details(&vim).expect("ficha");
    assert_eq!(details.summary, "The VIM editor (vi clone) without GUI");
    assert_eq!(details.homepage.as_deref(), Some("https://www.vim.org/"));

    let enhanced = InstalledPackage::new(
        "vim-enhanced",
        "9.1.815",
        ProviderId::dnf(),
        PackageKind::SystemPackage,
    );
    assert_eq!(provider.details(&enhanced).expect("ficha").homepage, None);
}

#[test]
fn pacman_lists_explicitly_installed_packages() {
    let runner = SharedRunner::new();
    runner.set(&["pacman", "-Qe"], Script::ok(fixture("linux-pacman-qe.txt")));
    let provider = PacmanProvider::with_privileges(
        locator(&[("pacman", "/usr/bin/pacman")]),
        runner,
        false,
    );

    let packages = provider.installed().expect("inventario de Pacman");
    assert_eq!(
        names(&packages),
        ["base", "firefox", "git", "neovim", "pacman", "python", "zlib"]
    );
    assert_eq!(packages[6].version, "1:1.3.1-2");
    assert!(
        packages
            .iter()
            .all(|package| package.kind == PackageKind::SystemPackage)
    );
}

#[test]
fn pacman_upgrades_prefer_checkupdates_and_treat_empty_exit_as_up_to_date() {
    let runner = SharedRunner::new();
    runner.set(
        &["checkupdates"],
        Script::ok(fixture("linux-pacman-checkupdates.txt")),
    );
    let provider = PacmanProvider::with_privileges(
        locator(&[("pacman", "/usr/bin/pacman"), ("checkupdates", "/usr/bin/checkupdates")]),
        runner.clone(),
        false,
    );

    let upgrades = provider.upgrades().expect("actualizaciones");
    assert_eq!(upgrade_names(&upgrades), ["firefox", "git", "python"]);
    assert_eq!(upgrades[0].installed_version, "132.0.1-1");
    assert_eq!(upgrades[0].available_version, "132.0.2-1");
    assert!(runner.ran()[0].first().is_some_and(|first| first.ends_with("checkupdates")));

    // `checkupdates` sale con 2 sin decir nada cuando no hay nada que actualizar.
    let quiet = SharedRunner::new();
    quiet.set(&["checkupdates"], Script::ok("").with_exit_code(2));
    let fresh = PacmanProvider::with_privileges(
        locator(&[("checkupdates", "/usr/bin/checkupdates")]),
        quiet,
        false,
    );
    assert!(fresh.upgrades().expect("al día").is_empty());
}

#[test]
fn pacman_upgrades_fall_back_to_pacman_qu() {
    let runner = SharedRunner::new();
    runner.set(
        &["pacman", "-Qu"],
        Script::ok("firefox 132.0.1-1 -> 132.0.2-1\n"),
    );
    let provider = PacmanProvider::with_privileges(
        locator(&[("pacman", "/usr/bin/pacman")]),
        runner.clone(),
        false,
    );

    assert_eq!(
        upgrade_names(&provider.upgrades().expect("actualizaciones")),
        ["firefox"]
    );

    // `pacman -Qu` sale con 1 y no imprime nada cuando no hay actualizaciones.
    let quiet = SharedRunner::new();
    quiet.set(&["pacman", "-Qu"], Script::ok("").with_exit_code(1));
    let fresh = PacmanProvider::with_privileges(
        locator(&[("pacman", "/usr/bin/pacman")]),
        quiet,
        false,
    );
    assert!(fresh.upgrades().expect("al día").is_empty());
}

#[test]
fn pacman_refuses_partial_upgrades() {
    let user = PacmanProvider::with_privileges(
        locator(&[("pacman", "/usr/bin/pacman"), ("sudo", "/usr/bin/sudo")]),
        SharedRunner::new(),
        false,
    );
    let firefox = InstalledPackage::new(
        "firefox",
        "132.0.1-1",
        ProviderId::pacman(),
        PackageKind::SystemPackage,
    );

    // Regla de seguridad Arch: nunca `pacman -S <uno>` sobre un sistema a medias.
    assert!(user.plan_upgrade(Some(&firefox)).is_none());
    assert_eq!(
        user.plan_upgrade(None).expect("sistema completo").argv,
        ["/usr/bin/sudo", "-n", "/usr/bin/pacman", "-Syu", "--noconfirm"]
    );
    let batch = user.plan_upgrade_commands(std::slice::from_ref(&firefox));
    assert_eq!(batch.len(), 1);
    assert_eq!(
        batch[0].argv,
        ["/usr/bin/sudo", "-n", "/usr/bin/pacman", "-Syu", "--noconfirm"]
    );
    assert!(user.plan_upgrade_commands(&[]).is_empty());

    assert_eq!(
        user.plan_install(&PackageRef::new("firefox", PackageKind::SystemPackage))
            .expect("instalar")
            .argv,
        [
            "/usr/bin/sudo",
            "-n",
            "/usr/bin/pacman",
            "-S",
            "--noconfirm",
            "--",
            "firefox"
        ]
    );
    assert_eq!(
        user.plan_uninstall(&firefox).expect("desinstalar").argv,
        [
            "/usr/bin/sudo",
            "-n",
            "/usr/bin/pacman",
            "-R",
            "--noconfirm",
            "--",
            "firefox"
        ]
    );

    let root = PacmanProvider::with_privileges(
        locator(&[("pacman", "/usr/bin/pacman")]),
        SharedRunner::new(),
        true,
    );
    assert_eq!(
        root.plan_upgrade(None).expect("plan como root").argv,
        ["/usr/bin/pacman", "-Syu", "--noconfirm"]
    );
}

#[test]
fn pacman_search_and_details_parse_the_query_output() {
    let runner = SharedRunner::new();
    runner.set(
        &["pacman", "-Ss", "--", "vim"],
        Script::ok(
            "extra/gvim 9.1.0866-1\n    vi Improved with GTK version of gvim\n\
             extra/vim 9.1.0866-1\n    Vi Improved, a highly configurable, improved version of the vi text editor\n\
             core/vim-runtime 9.1.0866-1\n    Vi Improved runtime files\n",
        ),
    );
    runner.set(
        &["pacman", "-Qi", "--", "vim"],
        Script::ok(
            "Name            : vim\nVersion         : 9.1.0866-1\n\
             Description     : Vi Improved, a highly configurable, improved version of the vi text editor\n\
             Architecture    : x86_64\nURL             : https://www.vim.org/\n\
             Depends On      : gpm  libffi  libnsl  libtinfo.so=6-64\nInstalled Size  : 3.56 MiB\n",
        ),
    );
    runner.set(
        &["pacman", "-Qi", "--", "base"],
        Script::ok("Name            : base\nDescription     : Base group\nDepends On      : None\n"),
    );
    let provider = PacmanProvider::with_privileges(
        locator(&[("pacman", "/usr/bin/pacman")]),
        runner,
        false,
    );

    let found = provider.search("vim").expect("búsqueda");
    assert_eq!(remote_names(&found), ["gvim", "vim", "vim-runtime"]);
    assert_eq!(found[1].version, "9.1.0866-1");
    assert!(found[1].summary.starts_with("Vi Improved"));

    let vim = InstalledPackage::new(
        "vim",
        "9.1.0866-1",
        ProviderId::pacman(),
        PackageKind::SystemPackage,
    );
    let details = provider.details(&vim).expect("ficha");
    assert_eq!(
        details.summary,
        "Vi Improved, a highly configurable, improved version of the vi text editor"
    );
    assert_eq!(details.homepage.as_deref(), Some("https://www.vim.org/"));
    // `Installed Size` no se cuela en las dependencias.
    assert_eq!(details.dependencies, ["gpm", "libffi", "libnsl"]);

    // `None` significa "sin dependencias", no un paquete llamado None.
    let base = InstalledPackage::new(
        "base",
        "3-2",
        ProviderId::pacman(),
        PackageKind::SystemPackage,
    );
    assert!(provider.details(&base).expect("ficha").dependencies.is_empty());
}

#[test]
fn flatpak_lists_applications_with_their_installation() {
    let runner = SharedRunner::new();
    runner.set(
        &[
            "flatpak",
            "list",
            "--app",
            "--columns",
            "application,version,description,installation",
        ],
        Script::ok(fixture("linux-flatpak-list.txt")),
    );
    let provider = FlatpakProvider::new(locator(&[("flatpak", "/usr/bin/flatpak")]), runner);

    let packages = provider.installed().expect("inventario de Flatpak");
    assert_eq!(
        names(&packages),
        [
            "com.spotify.Client",
            "md.obsidian.Obsidian",
            "org.mozilla.firefox",
            "org.remmina.Remmina"
        ]
    );
    assert!(
        packages
            .iter()
            .all(|package| package.kind == PackageKind::Flatpak)
    );
    assert_eq!(packages[2].location.as_deref(), Some("user"));
    assert_eq!(packages[3].location.as_deref(), Some("system"));
    assert_eq!(packages[2].summary, "Firefox web browser");
    assert_eq!(packages[2].version, "135.0");
}

#[test]
fn flatpak_upgrades_cross_remote_ls_with_the_installed_versions() {
    let runner = SharedRunner::new();
    runner.set(
        &[
            "flatpak",
            "list",
            "--app",
            "--columns",
            "application,version,description,installation",
        ],
        Script::ok(fixture("linux-flatpak-list.txt")),
    );
    runner.set(
        &[
            "flatpak",
            "remote-ls",
            "--updates",
            "--app",
            "--columns",
            "application,version",
        ],
        Script::ok(
            "md.obsidian.Obsidian\t1.7.7\norg.mozilla.firefox\t136.0\norg.remmina.Remmina\t1.4.38\n",
        ),
    );
    let provider = FlatpakProvider::new(locator(&[("flatpak", "/usr/bin/flatpak")]), runner);

    let upgrades = provider.upgrades().expect("actualizaciones");
    // obsidian ya está en 1.7.7: no es una actualización.
    assert_eq!(
        upgrade_names(&upgrades),
        ["org.mozilla.firefox", "org.remmina.Remmina"]
    );
    assert_eq!(upgrades[0].installed_version, "135.0");
    assert_eq!(upgrades[0].available_version, "136.0");
    assert_eq!(upgrades[0].kind, PackageKind::Flatpak);
}

#[test]
fn flatpak_plans_never_use_sudo_and_follow_the_installation() {
    let provider =
        FlatpakProvider::new(locator(&[("flatpak", "/usr/bin/flatpak")]), SharedRunner::new());
    let user = InstalledPackage::new(
        "org.mozilla.firefox",
        "135.0",
        ProviderId::flatpak(),
        PackageKind::Flatpak,
    )
    .with_location(Some("user".to_owned()));
    let system = InstalledPackage::new(
        "org.remmina.Remmina",
        "1.4.37",
        ProviderId::flatpak(),
        PackageKind::Flatpak,
    )
    .with_location(Some("system".to_owned()));

    let install = provider
        .plan_install(&PackageRef::new("org.mozilla.firefox", PackageKind::Flatpak))
        .expect("instalar");
    assert_eq!(
        install.argv,
        [
            "/usr/bin/flatpak",
            "install",
            "--user",
            "-y",
            "flathub",
            "org.mozilla.firefox"
        ]
    );
    assert!(install.allocate_pty);
    assert!(
        !install.argv.iter().any(|argument| argument == "sudo"),
        "flatpak pide polkit, no sudo"
    );

    assert_eq!(
        provider.plan_upgrade(Some(&user)).expect("actualizar").argv,
        ["/usr/bin/flatpak", "update", "--user", "-y", "org.mozilla.firefox"]
    );
    assert_eq!(
        provider
            .plan_upgrade(Some(&system))
            .expect("actualizar sistema")
            .argv,
        ["/usr/bin/flatpak", "update", "-y", "org.remmina.Remmina"]
    );
    assert_eq!(
        provider.plan_upgrade(None).expect("todo").argv,
        ["/usr/bin/flatpak", "update", "-y"]
    );
    assert_eq!(
        provider.plan_uninstall(&user).expect("desinstalar").argv,
        [
            "/usr/bin/flatpak",
            "uninstall",
            "--user",
            "-y",
            "org.mozilla.firefox"
        ]
    );
    assert_eq!(
        provider.plan_uninstall(&system).expect("desinstalar").argv,
        ["/usr/bin/flatpak", "uninstall", "-y", "org.remmina.Remmina"]
    );
    assert_eq!(
        provider.plan_upgrade_commands(std::slice::from_ref(&user)).len(),
        1
    );
    assert!(provider.plan_upgrade_commands(&[]).is_empty());
}

#[test]
fn flatpak_search_and_details_parse_flatpak_output() {
    let runner = SharedRunner::new();
    runner.set(
        &[
            "flatpak",
            "search",
            "--columns",
            "application,version,description",
            "firefox",
        ],
        Script::ok("org.mozilla.firefox\t136.0\tFirefox web browser\n"),
    );
    runner.set(
        &["flatpak", "info", "org.mozilla.firefox"],
        Script::ok(
            "Ref: app/org.mozilla.firefox/x86_64/stable\nID: org.mozilla.firefox\n\
             Branch: stable\nVersion: 135.0\nLicense: MPL-2.0\nOrigin: flathub\n\
             Installation: user\nInstalled Size: 268.4 MB\n\n    \
             Firefox is a popular open source web browser.\n",
        ),
    );
    let provider = FlatpakProvider::new(locator(&[("flatpak", "/usr/bin/flatpak")]), runner);

    let found = provider.search("firefox").expect("búsqueda");
    assert_eq!(remote_names(&found), ["org.mozilla.firefox"]);
    assert_eq!(found[0].summary, "Firefox web browser");

    // `--columns` no admite `--`, así que una consulta que empieza por `-` se rechaza.
    assert!(provider.search("-v firefox").is_err());

    let firefox = InstalledPackage::new(
        "org.mozilla.firefox",
        "135.0",
        ProviderId::flatpak(),
        PackageKind::Flatpak,
    );
    let details = provider.details(&firefox).expect("ficha");
    assert_eq!(
        details.summary,
        "Firefox is a popular open source web browser."
    );
    assert_eq!(details.location.as_deref(), Some("user"));
}

#[test]
fn every_linux_read_runs_under_the_c_locale() {
    let recorder = Recorder::new();
    let apt = AptProvider::with_privileges(apt_locator(), recorder.clone(), false);
    let dnf = DnfProvider::with_privileges(
        locator(&[("dnf", "/usr/bin/dnf"), ("rpm", "/usr/bin/rpm")]),
        recorder.clone(),
        false,
    );
    let pacman = PacmanProvider::with_privileges(
        locator(&[("pacman", "/usr/bin/pacman")]),
        recorder.clone(),
        false,
    );
    let flatpak = FlatpakProvider::new(
        locator(&[("flatpak", "/usr/bin/flatpak")]),
        recorder.clone(),
    );

    for provider in [
        &apt as &dyn PackageProvider,
        &dnf as &dyn PackageProvider,
        &pacman as &dyn PackageProvider,
        &flatpak as &dyn PackageProvider,
    ] {
        let _ = provider.installed();
        let _ = provider.upgrades();
        let _ = provider.search("vim");
    }

    let commands = recorder.commands();
    assert!(!commands.is_empty(), "se registraron lecturas");
    for command in commands {
        assert_eq!(
            command.environment.get("LC_ALL").map(String::as_str),
            Some("C"),
            "sin LC_ALL en {command:?}"
        );
        assert_eq!(
            command.environment.get("LANG").map(String::as_str),
            Some("C"),
            "sin LANG en {command:?}"
        );
        assert!(
            !command.allocate_pty,
            "una lectura no abre PTY: {command:?}"
        );
        assert!(
            !command.argv.iter().any(|argument| argument == "-c"
                || argument == "-lc"),
            "ninguna lectura pasa por un shell: {command:?}"
        );
    }
}

#[test]
fn homebrew_without_casks_only_reads_formulae() {
    let runner = SharedRunner::new();
    runner.set(&["brew", "--version"], Script::ok("Homebrew 4.4.0\n"));
    runner.set(
        &["brew", "list", "--formula", "--versions"],
        Script::ok("wget 1.25.0\n"),
    );
    runner.set(
        &["brew", "search", "--formula", "--", "wget"],
        Script::ok("wget\nwget2\n"),
    );
    let provider = HomebrewProvider::with_casks(
        locator(&[("brew", "/home/linuxbrew/.linuxbrew/bin/brew")]),
        runner.clone(),
        false,
    );

    let packages = provider.installed().expect("solo fórmulas");
    assert_eq!(names(&packages), ["wget"]);
    assert!(
        packages
            .iter()
            .all(|package| package.kind == PackageKind::Formula)
    );

    let found = provider.search("wget").expect("búsqueda de fórmulas");
    assert_eq!(remote_names(&found), ["wget", "wget2"]);
    assert!(
        found
            .iter()
            .all(|package| package.kind == PackageKind::Formula)
    );

    // Linuxbrew no tiene casks: ni se listan ni se planifican.
    assert!(
        !runner
            .ran()
            .iter()
            .any(|argv| argv.iter().any(|argument| argument == "--cask"))
    );
    assert!(
        provider
            .plan_install(&PackageRef::new("firefox", PackageKind::Cask))
            .is_none()
    );
    assert!(
        provider
            .plan_install(&PackageRef::new("wget", PackageKind::Formula))
            .is_some()
    );
}

#[test]
fn allowlisted_shell_runner_accepts_bash_lc_and_rejects_a_tampered_script() {
    let official = CurlCatalog::entries()
        .into_iter()
        .find(|entry| entry.id == "rustup")
        .expect("rustup en el catálogo");
    let runner = SharedRunner::new();
    runner.set(&["/bin/bash", "-lc", official.command.as_str()], Script::ok(""));
    let shell = AllowlistedShellRunner::new(CurlCatalog::commands(), runner.clone());

    let accepted = shell.collect(&PlannedCommand::new(
        vec![
            "/bin/bash".to_owned(),
            "-lc".to_owned(),
            official.command.clone(),
        ],
        "instalar rustup",
    ));
    assert_eq!(accepted.failure, None);
    assert_eq!(runner.ran().len(), 1);

    // El mismo script adulterado nunca llega al intérprete.
    let tampered = shell.collect(&PlannedCommand::new(
        vec![
            "/bin/bash".to_owned(),
            "-lc".to_owned(),
            format!("{}; rm -rf /", official.command),
        ],
        "instalar rustup",
    ));
    assert_eq!(
        tampered.failure,
        Some(AllowlistedShellRunner::<SharedRunner>::REJECTED.to_owned())
    );

    // Tampoco otro intérprete, otro flag ni un argv con argumentos de más.
    for argv in [
        vec!["/bin/dash".to_owned(), "-lc".to_owned(), official.command.clone()],
        vec!["/bin/bash".to_owned(), "-c".to_owned(), official.command.clone()],
        vec![
            "/bin/bash".to_owned(),
            "-lc".to_owned(),
            official.command.clone(),
            "extra".to_owned(),
        ],
    ] {
        let rejected = shell.collect(&PlannedCommand::new(argv, "no"));
        assert_eq!(
            rejected.failure,
            Some(AllowlistedShellRunner::<SharedRunner>::REJECTED.to_owned())
        );
    }
    assert_eq!(runner.ran().len(), 1, "solo corrió el comando legítimo");
}

/// `default_shell` sólo puede devolver un intérprete de la lista blanca y en Linux, `bash` o `sh`.
#[test]
fn default_shell_is_a_supported_login_shell() {
    let shell = default_shell();
    assert!(matches!(shell, "/bin/zsh" | "/bin/bash" | "/bin/sh"));
    if cfg!(target_os = "macos") {
        assert_eq!(shell, "/bin/zsh");
    } else if Path::new("/bin/bash").exists() {
        assert_eq!(shell, "/bin/bash");
    } else {
        assert_eq!(shell, "/bin/sh");
    }
}

#[test]
fn provider_catalog_for_macos_keeps_the_v1_2_list() {
    let providers = ProviderCatalog::make_for_platform(
        true,
        BinaryLocator::default(),
        ProcessCommandRunner::default(),
    );
    assert_eq!(
        providers
            .iter()
            .map(|provider| provider.id())
            .collect::<Vec<_>>(),
        [
            ProviderId::homebrew(),
            ProviderId::npm(),
            ProviderId::pnpm(),
            ProviderId::bun(),
            ProviderId::cargo(),
        ]
    );
}

#[test]
fn provider_catalog_for_linux_only_announces_installed_managers() {
    let directory = tempfile::tempdir().expect("tempdir");
    for binary in ["apt", "dnf", "flatpak", "brew"] {
        executable_in(directory.path(), binary);
    }
    let locator = BinaryLocator::new(vec![directory.path().to_string_lossy().into_owned()]);
    let providers =
        ProviderCatalog::make_for_platform(false, locator, ProcessCommandRunner::default());

    // `pacman` no está instalado en esta máquina simulada: no aparece.
    assert_eq!(
        providers
            .iter()
            .map(|provider| provider.id())
            .collect::<Vec<_>>(),
        [
            ProviderId::apt(),
            ProviderId::dnf(),
            ProviderId::flatpak(),
            ProviderId::homebrew(),
            ProviderId::npm(),
            ProviderId::pnpm(),
            ProviderId::bun(),
            ProviderId::cargo(),
        ]
    );

    // Sin ningún gestor nativo, Linux sigue teniendo los cuatro multiplataforma.
    let bare = ProviderCatalog::make_for_platform(
        false,
        BinaryLocator::default(),
        ProcessCommandRunner::default(),
    );
    assert_eq!(
        bare.iter()
            .map(|provider| provider.id())
            .collect::<Vec<_>>(),
        [
            ProviderId::npm(),
            ProviderId::pnpm(),
            ProviderId::bun(),
            ProviderId::cargo(),
        ]
    );
}
