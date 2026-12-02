# Curlbrew

[English](README.md) · **Español**

App nativa de macOS para ver y administrar **Homebrew, npm, pnpm y bun**, y para lanzar instaladores oficiales por `curl` con el comando a la vista.

La idea es la de [BrewUI](https://github.com/Homebrew/brewui): una ventana para quien no quiere vivir en la terminal, **sin esconder qué se va a ejecutar**. Cada acción muestra el comando exacto y pide confirmación antes de correrlo.

El código es independiente. BrewUI es AGPL y este proyecto no reutiliza su código.

Curlbrew 1.0.0 está escrito en **Rust** con la interfaz renderizada por GPU mediante [Rune](https://github.com/anomalyco/rune). Todo el workspace compila con `#![forbid(unsafe_code)]`, y el ejecutor de comandos, el ordenado, el parser de progreso y la validación de actualizaciones son Rust puro y comprobable, sin ningún shell de por medio.

Más documentación: [DOCUMENTATION.md](DOCUMENTATION.md) · [CONTRIBUTING.md](CONTRIBUTING.md) · [CHANGELOG.md](CHANGELOG.md)

<p align="center">
  <img src="Resources/AppIcon.png" width="128" alt="Icono de Curlbrew">
</p>

## Requisitos

- macOS 14 (Sonoma) o posterior
- **Apple Silicon** (M1–M5). El binario es arm64; no hay slice Intel.
- Para compilar desde código fuente: toolchain de Rust (`rustup`; esta máquina compila con rustc 1.100).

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
make app      # compila y firma Curlbrew.app
make snap     # regenera las capturas headless de la UI

open Curlbrew.app
```

Las compilaciones usan siempre un `CARGO_TARGET_DIR` bajo `/tmp` (el Makefile usa `/tmp/curlbrew-build` por defecto). La carpeta del proyecto puede vivir en un volumen que estampa metadatos Finder sobre los directorios de build, y `codesign` rechaza bundles que se queden ahí; `/tmp` es un volumen normal y además evita que varios checkouts en paralelo peleen por un mismo target.

La interfaz la renderiza Rune (`rune`, `rune-kit`, `rune-mac`): vistas dibujadas por GPU, sin proyecto Xcode ni SwiftUI. Las mismas pantallas se prueban en modo headless — sin abrir ventana — con el `Runtime` de Rune, sus snapshots y sus APIs de accesibilidad.

## Qué administra

| Gestor | Inventario | Buscar / instalar / quitar / actualizar |
| --- | --- | --- |
| Homebrew | fórmulas y casks | sí, vía `brew` con argumentos, sin shell |
| npm | paquetes globales | sí |
| pnpm | paquetes globales | sí. En conversación, "pmp" es pnpm |
| bun | `~/.bun/install/global/package.json` | sí, siempre con `--global` |

Los instaladores por `curl` solo corren si el texto coincide con la allowlist de `CurlCatalog`. Eso incluye Magpie (`curl -fsSL https://usemagpie.ai/install.sh | sh`): la app queda en `/Applications/magpie.app` o `~/Applications/magpie.app`, y el comando en `~/.local/bin/magpie`. Quitarla usa el mismo script con `--uninstall` y deja `~/.config/magpie` en su sitio.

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
  curlbrew-providers/    Homebrew, npm, pnpm, bun y el catálogo allowlist de instaladores curl
  curlbrew-app/          interfaz Rune y AppModel
Tests/Fixtures/          salida real de cada CLI, capturada
Scripts/                 package-app.sh (bundle + firma), package-dmg.sh
.github/workflows/       release.yml publica una release al etiquetar vX.Y.Z
Resources/               icono de la app
docs/migration/          baseline.md (línea Swift antes del port), rune-pin.md (pin de la dependencia Rune)
Sources/, Tests/         fuentes Swift conservadas como referencia 1:1 del port
```

| Módulo | Responsabilidad |
| --- | --- |
| `curlbrew-core` | `InstalledPackage`, `PackageUpgrade`, `PackageOrdering`, `VersionText`, `BinaryLocator`, `ProcessCommandRunner` (PTY + `CancelToken`), `ProgressParser`, `AppUpdateFeed`, `UpgradeBatch` |
| `curlbrew-providers` | un `PackageProvider` por gestor; `ProviderCatalog`; `CurlCatalog` con `AllowlistedShellRunner` para los instaladores oficiales |
| `curlbrew-app` | `RootView` (barra lateral), `Overview`, `ProviderBrowser`, `InstallerBrowser`, `LogView`, `ConfirmDialog`, `InstallDialog`, `AppUpdateDialog`, `AppModel` (estado y operaciones) |

El port a Rust se escribió 1:1 contra las fuentes Swift que siguen bajo `Sources/` como referencia; `docs/migration/baseline.md` captura la línea de partida. La arquitectura, el modelo de concurrencia y el plan de tests están documentados en [DOCUMENTATION.md](DOCUMENTATION.md).

## Créditos

El icono es el yin-yang de [Icons8](https://icons8.com), en `Resources/AppIcon.png`.

## Licencia

MIT. Ver [LICENSE](LICENSE).
