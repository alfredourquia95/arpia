# DESIGN.md — Arpía

Documento normativo de diseño de UI (tarea P1.0.3 del PLAN.md). Se escribe
**antes** del código de sus pantallas (`WelcomeView`, `MainPanel` — P1.2) y se
revisa **antes** de dar su trabajo por acabado. Fuente normativa: las Design
Guides de nsh.dev (sección Motion, Finishing checklist y Establish the app's
design system first).

Alcance v1: **Android tablet** (familia *mobile* de las guías), app **solo
Rust** (sin TSX; los ejemplos de las guías se leen como su equivalente Rust:
`transition_*()`, `motion()`, `createMotion`, `LayoutAnimation`,
`reduceMotion()`). Los colores viven en `theme.json`; en código de
presentación solo van tokens (gate de hex ya en verde).

---

## 1. Tokens de motion (en `theme.json`, sección `cssVars.theme`)

Números leídos con `theme().number(...)`. Set pequeño y único para toda la app;
la guía permite afinar sus valores base al carácter de la app — Arpía es una
herramienta operativa densa para tablet, así que su rango interactivo es más
rápido que los defaults web (el PLAN.md fija 150–200 ms como núcleo).

| Token | Valor | Para |
|---|---|---|
| `motion-instant` | 120 ms | Lavado de hover, cambios de color |
| `motion-fast` | 150 ms | Press, estado de un control, **salidas** |
| `motion-base` | 200 ms | Moverse a un lugar: selección deslizante, swap de glyph, cross-fade |
| `motion-slow` | 300 ms | Revelados: entrada de pantalla, oleada de filas, pulso de skeleton |
| `motion-stagger` | 50 ms | Retardo por índice en oleadas (cap: primeras 10–12 filas) |
| `motion-distance-sm` | 4 pt | Label que sube al cambiar |
| `motion-distance-md` | 8 pt | Popup que desliza, filas que entran, dialog que sube |
| `motion-distance-lg` | 16 pt | Items entrando, revelados grandes |

### Easings (convención — el parser de themes no guarda curvas)

| Situación | Easing |
|---|---|
| Entrar / aparecer | ease-out |
| Entre dos lugares (selección, swap, cross-fade) | ease-in-out |
| Salir / desaparecer | ease-in — **salir más rápido que entrar** |
| Press (asentado suave) | `cubic-bezier(0.22, 1, 0.36, 1)` |

### Escalas

- Press: botones 0.97; icon buttons 0.95; **filas y rows profundizan el fondo
  en vez de escalar**. Enter de popups: desde 0.97.
- Duraciones cortas: la mayoría bajo 300 ms; feedback de puntero bajo 200 ms.
- Springs solo para lo que el usuario lanza/arrastra (crítico-amortiguados lo
  estructural); curvas temporales para todo lo demás.

### Reduced motion (regla global)

`reduceMotion()` se honra en toda la app: transiciones instantáneas, oleadas y
swaps no se reproducen, popups aparecen al instante, cambios de layout saltan,
animaciones continuas (dot respirante, spinner) descansan. Todo estado sigue
siendo comprensible con el motion apagado.

---

## 2. Feedback por capas en los controles (capa `ui`, P1.0.2)

Cada control interactivo responde al puntero/touch en capas pequeñas; la
definición vive en `src/ui/`, las pantallas no la re-estilan:

- **Hover**: lavado translúcido entra en `motion-instant` ease-out; no crece el
  control ni mueve vecinos. **Ausente en touch** (sin hover pegado tras tap);
  solo aplica al host de desarrollo en desktop.
- **Press**: escala ~0.97 (icon buttons 0.95) con asentado suave en
  `motion-fast`, o el fondo se profundiza (filas). El press feedback lo pone la
  app (`active:` / `activeStyle`); NSH no dibuja ninguno por defecto.
- **Glyph que cambia**: swap, no salto — el viejo icono encoge y se desvanece
  mientras el nuevo crece, `motion-base`. Un glyph que solo cambia de color,
  fade.
- **Label que cambia**: fade-in subiendo `motion-distance-sm`, en vez de
  reemplazar el texto en su sitio.
- **Cards**: no se elevan ni redimensionan en hover.
- **Disabled**: sin hover ni press.

---

## 3. Motion inventory — `WelcomeView` (P1.2.1)

Pantalla de identidad que se muestra en cada arranque: marca (nombre + logo +
bajada), 2–3 propuestas de valor, estado del entorno y botón **Iniciar**
gateado por el boot-run. Formato de la guía: cada clase de cambio listada;
"none" solo cuando la pantalla carece de esa clase de verdad.

