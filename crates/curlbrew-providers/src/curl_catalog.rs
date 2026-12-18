//! Allowlisted `curl` installers and their presence probes.
//!
//! Ports `Sources/CellarProviders/CurlCatalog.swift`. Every installer keeps the exact official
//! one-line command; [`CurlCatalog::plan`] refuses anything that is not byte-identical to it, and
//! [`AllowlistedShellRunner`] refuses to hand any other script to the shell.

use crate::support::{ToolCommand, first_line};
use curlbrew_core::{CancelToken, CommandRunning, Locating, OperationEvent, PlannedCommand};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// One tool that is installed by piping an official `curl` script into a shell.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct CurlInstaller {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub command: String,
    pub docs_url: String,
    pub binary: Option<String>,
    pub home_relative_file: Option<String>,
    /// Absolute paths, or paths starting with `~/`, checked before `binary`.
    pub probe_paths: Vec<String>,
    pub uninstall_command: Option<String>,
}

/// Whether a [`CurlInstaller`] was found on disk.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CurlPresence {
    Missing,
    Installed {
        path: String,
        version: Option<String>,
    },
}

/// An installer paired with its detected presence.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CurlInstallerStatus {
    pub installer: CurlInstaller,
    pub presence: CurlPresence,
}

impl CurlInstallerStatus {
    pub fn id(&self) -> &str {
        &self.installer.id
    }
}

/// The closed catalog of official installers.
pub struct CurlCatalog;

