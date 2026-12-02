# Pin de Rune

Curlbrew depende de Rune, que todavía no publica en crates.io. Por eso el workspace
lo consume desde git con una revisión exacta y replica su tabla `[patch.crates-io]`.

## Revisión fijada

| Campo | Valor |
| --- | --- |
| Repositorio | `https://github.com/anomalyco/rune` |
| Revisión | `471a69c1e71fb07a9ebd4541e57554a7d055466c` |
| Rama de origen | `dev` (línea base del 2026-12-02) |
| Crates usados | `rune`, `rune-kit`, `rune-mac` |

Las tres dependencias y **todas** las entradas de `[patch.crates-io]` del
`Cargo.toml` raíz comparten esa misma URL y esa misma `rev`.

## Por qué `[patch.crates-io]` tiene que coincidir

Rune no consume las versiones de crates.io de su pila gráfica: las parchea a su
propio fork porque necesita cambios que todavía no están publicados. Esa tabla
está en el `Cargo.toml` raíz de Rune e incluye, entre otras:

`wgpu-hal`, `naga`, `winit`, `sctk-adwaita`, `parley_engine`,
`accesskit_windows`, `accesskit_atspi_common`, `accesskit_unix`, `accesskit_macos`.

Las claves de `[patch]` son el par **URL + `rev`**. Si el `Cargo.toml` de
Curlbrew parchea `naga` en una revisión y `rune` internamente pide otra, cargo
resuelve dos `naga` distintas y los tipos dejan de unificar (`wgpu::Device` de una
copia no es `wgpu::Device` de la otra): el fallo aparece como errores de traits
no implementados en sitios que no hemos tocado. Lo mismo pasa con `rune`,
`rune-kit` y `rune-mac`: dos revisiones distintas del mismo repo significan dos
crates `rune` distintos, y un `El` construido con un `Kit` deja de ser válido
para el otro.

Regla práctica: **si cambia una `rev` de Rune, cambian todas a la vez**, y la
tabla `[patch.crates-io]` se copia tal cual del Rune de destino.

## Procedimiento para subir el pin

1. **Elegir la revisión nueva.** En un checkout de Rune, la rama `dev` y
   `git rev-parse HEAD` dan la `rev` que se va a fijar. Se fija una revisión
   completa, nunca un nombre de rama: una rama se mueve y el build deja de ser
   reproducible.

2. **Leer el `Cargo.toml` raíz de Rune en esa revisión.** De ahí salen dos cosas:
   la lista exacta de `[patch.crates-io]` (URL y `rev` de cada entrada) y las
   dependencias que Rune declara. Si una entrada nueva aparece o una existente
   cambia de `rev`, se copia literalmente; no se deduce ni se reutiliza la
   anterior.

3. **Actualizar el `Cargo.toml` raíz de Curlbrew.** En `[workspace.dependencies]`,
   `rune`, `rune-kit` y `rune-mac` pasan a la `rev` nueva con la misma URL. En
   `[patch.crates-io]`, todas las entradas pasan a la URL y `rev` que declare el
   Rune de destino. El comentario que precede a la tabla documenta la regla: cada
   línea de Rune comparte URL y `rev`.

4. **Regenerar el lockfile.** `cargo update -p rune -p rune-kit -p rune-mac`
   (o `cargo build` sin `--locked`) reescribe `Cargo.lock`. Este cambio es el
   único sitio donde tocar el lockfile es intencionado; el resto del tiempo el
   lockfile no se edita a mano.

5. **Comprobar que no quedan duplicados.** `cargo tree -d` no debe listar dos
   versiones de `rune`, `naga`, `wgpu-hal` ni `winit`; si aparecen, alguna entrada
   de `[patch.crates-io]` quedó en la `rev` vieja.

6. **Verificar de verdad.** Con un `CARGO_TARGET_DIR` propio en `/tmp`:
   ```bash
   CARGO_TARGET_DIR=/tmp/curlbrew-target-pin cargo test --workspace
   CARGO_TARGET_DIR=/tmp/curlbrew-target-pin cargo clippy --workspace --all-targets -- -D warnings
   CARGO_TARGET_DIR=/tmp/curlbrew-target-pin make snap   # o cargo run -p curlbrew-app -- --snap /tmp/curlbrew-snap.png
   ```
   Los tests cubren el dominio y `--snap` cubre lo que los tests no alcanzan:
   arranque de Rune, prewarm de GPU y render de un frame sin ventana. Sin ese
   paso, un cambio de Rune puede pasar los tests y romper la app.

7. **Empaquetado.** `make app` debe seguir produciendo `Curlbrew.app` con el
   binario `arm64` y la firma ad-hoc válida; Rune enlaza Metal y wgpu, así que
   conviene confirmar `lipo -archs` y `codesign --verify --deep --strict`.

## Síntomas típicos de un pin inconsistente

- `failed to select a version for the requirement ...` o `patch for ... was not
  used` al compilar: la entrada de `[patch.crates-io]` no coincide con la `rev`
  que pide la nueva versión de Rune.
- Errores de traits no implementados entre `rune::El`, `rune_kit::Kit` o tipos de
  `wgpu`: hay dos revisiones de Rune en el grafo.
- Enlace duplicado de `naga`/`wgpu-hal` y fallos raros al crear la superficie de
  la ventana: dos copias de la pila gráfica.