| # | Cambio en la pantalla | Motion (herramienta + tokens) | Reduced motion |
|---|---|---|---|
| 1 | Press de **Iniciar** / **Reintentar** | Escala 0.97, asentado suave `cubic-bezier(0.22,1,0.36,1)`, `motion-fast` (hover lavado `motion-instant` solo en desktop) | Instantáneo |
| 2 | **Iniciar** deshabilitado durante prepare | Sin press/hover; el cambio a disabled es un fade de lavado `motion-instant` | Instantáneo |
| 3 | Label del botón cambia (Iniciar ↔ Preparando… ↔ Reintentar) | Fade-in subiendo `motion-distance-sm`, `motion-base` ease-out | Instantáneo |
| 4 | Texto "Preparando… X%" | **None** — el valor se refresca varias veces por segundo; texto plano | — |
| 5 | Barra de progreso del prepare | Determinada, `scaleX` sobre la track (transform, no width), fill `primary` sobre `muted`, ease-out `motion-base` entre actualizaciones | Salta al valor |
| 6 | Dot de estado del entorno (vivo) | **Dot respirante** (pulso de opacidad) `motion-slow` ease-in-out mientras prepara, color `warning`; `success` en listo, `destructive` en error, ambos quietos; el cambio de color es `motion-instant` | Descansa quieto (color cambia igual) |
| 7 | Entrada de la pantalla: marca | Rise `motion-distance-md` + fade-in, `motion-slow` ease-out — el único entrada sosegada de la app | Aparece estática |
| 8 | Entrada de las propuestas de valor | Oleada: filas entran desde `motion-distance-sm`, `motion-slow`, retardo índice × `motion-stagger` (3 filas, cap), una vez por entrada | Estáticas |
| 9 | Salida de la pantalla (Iniciar → MainPanel) | Welcome fade-out `motion-fast` ease-in (salir más rápido); el panel entra cross-fade `motion-base` ease-out + sus propias oleadas | Cambio instantáneo |
| 10 | Selección que se mueve | **None** — un solo acción en la pantalla, sin tabs ni menús | — |
| 11 | Superficie que abre/cierra | **None** — v1 sin menús, popovers ni dialogs en la bienvenida | — |
| 12 | Layout que cambia por acción del usuario | **None** — layout estático | — |
| 13 | Drag / swipe / throw liberado | **None** — sin gestos en la bienvenida | — |
| 14 | Loading / skeleton | **None** — la identidad se muestra al instante; el prepare se comunica con dot + barra + label (nada que "pop"ee) | — |

Notas:
- La navegación bienvenida ↔ panel es por señal dentro de una sola ventana
  (decisión del usuario 2026-12-20; `NavStack` con back del sistema es
  evolución). El cross-fade de la fila 9 es el "forward animates forward".
- El dot respirante y la barra son **componentes `ui` compartidos** con el
  MainPanel (la tira de estado los reusa): se crean una vez, en el cuerpo del
  componente, y su animación continua se pausa en reposo. La barra y el
  anillo (`ring_gauge`) viven en `src/ui/meter.rs`.

---

## 4. Motion inventory — `MainPanel` (P1.2.2) y secciones Terminal / Procesos

Panel con rail (Terminal, Procesos, Diagnóstico y Recursos) + área de
trabajo `flex-1` (archetype "sidebar workspace"). La tira de
estado/acciones del entorno (Preparar/Probar + status) vive aquí (tira
superior delgada; sin perder lo probado en P1-T).

**Adaptativo (cambio 2026-12-28)**: el layout responde a
`horizontal_size_class()` (en Android/escritorio, < 600 pt = `Compact`).
En `Regular` el rail es la columna lateral de 200 pt; en `Compact` es una
**barra inferior de tabs** (`ButtonSize::Tab`, icono sobre label, 56 pt)
y el área de trabajo ocupa todo el ancho. El cambio es reflow instantáneo
al rotar/redimensionar, sin animar layout ni remontar secciones (las
sesiones del terminal sobreviven). La tabla de Procesos angosta sus
columnas y gaps en `Compact` (`Est` como cabecera de estado).

