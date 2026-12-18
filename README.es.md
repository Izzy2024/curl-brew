# Curlbrew

[English](README.md) · **Español**

App nativa de macOS **y CLI interactivo de terminal** para ver y administrar **Homebrew, npm, pnpm, bun y cargo**, y para lanzar instaladores oficiales por `curl` con el comando a la vista.

La idea es la de [BrewUI](https://github.com/Homebrew/brewui): una ventana para quien no quiere vivir en la terminal, **sin esconder qué se va a ejecutar**. Cada acción muestra el comando exacto y pide confirmación antes de correrlo.

El código es independiente. BrewUI es AGPL y este proyecto no reutiliza su código.

Curlbrew 1.2.0 está escrito en **Rust** con la interfaz renderizada por GPU mediante [Rune](https://github.com/anomalyco/rune). Todo el workspace compila con `#![forbid(unsafe_code)]`, y el ejecutor de comandos, el ordenado, el parser de progreso y la validación de actualizaciones son Rust puro y comprobable, sin ningún shell de por medio.

Más documentación: [DOCUMENTATION.md](DOCUMENTATION.md) · [CONTRIBUTING.md](CONTRIBUTING.md) · [CHANGELOG.md](CHANGELOG.md)

<p align="center">
  <img src="Resources/AppIcon.png" width="128" alt="Icono de Curlbrew">
</p>

## Requisitos

- macOS 14 (Sonoma) o posterior
- **Apple Silicon** (M1–M5). El binario es arm64; no hay slice Intel.
- Para compilar desde código fuente: toolchain de Rust (`rustup`; esta máquina compila con rustc 1.100).
- Para el CLI interactivo (`curlbrew`): Node.js 20.11+ (`brew install node`) y una terminal compatible con el protocolo gráfico de Kitty (Ghostty, kitty, WezTerm, iTerm2 o Rex) para el renderizado en píxeles; en otras terminales degrada automáticamente a vista de texto/celdas.

## Versión CLI (`curlbrew`)

Curlbrew incluye una interfaz gráfica de terminal hecha con TypeScript, React 18 y [`@zenbu-labs/pixel`](https://www.npmjs.com/package/@zenbu-labs/pixel), conectada por NDJSON al mismo motor Rust `#![forbid(unsafe_code)]` (`crates/curlbrew-engine`) para conservar exactamente las mismas garantías de seguridad que la app de escritorio.

### Instalar el CLI

```bash
git clone https://github.com/Izzy2024/curl-brew.git
cd curl-brew
./Scripts/install-cli.sh
```

Compila `curlbrew-engine` (release) y `cli/`, los instala en `~/.curlbrew-cli` y crea el enlace `~/.local/bin/curlbrew` sin necesidad de `sudo`. Para desinstalarlo: `./Scripts/install-cli.sh --uninstall`.

### Uso del CLI

```bash
curlbrew              # interfaz gráfica interactiva en terminal
curlbrew --demo       # catálogo de ejemplo; no lee ni modifica nada
curlbrew --dry-run    # inventario real; simula sin ejecutar comandos
curlbrew --plain      # resumen en texto plano de gestores, updates y curl
curlbrew --json       # inventario y actualizaciones en JSON
curlbrew --export     # manifiesto JSON determinista con inventario y comandos de reinstalación seguros
```

`--export` incluye gestores y paquetes ordenados, instaladores oficiales detectados y comandos de reinstalación sin shell (por ejemplo `brew install --formula -- jq`, `npm install --global -- <pkg>` o `cargo install --locked -- <tool>`). Omite nombres inseguros y cualquier paquete con resumen `Origen: …` (instalaciones locales o git de Cargo), para no reinstalar por nombre algo que no vino del registro.

### Atajos del CLI

| Tecla | Acción |
| --- | --- |
| `↑↓` / `jk` | Moverse entre gestores o paquetes |
| `→` / `Enter` / `Tab` | Cambiar entre barra lateral y lista |
| `r` | Volver a buscar **actualizaciones de dependencias** (cabecera principal) |
| `v` | Comprobar **versión de Curlbrew CLI** en GitHub Releases (pie de barra lateral) |
| `/` · `f` · `s` · `t` | Buscar · solo updates · cambiar orden · filtrar tipo |
| `u` · `U` · `i` · `⌫` | Actualizar · actualizar todo · instalar remoto · desinstalar (doble pulsación con comando exacto a la vista) |
| `Espacio` · `m` · `M` | Marcar/desmarcar paquetes para actualización múltiple · limpiar selección; `u` con selección usa `Action::UpgradeSelected` verificada por el motor |
| `c` · `e` · `o` | Copiar comando · copiar error (y comandos sugeridos) · abrir web/docs |
| `l` · `L` · `C` · `x` | Mostrar/ocultar registro · copiar log · limpiar log · detener operación |
| `+` / `-` / `0` | Aumentar / reducir / restablecer tamaño de letra |
| `q` / `Ctrl+C` | Salir |

## Instalar

Descarga el instalador desde [Releases](../../releases), ábrelo y arrastra **Curlbrew** a la carpeta **Applications**.

La firma es **ad-hoc**, no notarizada: no hay cuenta de desarrollador Apple. La primera vez macOS pedirá confirmación. Abre con **clic derecho → Abrir**, o quita la cuarentena:

```bash
xattr -dr com.apple.quarantine /Applications/Curlbrew.app
```

## Actualizaciones de la app

Un push a `main` no actualiza a quien ya tenga Curlbrew instalado. La copia instalada solo cambia cuando existe una [release](https://github.com/Izzy2024/curl-brew/releases/latest) con un tag `vX.Y.Z` mayor que el suyo, más el asset `Curlbrew-X.Y.Z.zip`.

La validación es la misma que usaban las versiones Swift, así que una 0.3.x instalada se actualiza a la 1.0.0 sin reinstalar a mano: las releases se leen de `releases/latest`, los borradores y prereleases se ignoran, el tag debe ser `v` seguido de exactamente tres números, y el asset debe ser el zip de la release **de este repositorio** — su URL se comprueba carácter a carácter, sin userinfo, ni query, ni fragmento.

### Si ya la tienes en Applications

1. Abre **Curlbrew** desde `/Applications`, no desde la carpeta de descargas. Si macOS la abrió en cuarentena, muévela a Applications y ábrela desde ahí.
2. Al arrancar comprueba la última release. También está **Buscar actualización** en la barra de herramientas y en Overview.
3. Si hay una versión más nueva, el botón pasa a ser **Actualizar a X.Y.Z**. La hoja muestra la URL del zip.
4. **Actualizar** descarga ese zip, verifica su digest SHA-256 si la release publica uno, comprueba que contiene `Curlbrew.app` con identificador `app.curlbrew.macos`, ejecutable `Curlbrew` y esa versión, en arm64, reemplaza la copia en marcha y la reabre.

El registro de abajo anota los comandos (`ditto`, `lipo`, `codesign`, `xattr`). Si GitHub todavía no tiene releases, el aviso dice que no se ha publicado ninguna versión.

### Cómo publicarla

El cambio debe estar en el commit al que etiquetas. Después:

```bash
git tag v1.0.0
git push origin v1.0.0
```

El tag debe ser `v` más tres números (`v1.0.0`). Ni `v1.0` ni `v1.0.0-beta` disparan el workflow ni los ofrece la app. El número debe ser mayor que el de las copias instaladas: `0.10.0` es mayor que `0.9.0`.

Eso lanza `.github/workflows/release.yml` en un Mac arm64. El workflow corre la suite de tests, compila con `CURLBREW_VERSION` igual al tag, firma la app y publica la release, incluyendo el `Curlbrew-1.0.0.zip` que descarga el botón **Actualizar**.

La versión del bundle sale del tag. En local, `make app` toma la versión del último tag de git (`v0.3.1` da `0.3.1`). Para probar otro número: `CURLBREW_VERSION=1.0.0 make app`.

La firma sigue siendo ad-hoc. Quien recibe la actualización confía en la release de este repositorio, no en una notarización de Apple.

## Compilar desde código fuente

```bash
git clone https://github.com/Izzy2024/curl-brew.git
cd curl-brew

make test     # cargo test --workspace
make clippy   # cargo clippy --workspace --all-targets -- -D warnings
make engine   # compila curlbrew-engine en release (backend NDJSON del CLI)
make app      # compila y firma Curlbrew.app
make snap     # regenera las capturas headless de la UI

cd cli && npm install && npm run build && npm test

open Curlbrew.app
```

Las compilaciones usan siempre un `CARGO_TARGET_DIR` bajo `/tmp` (el Makefile usa `/tmp/curlbrew-build` por defecto). La carpeta del proyecto puede vivir en un volumen que estampa metadatos Finder sobre los directorios de build, y `codesign` rechaza bundles que se queden ahí; `/tmp` es un volumen normal y además evita que varios checkouts en paralelo peleen por un mismo target.

La interfaz la renderiza Rune (`rune`, `rune-kit`, `rune-mac`): vistas dibujadas por GPU, sin proyecto Xcode ni SwiftUI. Las mismas pantallas se prueban en modo headless — sin abrir ventana — con el `Runtime` de Rune, sus snapshots y sus APIs de accesibilidad.

## App de escritorio (Rune)

La ventana incluye selector de tema **Sistema / Claro / Oscuro** en la barra superior (persistido en `~/.config/curlbrew/preferences.json`), botones **Abrir web** y **Mostrar en Finder** en las fichas de paquetes e instaladores, y en la sección **Instaladores** un buscador con filtro de estado **Todos / Instalados / Disponibles**. Los gestores aparecen con su icono propio, incluido el nuevo icono de `cargo`.

## Qué administra

| Gestor | Inventario | Buscar / instalar / quitar / actualizar |
| --- | --- | --- |
| Homebrew | fórmulas y casks | sí, vía `brew` con argumentos, sin shell |
| npm | paquetes globales | sí |
| pnpm | paquetes globales | sí. En conversación, "pmp" es pnpm |
| bun | `~/.bun/install/global/package.json` | sí, siempre con `--global` |
| cargo | herramientas instaladas con `cargo install --list` (`PackageKind::Tool`) | sí: `cargo install --locked -- <name>` y `cargo uninstall -- <name>`. Actualizaciones vía índice sparse oficial `https://index.crates.io`, con bloqueo de dependency confusion en locales/git |

Los instaladores por `curl` solo corren si el texto coincide con la allowlist de `CurlCatalog`. Eso incluye Magpie (`curl -fsSL https://usemagpie.ai/install.sh | sh`): la app queda en `/Applications/magpie.app` o `~/Applications/magpie.app`, y el comando en `~/.local/bin/magpie`. Quitarla usa el mismo script con `--uninstall` y deja `~/.config/magpie` en su sitio. La allowlist incluye además **Starship** (`curl -sS https://starship.rs/install.sh | sh`), **mise** (`curl https://mise.run | sh`) y **Zed** (`curl -f https://zed.dev/install.sh | sh`), cada uno con sus rutas de sonda y documentación oficial.

Cargo nunca envía a crates.io ni actualiza por nombre los paquetes instalados desde ruta local o git (`Origen: …`); además, una instalación estable no propone pre-releases y solo se aceptan nombres del alfabeto de crate (`[A-Za-z0-9_-]`).

Un nombre de paquete no puede ser un flag (`--force`) y se pasa como argumento, nunca dentro de una cadena de shell.

No se usa `bun outdated --global`: en macOS sube por los directorios padre y lista un proyecto que no es el global.

## Actualizaciones primero

La lista de cada gestor abre ordenada **actualizaciones primero**: lo que tiene versión nueva queda arriba, en su propia sección con contador, y el resto debajo en "Up to date". Sin rebuscar entre cientos de paquetes.

- **Overview** lista todas las actualizaciones pendientes, agrupadas por gestor, con `instalada → disponible` y un botón por paquete. También hay "Actualizar todo" por gestor. La barra lateral y los badges de Overview muestran el total.
- Filtros de la barra: **Solo actualizaciones**, **Orden** (actualizaciones primero, nombre, versión) y **Tipo** (fórmula, cask, global).
- La búsqueda mira nombre y resumen. Cambiar de gestor reinicia los filtros para que la lista nunca quede vacía.

El ordenado vive en `crates/curlbrew-core/src/ordering.rs` y se prueba sin UI en `crates/curlbrew-core/tests/core_tests.rs`, con propiedades `proptest` incluidas. La comparación de versiones es numérica por componente: `1.10.0` es mayor que `1.9.2`.

## Seguridad

Nada corre a ciegas:

- Todo el workspace compila con `#![forbid(unsafe_code)]`: cero `unsafe`, en todos los crates.
- Los comandos se construyen como `argv`, sin `zsh -c`. `ProcessCommandRunner` se niega a lanzar un shell y jamás interpreta un nombre de paquete como tal.
- Los comandos de gestores corren dentro de un directorio privado `0700` del usuario, para que una herramienta que suba buscando `package.json` o `.npmrc` no llegue a tu proyecto.
- Los instaladores por `curl` pasan por `AllowlistedShellRunner`, que solo acepta las líneas exactas de `CurlCatalog`; cualquier otro script se rechaza antes de lanzarlo.
- Antes de correr, una hoja de confirmación obligatoria muestra el comando completo, con opción de copiarlo.
- Las operaciones se pueden **detener**; el registro de abajo muestra barras de progreso de descarga en vivo (en el log y en la UI) e incluye **Copiar** y **Limpiar**.
- El feed de actualizaciones valida el payload de la release, el nombre del zip, su URL exacta y la identidad del bundle; el digest SHA-256, cuando existe, se comprueba antes de reemplazar la app.
- La interfaz de Rune se ejercita con tests headless (snapshots, árboles de vistas, `accessibility_json()`), así que el propio diálogo de confirmación está cubierto sin abrir ventana.

## Estructura

```
crates/
  curlbrew-core/        modelos, localizador de binarios, ejecutor argv (PTY), orden, progreso, feed de updates
  curlbrew-providers/    Homebrew, npm, pnpm, bun, cargo y el catálogo allowlist de instaladores curl
  curlbrew-engine/       motor NDJSON sobre stdin/stdout para exponer core + providers al CLI
  curlbrew-app/          interfaz de escritorio Rune y AppModel
cli/                     CLI interactivo en TypeScript + React 18 + @zenbu-labs/pixel
Tests/Fixtures/          salida real de cada CLI, capturada
Scripts/                 package-app.sh, package-dmg.sh, install-cli.sh
.github/workflows/       release.yml publica una release al etiquetar vX.Y.Z
Resources/               icono de la app (`AppIcon.png`), logo incrustado (`AppLogo.png`) y fondo opcional (`AppBackground.png`)
docs/                    planes de arquitectura, baseline Swift y pin de Rune
Sources/, Tests/         fuentes Swift conservadas como referencia 1:1 del port
```

| Módulo | Responsabilidad |
| --- | --- |
| `curlbrew-core` | `InstalledPackage`, `PackageUpgrade`, `PackageOrdering`, `VersionText`, `BinaryLocator`, `ProcessCommandRunner` (PTY + `CancelToken`), `ProgressParser`, `AppUpdateFeed`, `UpgradeBatch` |
| `curlbrew-providers` | un `PackageProvider` por gestor (incluido `CargoProvider`); `ProviderCatalog`; `CurlCatalog` con `AllowlistedShellRunner` para los instaladores oficiales |
| `curlbrew-engine` | servidor NDJSON con re-planificación y verificación `expected_commands` en servidor (incluida `Action::UpgradeSelected`), progreso en vivo y `CancelToken` |
| `curlbrew-app` | `RootView` (barra lateral), `Overview`, `ProviderBrowser`, `InstallerBrowser`, `LogView`, `ConfirmDialog`, `InstallDialog`, `AppUpdateDialog`, `AppModel` (estado y operaciones) |
| `cli/` | TUI en `@zenbu-labs/pixel` + React 18 (barra dot-matrix de progreso, multi-selección con `Espacio`/`m`/`M`, errores copiables, registro en vivo, `--demo`/`--dry-run`/`--plain`/`--json`/`--export`, comprobador de versión CLI) |

El port a Rust se escribió 1:1 contra las fuentes Swift que siguen bajo `Sources/` como referencia; `docs/migration/baseline.md` captura la línea de partida. La arquitectura, el modelo de concurrencia y el plan de tests están documentados en [DOCUMENTATION.md](DOCUMENTATION.md).

## Arte e identidad visual

El icono de la app (`Resources/AppIcon.png`), el emblema interno (`Resources/AppLogo.png`) y la ilustración de fondo opcional (`Resources/AppBackground.png`, activable o desactivable desde el botón **Fondo** de la barra superior y guardada en `~/.config/curlbrew/preferences.json`) son recursos propios de Curlbrew.

## Licencia

MIT. Ver [LICENSE](LICENSE).
