# Changelog

All notable changes to Curlbrew will be documented in this file.

## [1.3.2] - 2026-12-23

### Added
- **Ventana de contraseña `sudo` integrada en el CLI de Linux.** Cuando una acción de `apt`, `dnf` o `pacman` requiere elevación y la sesión `sudo` no tiene ticket activo, `curlbrew` abre automáticamente un modal enmascarado (`••••••••`) dentro de la propia interfaz antes de lanzar ningún paso. La contraseña se envía por una tubería `stdin` privada a `sudo -S -p "" -v` (nunca en `argv`, variables de entorno, disco ni registros), se borra de memoria al finalizar sin usar `unsafe` (`SecretText` / `ZeroizingBytes`), aprovecha la caché de `sudo` para las operaciones siguientes (con respaldo automático `sudo -S -p "" --` si `sudoers` desactiva la caché con `timestamp_timeout=0`), y permite reintentar al instante con error en línea si la clave es incorrecta o cancelar con `Esc`. Soporta caracteres con `AltGr` en teclados internacionales.
- **Tubería `stdin` segura en `curlbrew-core`.** `CommandRunning::run_streaming_with_stdin` y `ProcessCommandRunner` soportan entregar un búfer privado a `stdin` y cerrarlo de inmediato para EOF, manteniendo `stdout` en PTY y `#![forbid(unsafe_code)]`.

### Fixed
- **CI en `ubuntu-latest` 100 % en verde.** Se corrigieron dos aserciones específicas de macOS en pruebas ejecutadas en Linux: `plan_covers_every_action_kind` en `crates/curlbrew-engine/tests/engine_tests.rs` (que esperaba `/bin/zsh` en lugar del shell de la plataforma `/bin/bash`) y la prueba `--export --demo` de `cli/test/core.test.js` (donde el paquete `curl` del catálogo `apt` disparaba `!command.includes("curl")`).

## [1.3.1] - 2026-12-19

### Fixed
- **Instalación del CLI en Linux con `/tmp` en otra partición (`EXDEV`).** `Scripts/install-cli.sh` ahora crea un `TMPDIR` temporal dentro de `cli/` durante `npm ci`/`npm install` (con limpieza automática al salir) para que `postinstall.mjs` de `@zenbu-labs/pixel` nunca falle con `EXDEV: cross-device link not permitted` cuando `/tmp` vive en `tmpfs` y `$HOME` en otra partición. También comprueba en Linux que `unzip` esté disponible antes de instalar.
- **Pruebas del CLI en `ubuntu-latest` CI.** `cli/test/core.test.js` adapta las aserciones de `--demo` a la plataforma real (`4` gestores en Linux, `5` en macOS) para que la matriz de `.github/workflows/ci.yml` pase en verde en ambos sistemas operativos.

## [1.3.0] - 2026-12-18