| # | Cambio en la pantalla | Motion (herramienta + tokens) | Reduced motion |
|---|---|---|---|
| 1 | Press/hover de items del rail | Filas profundizan el fondo (no escalan); hover lavado `motion-instant` solo desktop; press `motion-fast` | Instantáneo |
| 2 | **Item actual del rail se mueve** | **Una sola selección deslizante** (animated value con `timing`, ease-in-out) entre Terminal ↔ Procesos, `motion-base` — el motion firma del panel | La selección salta |
| 3 | Cambio de sección (Terminal ↔ Procesos) | Cross-fade entre hermanas: saliente `motion-fast` ease-in, entrante `motion-base` ease-out; **sin slide** (hermanas) | Instantáneo |
| 4 | Entrada del contenido de una sección (primera vez que se abre) | Oleada: filas desde `motion-distance-sm`, `motion-slow`, `motion-stagger` por índice, **cap en las primeras 10–12 filas** (la lista de procesos puede ser larga); celdas recicladas y re-renders no reproducen nada | Estático |
| 5 | Label/status de la tira cambia (confirmado / preparando X% / error) | Fade-in subiendo `motion-distance-sm`, `motion-base`; dot respirante =convención de la fila 6 de WelcomeView (componente compartido) | Instantáneo |
| 6 | Estado de los botones Preparar/Probar mientras corren | Botón disabled (sin press feedback); mensaje de resultado = label swap (fila 5). Spinner solo si la capa `ui` lo trae (loading state del Button) | Instantáneo |
| 7 | Glyph que cambia en un control | **None en v1** — los iconos del rail son estáticos; cuando aparezcan swaps, convención shrink+grow `motion-base` | — |
| 8 | Superficie que abre/cierra | **None en v1** — sin menús/popovers/dialogs en el panel; cuando lleguen: popup crece desde la esquina de su trigger, `motion-slow` entra / `motion-fast` sale | Instantáneo |
| 9 | Layout que cambia por acción del usuario | **None** — el rail no colapsa por acción; el cambio de tamaño de ventana/rotación (Regular ↔ Compact) es reflow instantáneo de los mismos elementos (sin `LayoutAnimation`) | — |
| 10 | Drag / swipe / throw liberado | **None en v1** | — |
| 11 | Loading del **Procesos** (primera carga desde `/proc`) | Skeleton que pulsa lento (`motion-slow`, ciclo) y se desvanece mientras las filas reales hacen fade-in sobre él — *loading gives way, it does not pop* | Skeleton quieto; entrega instantánea |
| 12 | Progreso del prepare en la tira | Mismo dot + barra que WelcomeView (componentes compartidos) | Salta al valor |
| 13 | Apertura de sesión en **Terminal** | El hub multi-sesión **muda tal cual** (P1-T): su motion interno es existente y verificado; una sesión nueva entra con la oleada/fade del hub ya probado | Sin cambio |
| 14 | **Refresco periódico de Procesos** (data tick) | **None** — un tick de datos no reproduce nada; la lista se actualiza en su sitio (solo la primera carga olea, fila 11) | — |
| 15 | Salida del terminal (texto vivo) | **None** — celdas densas que se actualizan a alta frecuencia; el caret es comportamiento existente del emulador | — |
| 16 | Cambio Regular ↔ Compact (rotar/redimensionar) | Reflow instantáneo: rail lateral ↔ barra inferior de tabs (`ButtonSize::Tab`); las secciones montadas solo se ocultan/estiran, no se remontan | Igual |

Notas:
- La fila 2 (selección deslizante) y la 3 (cross-fade) son las dos motions que
  definen el panel; el resto es feedback de control y reglas de listas.
- Terminal (P1.2.3) y Procesos (P1.2.4) heredan este inventario; sus
  chequeos propios (tablet, ExecPort fake) siguen en el PLAN.md.

---

## 4b. Motion inventory — sección Recursos (monitor de NSH)

Sección `Recursos` del `MainPanel`: lecturas reactivas de `perf_stats()` de
NSH 0.11.1 (FPS, refresco de pantalla, frames descartados y memoria de
Arpía), refrescadas por la señal de NSH una vez por segundo mientras la
sección está visible (el monitor de plataforma se enciende al entrar y se apaga
al salir: `set_fps_enabled(true)`, `FpsMode::Hidden`). Hereda
el rail y el cambio de sección de §4 (v1: swap por `hidden()`; selección
deslizante y cross-fade siguen pendientes de la pasada de pulso).

