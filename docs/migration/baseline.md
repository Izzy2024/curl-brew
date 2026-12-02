# Línea base Swift (Fase 0)

Capturada el 2026-12-02 en el commit `a23e426` (`main` -> rama `rust-rune`) antes de escribir el código Rust.

## Código Swift
- `Sources/CellarCore/`: ~1.545 LOC (6 archivos)
- `Sources/CellarProviders/`: ~1.135 LOC (6 archivos)
- `Sources/CurlbrewApp/`: ~1.884 LOC (6 archivos)
- `Tests/`: ~749 LOC + 6 fixtures reales en `Tests/Fixtures/`
- Suite actual (`make test` en macOS arm64): **49 tests** (27 `CellarCoreTests` + 18 `CellarProvidersTests` + 4 `CurlbrewAppTests`), todos en verde (~0.013s en ejecución).

## Bundle actual (`Curlbrew.app` v0.3.2)
- Tamaño total de `Curlbrew.app`: **3.4 MB**
- Binario `Contents/MacOS/Curlbrew`: **3.01 MB** (arm64)
- `CFBundleIdentifier`: `app.curlbrew.macos`
- `CFBundleShortVersionString`: `0.3.2`
- `CFBundleExecutable`: `Curlbrew`

## Entorno Rust
- Compilador instalado: `rustc 1.100.1` / `cargo 1.100.1` (Homebrew)
- Pin de Rune (`anomalyco/rune`): rev `471a69c1e71fb07a9ebd4541e57554a7d055466c` (rama `dev`, 2026-12-02)
