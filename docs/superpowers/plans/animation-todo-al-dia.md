# Esquema: animación del título "Todo al día"

Referencias:
- Origen: [`anomalyco/opencode-rune`](https://github.com/anomalyco/opencode-rune), módulo `features/egg` (easter egg del wordmark).
- Destino: `crates/curlbrew-app/src/views/overview.rs`, estado vacío de "Actualizaciones pendientes".

## 1. Qué hace opencode exactamente

No es una animación suelta: es un **easter egg con máquina de estados y juguete de física**. Cuatro piezas:

| Pieza | Archivo | Qué hace |
|---|---|---|
| **Pin board 3D** | `pins/mod.rs` (752 l.) | El wordmark se convierte en una rejilla de **78 × 14 = 1.092** clavijas. Cada una se inclina hacia el puntero y se hunde bajo él; al hacer clic salen despedidas hacia el espectador, se amontonan y vuelven a su sitio. Dos entradas: `Sweep` (columnas que suben de izquierda a derecha) y `Chain` (reacción en cadena desde la clavija semilla de la "e"). |
| **El "lodger"** | `lodger/mod.rs` (536 l.) | Una criatura que vive dentro de la última "e": saca los ojos cuando el puntero se acerca, parpadea (160 ms), la arrastras por el cuello elástico y, si tiras más de 26 unidades, dispara el tablero de clavijas. |
| **Brick Breaker** | `brick/mod.rs` (515 l.) | Arkanoid completo: el lodger se hace bola, las clavijas son ladrillos y el **compositor se encoge hasta ser la paleta**. Física con `dt` recortado a [1/240, 1/30] s y substeps para que la bola no atraviese clavijas. A 60 Hz y a 240 Hz se juega igual. |
| **Sonido** | `sound/` (1.100 l. aprox.) | Síntesis de los cues. |

Y por encima, una máquina de estados (`wordmark.rs`):

```
Board ── Show ──> Idle ──Drag──> Carry ──> Game ──> Return ──> Pack ──> Hidden
                  │  └──hop──> Hop            (bola vuelve a la "e")
                  └──pack──> Pack
```

Encima de todo, **tres decisiones de ingeniería** que son la mitad del mérito:

1. **Nada existe si no se usa.** Con el puntero lejos de la "e" no corre código, no hay allocs y no se dibuja: `Egg::live` es `None` y el wordmark es el de siempre.
2. **Los frames no reconstruyen la vista.** Mientras se mueve, el motor de física avanza en `poll` y dibuja por GPU (`gpu.rs`, slots `BACK`/`MID`/`FRONT`), sin rebuild de la jerarquía.
3. **En reposo no pide frame.** Cuando no hay animación no hay `requestAnimationFrame`.

El dibujo no es DOM: son **quads instanciados en wgpu** (`pins/draw.rs` → `gpu.rs`), con las sombras en un pase MAX-blended primero.

## 2. Qué tenemos nosotros

Rune está pineado a `471a69c` (`docs/migration/rune-pin.md`), bastante anterior al de opencode. Comparativa de lo que hace falta:

| Capacidad | opencode | Nosotros (`471a69c`) |
|---|---|---|
| `rune::machine` (máquina de estados) | sí | **no existe** |
| Slots de efecto wgpu propios (`compose::Frame`) | sí | `rune::compose` sí existe |
| `Shape` + `canvas()` / `canvas_with()` | sí | **sí** |
| `Shape::trimmed` / `drawn` (trazo progresivo) | sí | **sí** |
| `El::live_trim` (trazo animado por frame) | sí | **sí** (`el.rs:596`) |
| `El::live_offset` / `live_frame` (posición) | sí | **sí** (`el.rs:561`, `609`) |
| `El::live_scale`, `live_opacity`, `live_fill` | sí | **sí** |
| `LoopSpec::cycle` / `slide` / `rotation` (GPU, sin rebuild) | sí | **sí** (`rune::Cycle`, `LoopSpec`, `El::cycle`) |
| `Cycle.fps` (indicador a pasos) | sí | **sí** |

**Conclusión:** no podemos copiar el brick-breaker tal cual (nos falta `rune::machine` y el hosting de efectos propios es más trabajo), pero **sí tenemos todo lo necesario para la parte bonita**: trazo que se dibuja, piezas que caen por offset animado, y el yin-yang que gira. Sin tocar la GPU.

## 3. Propuesta: "Todo al día" con curve view + la bolita

La bolita de Curlbrew **es un yin-yang**, no un círculo: dos mitades en curva y dos puntos. Eso hace que "curve view" no sea un adorno — la marca entera es curvas. La animación propuesta:

1. **Entrada (una vez, ~700 ms).** El título "Todo al día" se **dibuja** de izquierda a derecha: cada glifo llega con `live_trim` sobre el trazo, o bien —más barato y más "bloques que caen"— cada pieza entra desde `y = -6` con `live_offset`, escalonada por `Stagger` (30 ms por palabra).
2. **Reposo.** Un `LoopSpec::cycle` muy lento (periodo 4,2 s, `fps = DISPLAY_RATE`) hace que la sombra del texto respire. Sin rebuild, sin frame propio en reposo: es una curva de opacidad evaluada en el reloj.
3. **La bolita interactúa.** El yin-yang va en un `canvas_with` y **gira** (`LoopSpec::rotation`, periodo 12 s) siempre despacio. Con el puntero encima acelera a 1,2 s y se inclina hacia él; al llegar "Todo al día" da una vuelta completa de 600 ms y los dos puntos se separan 1 px y vuelven (un `Cycle` de escala sobre cada punto).
4. **Si hay actualizaciones pendientes**, la bolita no gira: se queda quieta y mira al primer gestor con updates. El silencio es la información.

Todo bajo `reduce motion`: la entrada dura 0 y el giro se congela en el ángulo de reposo, como ya hacen `Spinner` y `Loader`.

## 4. Corrección tras probarlo: `LoopSpec::rotation` no sirve aquí

La primera implementación montó el giro con `LoopSpec::rotation`, que sobre el papel es lo ideal
(lo evalúa el runtime en el reloj, sin pedir fotogramas ni reconstruir la vista). **No giraba.**

El motivo está en el propio runtime: `LoopKind::Rotation` solo se aplica a elementos con icono.
`runtime/paint/cycle.rs` descarta el bucle con `"a rotation without an icon"` si `n.vis.icon` es
`None`, y la bolita es un `canvas` de arcos, no un icono.

Lo que sí funciona sobre un canvas es `El::rotate` (`can_direct_rotate_shape`), pero el ángulo
seguía necesitando un reloj. La solución final: el giro se avanza a mano desde `tick`, que es el
mismo reloj del fotograma, guardando el ángulo en el estado. Se paga un commit por fotograma
mientras gira, y a cambio se gana control total — que es justo lo que hace falta para que el giro
dependa de un toque.

## 5. Comportamiento final

La bolita **espera quieta**. Al tocarla:

1. Da un **salto** de 0,46 s (arco de 9 pt, con 7° de inclinación en el aire).
2. **Arranca a girar**, una vuelta cada 3,2 s.
3. El giro **no se detiene solo**: sigue hasta el siguiente toque.

Al tocarla otra vez solo añade el salto; el ángulo no se reinicia, así que no hay salto visual.

## 6. Dónde toca

- `views/overview.rs`: sustituir la rama `groups.is_empty()` (línea 57-63), que hoy llama a `empty_state`, por `views/title_fx.rs::todo_al_dia(k)`.
- Nuevo `crates/curlbrew-app/src/views/title_fx.rs`: piezas, geometría del yin-yang, curvas.
- `views/mod.rs`: `mod title_fx;`.
- `theme.rs`: un token para el trazo y el ángulo de reposo si hace falta.

Sin cambios en `curlbrew-core` ni en los providers: es solo vista.