| # | Cambio en la pantalla | Motion (herramienta + tokens) | Reduced motion |
|---|---|---|---|
| 1 | Press/hover del item «Recursos» del rail | Hereda §4 fila 1: la fila profundiza el fondo (no escala); hover lavado `motion-instant` solo desktop; press `motion-fast` | Instantáneo |
| 2 | Cambio de sección (cualquiera ↔ Recursos) | Hereda §4 fila 3: cross-fade entre hermanas; **sin slide** (v1 usa swap `hidden()`, sin transición) | Instantáneo |
| 3 | Actualización de lecturas cada 1 s (FPS, refresco, %, memoria) | **None** — tick de datos; el número se actualiza en su sitio, sin re-animar (como §4 fila 14) | — |
| 4 | Medidor de frames descartados | Barra compartida `ui::progress_bar`: determinada, `scaleX` (transform, no width), fill con gradiente de `primary` (`lighten` → `primary` → `darken`) sobre `muted`, ease-out `motion-base` entre lecturas (misma que §3 fila 5, ahora en `ui::meter`) | Salta al valor |
| 5 | Badge de estado del monitor (midiendo ↔ esperando lectura ↔ no disponible) | Label swap: fade-in subiendo `motion-distance-sm`, `motion-base`; color `motion-instant` | Instantáneo |
| 6 | Primera lectura / estado vacío | Texto plano + badge «esperando lectura»; sin skeleton (la lectura llega en ≤1 s y no hay forma que cargar) | Igual |
| 7 | Superficie que abre/cierra | **None** — v1 sin menús, popovers ni diálogos | — |
| 8 | Layout que cambia por acción del usuario | **None** — layout estático (una card de filas; en Compact las filas se angostan por el rail adaptativo §4 fila 16) | — |
| 9 | Drag / swipe / throw liberado | **None** | — |

---

## 4c. Motion inventory — memoria del guest (P1.4.3, sección Procesos)

La tira «Memoria del guest» vive bajo el contador de procesos: el agente
manda `GuestMemory` (`/proc/meminfo`: `MemTotal` y `MemAvailable`) en
cada snapshot/delta del feed; la UI lo proyecta a una señal y muestra el
% en uso (`ui::ring_gauge`) con los GB/MB disponibles y totales.

| # | Cambio en la pantalla | Motion (herramienta + tokens) | Reduced motion |
|---|---|---|---|
| 1 | Llega una lectura nueva de `/proc/meminfo` (o cambia el % en uso) | El arco del anillo lo anima un `AnimatedValue` (canvas nativo, `timing` ease-out `motion-base` de −π/2 al ángulo final); el número central y las cifras disponibles/total se actualizan en su sitio, sin animar el texto (tick de datos, §4b fila 3). El tono del arco (`primary` → `warning` → `destructive` según presión) se elige en el redraw | El arco salta al valor |
| 2 | Primera lectura / sin lectura | Texto de estado en su sitio («Esperando al agente…» → «Sin lectura de /proc/meminfo» → cifras); sin skeleton: el estado cuenta la causa | Igual |
| 3 | Ancho Compact | La tira mantiene el anillo de 64 pt y el texto toma el resto con `flex_1`; padding lateral menor (hereda §4 fila 16) | Igual |

---

## 5. Checklist de acabado (Finishing checklist, adaptado)

Se corre **en la app corriendo**, en light y dark, sobre cada pantalla que el
trabajo agregó o cambió; cada grupo se reporta como pasado o como lo que se
arregló. Un grupo no chequeado no está pasado. Las rows del inventario de su
pantalla se verifican una por una en la app y se dice cuáles se chequearon.

**Radios**
- [ ] Todo radio viene del theme (`radius` 8pt v1); sin valores one-off.
- [ ] v1 usa un solo radio (8pt) para superficies y controles; si la capa `ui`
      necesita partes más pequeñas (badges), nace como token (`radius-sm`), no
      como literal.
- [ ] Shapes anidados concéntricos (inner ≈ outer − gap); `rounded-full` solo
      en círculos/pills intencionales.
- [ ] Hijos, selección y contenido scrolleado quedan dentro de las esquinas.

**Tipografía**
- [ ] Tamaños de la escala, sin literales; jerarquía con ≤3–4 tamaños y 2
      pesos por pantalla.
- [ ] Fuente de UI para interfaz; mono solo para terminal, código, atajos y
      números alineados (`tabular-nums` en la columna PID de Procesos).
- [ ] Texto secundario con `muted-foreground`, no solo más pequeño; nada bajo
      12pt para lectura; body ≥16pt (mobile).
- [ ] Texto largo trunca o envuelve a propósito; funciona con tamaño de texto
      mayor (font scaling del sistema).

**Spacing y alineación**
- [ ] Gaps y paddings de la escala; el gap crece con la distancia de la
      relación; padding del componente, gap del padre.