### Added
- **Soporte Linux nativo en el CLI (`curlbrew`) para `x64` y `arm64`.** El paquete `cli/` pasa a `os: ["darwin", "linux"]` y `cpu: ["arm64", "x64"]`, migra a [`@zenbu-labs/pixel` 0.4.32](https://www.npmjs.com/package/@zenbu-labs/pixel) con **React 19** y el mismo motor NDJSON `#![forbid(unsafe_code)]`. Terminales probadas: Ghostty, kitty, WezTerm, Konsole y Warp en Linux; Ghostty, kitty, WezTerm, iTerm2 y Rex en macOS, con degradado automático a celdas cuando no hay protocolo gráfico.
- **Cuatro proveedores nativos de Linux en el motor Rust.** `AptProvider` (`dpkg-query`, `apt list --upgradable`, `apt-cache`), `DnfProvider` (`dnf repoquery --userinstalled`, `dnf check-update`, `rpm -qi`), `PacmanProvider` (`pacman -Qe`, `checkupdates`) y `FlatpakProvider` (`flatpak list --app`, `remote-ls --updates`, `flatpak info`), con los nuevos `PackageKind::SystemPackage` y `PackageKind::Flatpak` y sus ids `apt`, `dnf`, `pacman`, `flatpak`. Todas las lecturas fuerzan `LC_ALL=C` / `LANG=C` para que el parseo no dependa del idioma del escritorio.
- **`ProviderCatalog::make_for_platform`.** macOS conserva exactamente los cinco gestores de la 1.2.0; Linux anuncia solo los gestores realmente instalados (`apt`, `dnf`, `pacman`, `flatpak`, `brew`) seguidos de `npm`, `pnpm`, `bun` y `cargo`, así que ninguna máquina muestra un gestor que no existe.
- **Sidebar dinámico por sistema operativo en el CLI.** `cli/src/core/categories.ts` añade `PROVIDER_IDS` canónico (nueve gestores), `defaultProviderIds`, `activeProviderIds` y `visibleSections`, y el store cruza el evento `hello` del motor para dibujar solo las secciones presentes. En macOS nunca aparece Arch; en Linux nunca aparece un gestor ausente.
- **`curlbrew --demo-linux`.** Catálogo de ejemplo con `apt`, Flatpak, npm y cargo (12 + 3 + 8 + 2 paquetes) para previsualizar el CLI Linux desde cualquier máquina, junto a comandos `sudo -n` y `flatpak update` reales en `--plain`, `--json` y `--export`.
- **Elevación no bloqueante `sudo -n` y sugerencia `sudo -v`.** `apt`, `dnf` y `pacman` se ejecutan como `[sudo, "-n", …]` cuando el proceso no es root, de modo que una credencial ausente falla al instante en lugar de colgar el motor. El CLI detecta ese fallo (`a password is required`, `terminal is required`) y ofrece `sudo -v` como primer comando sugerido para cachear la contraseña y reintentar.
- **`BinaryLocator` alcanza las rutas de Linux.** Se añaden `/home/linuxbrew/.linuxbrew/bin`, `/home/linuxbrew/.linuxbrew/sbin`, `/usr/local/sbin`, `/usr/sbin`, `/sbin` y `~/.local/share/pnpm` al PATH fusionado.
- **`Scripts/install-cli.sh` multiplataforma.** Mensajes de instalación de Node por sistema, detección de AppArmor en Ubuntu 24.04+ (o cuando `kernel.apparmor_restrict_unprivileged_userns=1`) con el comando exacto para habilitar el perfil de Pixel, y `CURLBREW_SKIP_PIXEL_DOWNLOAD` para instalaciones sin descargar el runtime de Electron.
- **Integración continua en Linux.** Nuevo `.github/workflows/ci.yml` con tres trabajos: `rust-linux` (tests y clippy de `core`, `providers` y `engine` en `ubuntu-latest`), `cli-linux` (Node 22, `PIXEL_SKIP_DOWNLOAD=1 npm ci`, build, tests y validación del instalador) y `macos` (suite completa con `make test`, `make clippy` y el CLI).

### Changed
- **Linuxbrew sin casks.** `HomebrewProvider::with_casks(locator, runner, false)` no ejecuta `brew list --cask` ni `brew search --cask` y rechaza planificar casks, porque Linuxbrew no los tiene.
- **`AllowlistedShellRunner` es multi-shell.** Acepta `/bin/zsh`, `/bin/bash` y `/bin/sh` con `-lc` (`default_shell()` elige por SO y degrada a `sh` si no hay `bash`), manteniendo la regla intacta: solo scripts byte-idénticos del `CurlCatalog`, una sola línea, sin argumentos extra.
- **Transacciones atómicas en «Actualizar todo».** `apt`, `dnf`, `pacman` y `flatpak` sobrescriben `plan_upgrade_commands` para devolver **un solo** comando por lote, y el motor cuenta paquetes pendientes por separado de los comandos que ejecutará («Actualizar todo (N paquetes)» ya no confunde ambos números).
- **`Flatpak` nunca pasa por `sudo`.** Instala con `flatpak install --user -y flathub <id>` y actualiza o desinstala con `--user` solo cuando la aplicación está en la instalación de usuario; el resto va a la instalación de sistema con diálogo polkit.
- **La versión del workspace pasa a `1.3.0`** en `Cargo.toml`, `Cargo.lock`, `cli/package.json` y `cli/package-lock.json`.

### Fixed
- **Cancelar un `sudo` setuid-root ya no cuelga el motor.** `ProcessCommandRunner` detecta `EPERM` (`PermissionDenied`) al matar al hijo, informa `Finished(-15)` y abandona la supervisión en vez de esperar pipes que solo el proceso privilegiado puede cerrar; los hilos de lectura pasan de *scoped* a *detached* para que una cancelación nunca bloquee el hilo del motor.
- **`warn_pixel_apparmor` se ejecuta después de `stage`.** El aviso comprobaba `$INSTALL_DIR/node_modules/@zenbu-labs/pixel/scripts/apparmor.sh` antes de que hubiera nada instalado, así que nunca aparecía; ahora corre en `main()` tras el *stage*, y también en actualizaciones con `--skip-build`.
- **Pacman protege contra *partial upgrades*.** `plan_upgrade(Some(_))` devuelve `None` y el motor explica que Arch solo admite `pacman -Syu` completo; los paquetes `:arch` (`libc6:i386`) y los sufijos `.arch` de `dnf` se descartan o recortan antes de validar el nombre, sin relajar `PackageName::is_valid`.

## [1.2.0] - 2026-12-18

### Added
- **`CargoProvider` para herramientas instaladas con `cargo install`.** Nuevo quinto gestor (`cargo`, `PackageKind::Tool`) en el motor Rust, la app de escritorio Rune y el CLI Pixel. Inventaría `cargo install --list` (binarios, crates de una y varias herramientas, nombres de 2 y 3 letras), busca en crates.io con `curl`, resuelve `location` en `~/.cargo/bin` y consulta el índice sparse CDN oficial (`https://index.crates.io`) para detectar actualizaciones.
- **Protección contra dependency confusion en Cargo.** Las instalaciones locales o desde git (`Origen: …`) nunca se envían a crates.io ni se actualizan por nombre; las pre-releases solo se consideran si la versión instalada ya es pre-release, y los nombres fuera del alfabeto de crate se rechazan antes de construir URLs. Los comandos de instalación usan siempre `cargo install --locked -- <name>` y la desinstalación `cargo uninstall -- <name>`.
- **Ampliación de `CurlCatalog` con tres instaladores oficiales.** `starship` (`curl -sS https://starship.rs/install.sh | sh`), `mise` (`curl https://mise.run | sh`) y `zed` (`curl -f https://zed.dev/install.sh | sh`), con sus rutas de sonda, documentación y allowlist exacta.
- **Mejoras de Desktop Rune.** Selector de tema `Sistema / Claro / Oscuro` persistido en `preferences.json`, botones **Abrir web** y **Mostrar en Finder** en gestores e instaladores, y buscador con filtro de estado (`Todos / Instalados / Disponibles`) en la sección Instaladores. Nuevo icono SVG de `cargo` en el catálogo de gestores.
- **CLI Pixel y motor NDJSON.** Multi-selección de paquetes con `Espacio` / `m` / `M` y acción `Action::UpgradeSelected` re-planificada y verificada en el servidor, además de `curlbrew --export` para emitir un manifiesto JSON determinista con inventario y comandos de reinstalación seguros (incluye `cargo install --locked -- <name>`).

### Fixed
- **Validación estricta de URLs web.** `valid_web_url` rechaza cualquier autoridad con `@` o `\`, cerrando ambigüedades de userinfo y backslash.
- **Sin procesos zombie al abrir web o Finder.** Los hijos de `/usr/bin/open` se esperan en un hilo ligero.
- **Nombres de crate validados en fichas de crates.io.** `registry_details` exige solo `[A-Za-z0-9_-]` antes de construir la URL del registro.

## [1.1.2] - 2026-12-11

### Fixed
- **El logotipo y el fondo ya no pueden quedar en blanco en silencio.** Si un PNG incrustado no decodificaba, el `OnceLock` cacheaba una imagen vacía para siempre y la interfaz pintaba un hueco sin ningún aviso. La decodificación pasa por una función que verifica el resultado (`cached_pixels_are_never_empty`) y falla en pruebas si el PNG deja de decodificar.
- **La preferencia de fondo se guarda de forma atómica.** `preferences.json` se escribía directamente: un corte a mitad dejaba un JSON inválido que el arranque degradaba a «fondo activado» para siempre, ocultando la elección real. Ahora se escribe a un temporal y se renombra.
- **Un fallo al guardar la preferencia se avisa en pantalla.** `toggle_background` ignoraba el resultado de la escritura: el usuario veía el cambio, reiniciaba y lo encontraba revertido sin ninguna pista. Ahora el aviso distingue entre «ocultada» y «ocultada, pero no se pudo guardar».
- **Las tarjetas vuelven a ser opacas con el fondo apagado.** `card()` aplicaba una translucidez fija del 89 % aunque no hubiera ilustración detrás, pagando composición por un hueco que se veía igual. La opacidad ahora depende de si el fondo está visible, en las tarjetas de gestor, las de grupo de actualizaciones, la de instalador y las de comando.

### Changed
- **El emblema «Todo al día» es ahora el logotipo incrustado,** no un yin-yang dibujado con arcos. Se elimina `ball_shape` (52 líneas de SVG) y el emblema crece de 40 a 56 pt. La animación de salto y giro no cambia.

## [1.1.1] - 2026-12-10

### Added
- **Nuevo logo e icono de Dock en la app de escritorio (`Curlbrew.app`).** Reemplazados `Resources/AppIcon.png` (recortado y centrado a proporción estándar del Dock de macOS) y `Resources/AppLogo.png` (incrustado vía `crates/curlbrew-app/src/assets.rs`) en la cabecera de la barra lateral, el pie de actualización de la app y el emblema interactivo de "Todo al día".
- **Imagen de fondo opcional en la app de escritorio (`Resources/AppBackground.png`).** Ilustración en semitono adaptable automáticamente al modo claro y oscuro, con botón **Fondo** en la barra superior para activarla o quitarla y persistencia en `~/.config/curlbrew/preferences.json`.

## [1.1.0] - 2026-12-09

### Added
- **Versión CLI interactiva (`curlbrew`) con píxeles reales en terminal.** Construida en TypeScript + React 18 sobre `@zenbu-labs/pixel` (protocolo gráfico de Kitty en Ghostty, kitty, WezTerm, iTerm2 y Rex, con fallback automático a celdas en terminales sin gráficos).
- **Motor Rust `crates/curlbrew-engine` (`#![forbid(unsafe_code)]`).** Expone `curlbrew-core` y `curlbrew-providers` por NDJSON sobre stdin/stdout manteniendo intactas todas las garantías de seguridad: sin shell, sandbox privado `0700`, `AllowlistedShellRunner`, `CancelToken`, `ProgressParser` y re-planificación verificada en el servidor (`expected_commands`) antes de ejecutar cualquier acción.
- **Barra dot-matrix compacta de progreso de instalación.** Muestra en vivo el avance por pasos y descargas (`0–100%`), onda indeterminada mientras conecta, partículas al completar cada paso y resumen visual de pendientes frente a paquetes al día.
- **Paridad funcional con la app de escritorio:**
  - Caja de error copiable (`e copiar error`) con extracción automática de comandos sugeridos entre backticks (como `brew trust --cask …`).
  - Panel de registro en vivo (`l`) que reescribe líneas de progreso en su sitio e incluye copiar log (`L`), limpiar (`C`) y detener (`x`).
  - Botones claramente separados: **`r`** en la cabecera principal para volver a buscar actualizaciones de dependencias y **`v`** en el pie de la barra lateral para comprobar nuevas versiones del propio `Curlbrew CLI` contra GitHub Releases.
  - Letra más grande y zoom en vivo (`+`, `-`, `0`), búsqueda inline (`/`), filtros (`f`, `s`, `t`), instalación remota (`i`) y confirmación obligatoria con comando verbatim (`u`, `U`, `⌫`/`d`, `c` copiar).
- **Modos no interactivos y de prueba:** `curlbrew --demo`, `curlbrew --dry-run`, `curlbrew --plain` y `curlbrew --json`.
- **Instalador local `Scripts/install-cli.sh`:** compila `curlbrew-engine` (release) y el paquete `cli/`, los instala en `~/.curlbrew-cli` y enlaza `~/.local/bin/curlbrew` sin `sudo` (con soporte para `--uninstall`).
- **Suites de pruebas:** 14 tests de integración en `crates/curlbrew-engine/tests/engine_tests.rs` y 28 tests unitarios/humo en `cli/test/core.test.js`.

### Fixed
- **Fórmulas Homebrew calificadas por tap (`org/tap/pkg`).** `curlbrew-engine` y el CLI ahora resuelven correctamente actualizaciones reportadas con nombre completo de tap (por ejemplo `anomalyco/tap/opencode-v2`) frente al nombre corto instalado (`opencode-v2`), sin bloquear el resto de actualizaciones ni fallar con *"no está en el inventario"*.
- **Actualizar todo (`a` / `U`) en el CLI.** Corregida la detección de mayúsculas (`Shift+u` / `Bloq Mayús`), añadida caja visible de confirmación con `Enter` para lotes y acceso rápido directo desde cualquier vista.
- **Compatibilidad con `huacnlee/cargo`.** `Scripts/package-app.sh`, `Scripts/install-cli.sh` y `cli/src/core/engine.ts` ahora localizan los binarios compilados tanto bajo el Cargo oficial (`CARGO_TARGET_DIR`) como bajo `huacnlee/cargo` (`./target`).

## [1.0.3] - 2026-12-03

### Fixed
- **La bolita no giraba.** El giro se montó con `LoopSpec::rotation`, que el runtime solo aplica a elementos con icono (`runtime/paint/cycle.rs` descarta el bucle con "a rotation without an icon" si `n.vis.icon` es `None`), y la bolita es un `canvas` de arcos. Compilaba y el nodo existía, pero nunca se movía. Ahora el ángulo se avanza desde `tick` con el reloj del fotograma y se aplica con `El::rotate`, que sí rota formas.

### Changed
- **La bolita espera quieta hasta que la tocas.** Ya no gira sola: al primer toque da un salto de 0,46 s (9 pt de arco, 7° de inclinación) y arranca a girar, una vuelta cada 3,2 s. El giro no se detiene solo; los toques siguientes solo añaden el salto, sin reiniciar el ángulo.
- En reposo —entrada terminada y bolita quieta— la app no pide ni un fotograma. Mientras gira se paga un commit por fotograma, que es el precio de que el giro dependa del estado.

### Fixed (tests)
- El origen del giro era el instante del salto, que cambia en cada toque: el ángulo habría saltado al saltar. Ahora es un origen propio, fijado una vez.
- Los tests comprobaban que el nodo existiera, que pasa aunque la animación esté muerta. Ahora comprueban que el ángulo avance con el reloj y que un clic real en `title-ball` la ponga en marcha.

## [1.0.2] - 2026-12-03

### Added
- **La marca llena el hueco de "todo al día".** Cuando ningún gestor tiene una versión nueva, la sección de actualizaciones pendientes ya no muestra el rótulo genérico: pinta `Curlbrew` junto a la bolita de la app, que gira sobre su propio centro. Es un port del estado vacío de `anomalyco/opencode-rune` adaptado a lo que nuestro Rune permite: animación declarativa en vez de su motor de física.
- **Cascada al terminar.** Al pasar de tener actualizaciones a no tener ninguna, el nombre vuelve a entrar pieza a pieza (32 ms de escalonado, 420 ms de caída). Al arrancar con todo al día ya está puesto, para no animar en cada cambio de sección.
- **La bolita acelera con el puntero.** Una vuelta cada 14 s en reposo y cada 1,15 s con el cursor encima. El giro lo evalúa el runtime en el reloj, sin pedir fotogramas ni reconstruir la vista, y se congela bajo Reduce Motion como el resto de la interfaz.

### Fixed
- La bolita se dibuja con la misma quiralidad que `Resources/AppIcon.png`: media luna oscura a la derecha, punto claro arriba. La primera versión salió espejada.
- Las piezas entraban a velocidad constante por un error de unidades: la curva de easing recibía segundos en vez de progreso 0–1, así que en la app se habrían quedado a medio caer.

## [1.0.1] - 2026-12-03

### Security
- **El auto-actualizador ya no puede llenar el disco.** El zip se extraía con `ditto -x` completo en el temporal y el tope de 200 MB solo se comprobaba sobre el resultado, así que un zip de 80 MB con alta relación de compresión agotaba el volumen antes de rechazarse. `unpack_zip` (crate `zip`) ahora suma el tamaño declarado en el directorio central antes de escribir nada, limita a 10.000 entradas, corta la descompresión en el límite aunque el tamaño declarado mienta, rechaza entradas cuyo nombre escapa del destino y solo recrea symlinks relativos.
- **El SHA-256 de la release pasa a ser obligatorio.** Antes era opcional y su ausencia se toleraba en silencio, así que una release sin digest se instalaba sin verificar. `AppRelease::sha256` es ahora `String` y `AppUpdateFeed` rechaza con `NoDigest` cualquier release que no lo publique. La documentación deja de presentar `codesign --verify` como garantía: sobre firma ad-hoc solo prueba coherencia interna.
- **Recorridos de bundle sin seguir symlinks.** `directory_size` usaba `metadata()`, que sigue enlaces: un bundle con `x -> ..` recorría sus propios padres hasta desbordar la pila del hilo de trabajo y abortar la app. Ahora usa `file_type()` y corta a 64 niveles; `copy_tree` recrea los enlaces en vez de atravesarlos.
- **`isolated_directory` verifica antes de confiar.** Usaba `create_dir_all` + `chmod` con los errores ignorados, de modo que un symlink plantado en esa ruta se aceptaba como sandbox. Ahora usa `create_dir` + `symlink_metadata`, exige que el dueño sea el usuario actual y devuelve `None` en vez de reutilizar un directorio ajeno.
- **`https_host` rechaza `\` en la autoridad.** Un `rsplit_once('@')` leía `https://evil.example\@github.com/x.zip` como `github.com` cuando el cliente HTTP resuelve `evil.example`.
- **Directorio de trabajo inexistente ya no se ignora.** Si el sandbox no existía, el hijo heredaba el `cwd` de la app (el home o el proyecto); ahora el comando falla explícito.

### Fixed
- El log de la actualización ya no lista `ditto` entre los pasos: la extracción es interna.

## [1.0.0] - 2026-12-02

### Changed
- **Reescritura completa a Rust + Rune.** La app deja de ser un paquete SwiftPM con interfaz SwiftUI y pasa a ser un workspace de Rust (`cargo`, edición 2024) con la UI renderizada por GPU mediante `rune`, `rune-kit` y `rune-mac`. Las fuentes Swift quedan bajo `Sources/` como referencia 1:1 del port; `docs/migration/baseline.md` captura la línea de partida.
- Todo el workspace compila con `#![forbid(unsafe_code)]`: cero `unsafe` en los tres crates.
- Tres crates con responsabilidades separadas: `curlbrew-core` (modelos, localizador de binarios, ejecutor `argv` con PTY vía `nix`, orden y filtros, parser de progreso, feed de actualizaciones), `curlbrew-providers` (Homebrew, npm, pnpm, bun y el catálogo `CurlCatalog` con `AllowlistedShellRunner`) y `curlbrew-app` (interfaz Rune y `AppModel`).
- Concurrencia sin `tokio`: hilos de trabajo `std::thread`, canales `mpsc`, token de `generation` para descartar refrescos desfasados y `CancelToken` para detener procesos en marcha.
- UI probada en modo headless con el `Runtime` de Rune: snapshots, árboles de vistas y `accessibility_json()`, sin abrir ventana.

### Added
- Suite de tests Rust: 35 tests de integración en `curlbrew-core` (27 portados 1:1 de `CoreTests.swift`, 5 de cancelación/argv vacío, 3 propiedades `proptest`) y 24 tests de `curlbrew-providers` contra los fixtures reales de `Tests/Fixtures/`.
- Propiedades `proptest`: seguridad de `PackageName::is_valid`, leyes de orden de `VersionText::compare` (reflexiva, antisimétrica, numérica) y entrecomillado de `PlannedCommand::display`.
- Objetivos `make clippy` (0 warnings con `-D warnings`) y `make snap` (capturas headless), junto a `make test` y `make app`; las compilaciones usan `CARGO_TARGET_DIR` bajo `/tmp`.

### Security
- Mismas garantías que 0.3.x, ahora verificadas por la suite: `argv` directo sin shell, rechazo de intérpretes en `ProcessCommandRunner`, directorio aislado `0700`, allowlist exacta para los instaladores `curl` y confirmación obligatoria.
- El auto-updater de Rust es 100% compatible con las releases de las versiones Swift anteriores: una 0.3.x instalada se actualiza a 1.0.0 con el mismo flujo seguro (tag estricto `vX.Y.Z`, zip `Curlbrew-X.Y.Z.zip` de este repositorio, digest SHA-256, identificador de bundle, `lipo`, `codesign`, `xattr`).

## [0.3.3] - 2026-11-23

### Fixed
- El clic en el Dock con la ventana cerrada abre una sola ventana; en binarios compilados con el SDK de macOS 15 el manejo por defecto del evento reopen añadía una segunda.

## [0.3.2] - 2026-11-23

### Fixed
- Reabre la ventana principal al hacer clic en el Dock cuando la app quedó en segundo plano con la ventana cerrada; también restaura la ventana minimizada u oculta (Cmd+H) en lugar de dejar la app activa sin nada que ver.

### Changed
- `make app` toma la versión del último tag cuando no se indica `CURLBREW_VERSION`, y firma el bundle fuera de la carpeta Documents para que codesign no lo rechace.

## [0.3.1] - 2026-11-16

### Security & Hardening
- Isolated package-manager working directory to a private `0700` per-user directory instead of `/private/tmp`.
- Added `--` end-of-options separators in `NpmProvider`, `PnpmProvider`, and `BunProvider`, and rejected leading `/` in `PackageName.isValid`.
- Filtered relative `PATH` entries in `BinaryLocator.mergedSearchPaths` and enforced regular-file checks in `BinaryLocator.locate`.
- Added SHA-256 digest verification (`CryptoKit`), `codesign --verify --deep --strict`, and atomic `replaceItemAt` replacement in `AppUpdateInstaller`.
- Restricted `PackageDetail` homepage `Link` rendering to `http`/`https` URLs and aligned `AppModel.isShell` with `ProcessCommandRunner.isShell`.
- Added `make test` gate and `.zip.sha256` checksum publishing in `.github/workflows/release.yml`.

## [0.3.0] - 2026-11-16

### Added
- **Copy all logs button**: Added a "Copiar" button in the bottom `Registro` panel to copy the complete log history to the system clipboard, with a status confirmation banner.
- **Live download progress bar**: Real-time progress tracking both in the CLI log lines and in the UI header.
  - Homebrew: allocates a pseudo-terminal (`openpty`) on stdout so `DownloadQueue` emits live byte and percentage progress frames.
  - npm: enabled `npm_config_loglevel=http` to report live download and registry fetch events.
  - pnpm & curl: live progress and percentage parsing with dynamic ASCII bar in logs and a linear progress bar in the UI.
  - Dynamic byte progress calculation (`X MB / Y MB`, remaining time/bytes, and percentage).

## [0.2.0] - 2026-11-08

### Added
- In-app self-update via GitHub Releases with bundle verification and auto-relaunch.
- Multi-step execution resilience: continuing with remaining packages if an individual package upgrade fails.
- English and Spanish documentation.

## [0.1.0] - 2026-11-08

### Added
- Initial release of Curlbrew: macOS native management for Homebrew, npm, pnpm, bun, and allowlisted curl installers.