impl CurlCatalog {
    /// Every installer, in catalog order.
    pub fn entries() -> Vec<CurlInstaller> {
        vec![
            CurlInstaller {
                id: "homebrew".to_owned(),
                name: "Homebrew".to_owned(),
                summary: "Gestor de paquetes del sistema en macOS.".to_owned(),
                command: r#"/bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)""#.to_owned(),
                docs_url: "https://brew.sh".to_owned(),
                binary: Some("brew".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "bun".to_owned(),
                name: "Bun".to_owned(),
                summary: "Runtime y gestor de paquetes JavaScript.".to_owned(),
                command: "curl -fsSL https://bun.com/install | bash".to_owned(),
                docs_url: "https://bun.sh/docs/installation".to_owned(),
                binary: Some("bun".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "pnpm".to_owned(),
                name: "pnpm".to_owned(),
                summary: "Gestor de paquetes JavaScript con almacén compartido.".to_owned(),
                command: "curl -fsSL https://get.pnpm.io/install.sh | sh -".to_owned(),
                docs_url: "https://pnpm.io/installation".to_owned(),
                binary: Some("pnpm".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "nvm".to_owned(),
                name: "nvm".to_owned(),
                summary: "Varias versiones de Node.js por usuario. Es una función del shell, no un binario.".to_owned(),
                command: "curl -o- https://raw.githubusercontent.com/nvm-sh/nvm/v0.41.0/install.sh | bash".to_owned(),
                docs_url: "https://github.com/nvm-sh/nvm".to_owned(),
                home_relative_file: Some(".nvm/nvm.sh".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "rustup".to_owned(),
                name: "rustup".to_owned(),
                summary: "Instalador de Rust y Cargo.".to_owned(),
                command: "curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh".to_owned(),
                docs_url: "https://rustup.rs".to_owned(),
                binary: Some("rustup".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "uv".to_owned(),
                name: "uv".to_owned(),
                summary: "Gestor de Python y de herramientas pipx.".to_owned(),
                command: "curl -LsSf https://astral.sh/uv/install.sh | sh".to_owned(),
                docs_url: "https://docs.astral.sh/uv/getting-started/installation/".to_owned(),
                binary: Some("uv".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "deno".to_owned(),
                name: "Deno".to_owned(),
                summary: "Runtime de JavaScript y TypeScript.".to_owned(),
                command: "curl -fsSL https://deno.land/install.sh | sh".to_owned(),
                docs_url: "https://docs.deno.com/runtime/getting_started/installation/".to_owned(),
                binary: Some("deno".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "volta".to_owned(),
                name: "Volta".to_owned(),
                summary: "Versiones fijadas de Node, npm y pnpm por proyecto.".to_owned(),
                command: "curl https://get.volta.sh | bash".to_owned(),
                docs_url: "https://docs.volta.sh/guide/getting-started".to_owned(),
                binary: Some("volta".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "nix".to_owned(),
                name: "Nix".to_owned(),
                summary: "Gestor de paquetes declarativo y reproducible.".to_owned(),
                command: "curl --proto '=https' --tlsv1.2 -L https://nixos.org/nix/install | sh".to_owned(),
                docs_url: "https://nixos.org/download/".to_owned(),
                binary: Some("nix".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "sdkman".to_owned(),
                name: "SDKMAN!".to_owned(),
                summary: "Versiones de SDKs de la JVM. Es una función del shell, no un binario.".to_owned(),
                command: "curl -s \"https://get.sdkman.io\" | bash".to_owned(),
                docs_url: "https://sdkman.io/install".to_owned(),
                home_relative_file: Some(".sdkman/bin/sdkman-init.sh".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "magpie".to_owned(),
                name: "Magpie".to_owned(),
                summary: "Lo instala el curl de usemagpie.ai: magpie.app en /Applications (o en ~/Applications) y el comando en ~/.local/bin. Los ajustes quedan en ~/.config/magpie.".to_owned(),
                command: "curl -fsSL https://usemagpie.ai/install.sh | sh".to_owned(),
                docs_url: "https://usemagpie.ai".to_owned(),
                binary: Some("magpie".to_owned()),
                probe_paths: vec![
                    "/Applications/magpie.app/Contents/MacOS/magpie".to_owned(),
                    "~/Applications/magpie.app/Contents/MacOS/magpie".to_owned(),
                    "~/.local/bin/magpie".to_owned(),
                ],
                uninstall_command: Some(
                    "curl -fsSL https://usemagpie.ai/install.sh | sh -s -- --uninstall".to_owned(),
                ),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "starship".to_owned(),
                name: "Starship".to_owned(),
                summary: "Prompt rápido y personalizable para cualquier shell.".to_owned(),
                command: "curl -sS https://starship.rs/install.sh | sh".to_owned(),
                docs_url: "https://starship.rs/guide/".to_owned(),
                binary: Some("starship".to_owned()),
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "mise".to_owned(),
                name: "mise".to_owned(),
                summary: "Gestor políglota de versiones de herramientas, entornos y tareas.".to_owned(),
                command: "curl https://mise.run | sh".to_owned(),
                docs_url: "https://mise.jdx.dev/getting-started.html".to_owned(),
                binary: Some("mise".to_owned()),
                probe_paths: vec!["~/.local/bin/mise".to_owned()],
                ..CurlInstaller::default()
            },
            CurlInstaller {
                id: "zed".to_owned(),
                name: "Zed".to_owned(),
                summary: "Editor de código nativo de alto rendimiento acelerado por GPU.".to_owned(),
                command: "curl -f https://zed.dev/install.sh | sh".to_owned(),
                docs_url: "https://zed.dev/docs/installation".to_owned(),
                binary: Some("zed".to_owned()),
                probe_paths: vec![
                    "/Applications/Zed.app/Contents/MacOS/zed".to_owned(),
                    "~/Applications/Zed.app/Contents/MacOS/zed".to_owned(),
                ],
                ..CurlInstaller::default()
            },
        ]
    }

    /// Every install and uninstall command, for [`AllowlistedShellRunner`].
    pub fn commands() -> HashSet<String> {
        Self::entries()
            .into_iter()
            .flat_map(|entry| [Some(entry.command), entry.uninstall_command])
            .flatten()
            .collect()
    }

    /// Install command for an entry that still matches the catalog exactly.
    pub fn plan(installer: &CurlInstaller) -> Option<PlannedCommand> {
        let known = Self::entries()
            .into_iter()
            .find(|entry| entry.id == installer.id)?;
        if known.command != installer.command || !is_safe_curl_line(&known.command) {
            return None;
        }
        Some(Self::shell(
            &known.command,
            format!("Ejecutar el instalador oficial de {}", known.name),
        ))
    }

    /// Uninstall command for an entry that still matches the catalog exactly.
    pub fn plan_uninstall(installer: &CurlInstaller) -> Option<PlannedCommand> {
        let known = Self::entries()
            .into_iter()
            .find(|entry| entry.id == installer.id)?;
        let command = known.uninstall_command.clone()?;
        if Some(&command) != installer.uninstall_command.as_ref() || !is_safe_curl_line(&command) {
            return None;
        }
        Some(Self::shell(
            &command,
            format!("Quitar {} con su desinstalador oficial", known.name),
        ))
    }

    /// Locates every installer through `probe_paths`, `home_relative_file` or `binary`.
    pub fn status<L, R>(locator: &L, runner: &R, home: &str) -> Vec<CurlInstallerStatus>
    where
        L: Locating + ?Sized,
        R: CommandRunning + ?Sized,
    {
        let mut results = Vec::new();
        for entry in Self::entries() {
            if let Some(path) = Self::first_executable(&entry.probe_paths, home, is_executable) {
                let resolved = resolve(&path);
                let version = Self::bundle_version(&resolved);
                results.push(CurlInstallerStatus {
                    installer: entry,
                    presence: CurlPresence::Installed {
                        path: resolved,
                        version,
                    },
                });
                continue;
            }
            if let Some(relative) = &entry.home_relative_file {
                let path = Path::new(home).join(relative);
                let presence = if path.exists() {
                    CurlPresence::Installed {
                        path: path.to_string_lossy().into_owned(),
                        version: None,
                    }
                } else {
                    CurlPresence::Missing
                };
                results.push(CurlInstallerStatus {
                    installer: entry,
                    presence,
                });
                continue;
            }
            let Some(binary) = &entry.binary else {
                results.push(CurlInstallerStatus {
                    installer: entry,
                    presence: CurlPresence::Missing,
                });
                continue;
            };
            let Some(path) = locator.locate(binary) else {
                results.push(CurlInstallerStatus {
                    installer: entry,
                    presence: CurlPresence::Missing,
                });
                continue;
            };
            let result = runner.collect(&ToolCommand::make(
                path.clone(),
                &["--version"],
                format!("Versión de {}", entry.name),
            ));
            let version = result
                .succeeded()
                .then(|| first_line(&result.stdout))
                .filter(|version| !version.is_empty());
            results.push(CurlInstallerStatus {
                installer: entry,
                presence: CurlPresence::Installed { path, version },
            });
        }
        results
    }

    fn shell(command: &str, summary: String) -> PlannedCommand {
        PlannedCommand::new(
            vec![
                default_shell().to_owned(),
                "-lc".to_owned(),
                command.to_owned(),
            ],
            summary,
        )
        .with_working_directory(Some(home_directory()))
    }

    /// Expands a leading `~` or `~/` against `home`.
    pub fn expand_home(path: &str, home: &str) -> String {
        if path == "~" {
            return home.to_owned();
        }
        let Some(relative) = path.strip_prefix("~/") else {
            return path.to_owned();
        };
        Path::new(home)
            .join(relative)
            .to_string_lossy()
            .into_owned()
    }

    /// First path that `is_executable` accepts, after expanding `~`.
    pub fn first_executable(
        paths: &[String],
        home: &str,
        is_executable: impl Fn(&str) -> bool,
    ) -> Option<String> {
        paths.iter().find_map(|path| {
            let expanded = Self::expand_home(path, home);
            is_executable(&expanded).then_some(expanded)
        })
    }

    /// `CFBundleShortVersionString` for an executable inside `<Name>.app/Contents/MacOS`.
    pub fn bundle_version(executable_path: &str) -> Option<String> {
        let executable = PathBuf::from(resolve(executable_path));
        let macos = executable.parent()?;
        if macos.file_name()?.to_str()? != "MacOS" {
            return None;
        }
        let contents = macos.parent()?;
        if contents.file_name()?.to_str()? != "Contents" {
            return None;
        }
        let value = plist::Value::from_file(contents.join("Info.plist")).ok()?;
        let dictionary = value.into_dictionary()?;
        dictionary
            .get("CFBundleShortVersionString")?
            .as_string()
            .map(ToOwned::to_owned)
    }
}

/// A command is allowed only when it is one `curl` line with no line breaks.
fn is_safe_curl_line(command: &str) -> bool {
    command.contains("curl") && !command.contains('\n') && !command.contains('\r')
}

/// Login shell used to run the official installers: `zsh` on macOS (the platform default) and
/// `bash` on Linux, degrading to `sh` where `bash` is not installed. Any other interpreter is
/// refused by [`AllowlistedShellRunner`].
pub fn default_shell() -> &'static str {
    if cfg!(target_os = "macos") {
        return "/bin/zsh";
    }
    if Path::new("/bin/bash").exists() {
        "/bin/bash"
    } else {
        "/bin/sh"
    }
}

/// Home directory used as the working directory of catalog installers.
fn home_directory() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// Resolves symlinks, falling back to the original path when it cannot be resolved.
fn resolve(path: &str) -> String {
    std::fs::canonicalize(path).map_or_else(
        |_| path.to_owned(),
        |resolved| resolved.to_string_lossy().into_owned(),
    )
}

/// Mirrors `FileManager.default.isExecutableFile(atPath:)` for regular files.
fn is_executable(path: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Runs the login shell (`/bin/zsh`, `/bin/bash` or `/bin/sh`) with `-lc <script>` only when
/// `<script>` is in the catalog.
///
/// The interpreter is part of the check: a script that is byte-identical to an official one is
/// accepted under any of the three shells — the catalog commands are POSIX enough for all of
/// them — but a modified script, another interpreter or extra arguments are refused before
/// anything is spawned.
pub struct AllowlistedShellRunner<R: CommandRunning> {
    pub allowed: HashSet<String>,
    inner: R,
}

impl<R: CommandRunning> AllowlistedShellRunner<R> {
    /// Failure text shown when a script is not in the allowlist.
    pub const REJECTED: &'static str = "rechazado: el comando no está en la lista blanca";

    pub fn new(allowed: HashSet<String>, inner: R) -> Self {
        Self { allowed, inner }
    }

    /// `true` for the shells [`default_shell`] can pick on this platform.
    fn is_allowed_shell(executable: &str) -> bool {
        matches!(executable, "/bin/zsh" | "/bin/bash" | "/bin/sh")
    }
}

impl<R: CommandRunning> CommandRunning for AllowlistedShellRunner<R> {
    fn run_streaming(
        &self,
        command: &PlannedCommand,
        cancel: &CancelToken,
        on_event: &mut dyn FnMut(OperationEvent),
    ) {
        let script = command.argv.get(2).map(String::as_str).unwrap_or("");
        let valid = command.argv.len() == 3
            && Self::is_allowed_shell(&command.argv[0])
            && command.argv[1] == "-lc"
            && !script.contains('\n')
            && !script.contains('\r')
            && self.allowed.contains(script);
        if !valid {
            on_event(OperationEvent::Started);
            on_event(OperationEvent::Failed(Self::REJECTED.to_owned()));
            return;
        }
        self.inner.run_streaming(command, cancel, on_event);
    }
}