- [ ] Spines de alineación nombrados; regiones hermanas comparten inset.
- [ ] Filas repetidas con lanes fijas (PID | nombre | estado en Procesos); un
      icono o badge ausente no mueve al resto.
- [ ] Números end-aligned con `tabular-nums`; hairlines dibujados una sola vez.

**Color y superficies**
- [ ] Todo color es token del `theme.json`; sin hex/RGB en código de
      presentación (gate en verde desde P1.0.1).
- [ ] Una acción primaria por superficie (Iniciar / sección activa del rail);
      colores fuertes, badges y alertas escasos.
- [ ] Estados de status (`success`/`warning`/`destructive`) con su label de
      texto — nunca solo color.
- [ ] Light y dark balanceados; sin colores de una paleta anterior.

**Touch (familia mobile — tablet)**
- [ ] Todo elemento presionable tiene estado press estilizado por la capa
      `ui`, visible en el frame del touch.
- [ ] Targets ≥48×48dp en rail y botones, aunque el control dibujado sea menor.
- [ ] Sin hover pegado tras tap; ninguna acción solo-puntero (los hover son
      solo del host de desarrollo desktop).
- [ ] Long-press/swipe para acciones secundarias siempre con alternativa
      visible (si llegan en v1.x).

**Capa `ui` (P1.0.2)**
- [ ] El código de features solo usa componentes `ui` y primitivas de layout;
      sin controles de `nsh/base` importados directamente, sin colores/radios/
      paddings/fuentes en llamadas.
- [ ] Cada control `ui` envuelve a su contraparte `nsh/base` (Button, Card,
      Input, Badge, Icon mínimo de Fase 1).
- [ ] Un solo `Button` = un press feedback, un focus ring, un disabled en toda
      la app.
- [ ] Iconos desde el componente `Icon` (una familia SVG, Lucide), coloreados
      por token; **nunca caracteres de texto ni emoji como iconos** — incluye
      los `✓`/`✗` de los mensajes de status actuales: al mudarse la tira al
      panel (P1.2.2) se reemplazan por Badge/Icon de `ui`.
- [ ] Botones, tabs, items de menú y filas con cursor default, nunca I-beam.

**Otros estados**
- [ ] Focus-visible ring en todo control alcanzable por teclado (host desktop
      y teclado de tablet), fuera del clip, con `ring` del theme.
- [ ] Selected, disabled y loading distintos entre sí y de hover.
- [ ] Icon-only buttons cuadrados, mismo tamaño dentro de un grupo, con label
      de accesibilidad.

**Motion y sonido**
- [ ] El inventario de motion de la pantalla existe (este archivo) y cada row
      se verificó en la app; se dice cuáles.
- [ ] Duraciones y easings de los tokens de motion; nada se mueve sin razón.
- [ ] Reduced motion chequeado: dot respirante y spinner descansan; oleadas y
      swaps no reproducen; selección salta.
- [ ] Sonido: none en v1 (la app no lo requiere).

**Accesibilidad y teclado (blocking)**
- [ ] La tarea principal se completa solo con teclado (host desktop + teclado
      de tablet): orden de Tab, flechas dentro del rail, Enter/Space activan.
- [ ] Todo control tiene rol y nombre (incluidos icon-only); chequeado con
      lector de pantalla en Android.
- [ ] Nada depende solo de color, motion o sonido; contraste sostiene en light
      y dark.

**Plataforma (tablet Android)**
- [ ] Tamaños y navegación de la familia mobile; safe areas respetadas; el
      teclado suave no tapa los inputs.
- [ ] Desviación acordada v1: navegación bienvenida ↔ panel por señal en una
      sola ventana (sin `NavStack`/predictive back del sistema — evolución
      registrada en PLAN.md P1.2.1).
- [ ] Chequeado al tamaño mínimo de ventana y con text-size mayor.

**Estados de contenido**
- [ ] Empty (sin sesiones / sin procesos aún), loading (skeleton), error
      (prepare fallido + reintento) y contenido largo (lista de procesos)
      diseñados, no en blanco.

---

## 6. Verificación de este documento

- Inventario y checklist derivados de las Design Guides de nsh.dev (secciones
  Motion, Finishing checklist, Establish the app's design system first) —
  revisión hecha al escribirlo (chequeo de P1.0.3).
- Los tokens de motion del inventario existen en `theme.json` y fueron
  validados con el parser real de `nsh-base` 0.10.1 (cero claves ignoradas).
- Las rows marcadas "verificar en la app" se chequean al completar P1.2
  (capturas light/dark + evidencia en tablet).