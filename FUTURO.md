# FUTURO — Futuras implementaciones

Archivo exclusivo para ideas e implementaciones futuras que **aún no están
comprometidas**. Cuando el socio aprueba un ítem, se promueve a `PLAN.md`
(con número de fase y criterio de éxito medible). Regla de la casa: ningún
ítem entra al backlog solo por sonar bien — cada uno llega con su porqué,
su beneficio y cómo se mediría.

Formato por ítem: **qué** / **porqué** / **cómo (teoría)** / **semilla**
(qué ya existe sobre lo que apoya) / **estado**.

---

## Higiene de builds como fundamento del IDE (2026-12-24 — solo teoría)

Origen: tras limpiar 41 GB de `target/` e instalar sccache (ver TRABAJO.md
§Higiene y almacenamiento; medido: 41 GB → 3.2 GB, −92 %), el socio pidió
las ventajas y cómo aplicarlas al IDE Arpía. Principio transferible:
**separar la capa estable de la volátil, cachear la estable y poner
presupuesto a todo**.

### F.1 — Entorno en dos capas (estable + volátil)

- **Qué**: el IDE monta por proyecto un entorno base cacheado (rootfs
  Ubuntu + toolchain + deps del sistema: gtk4, nsh-*, tokio…) separado de
  la capa volátil (el código del usuario, que cambia por segundo).
- **Porqué**: el primer build de un proyecto nuevo pasa de minutos a
  segundos; las deps del sistema se compilan una vez y se comparten entre
  todos los proyectos.
- **Cómo (teoría)**: caché de deps del sistema (sccache o equivalente) en
  el store + capa de rootfs base por proyecto. sccache no cachea los bins
  (linker), pero las deps son el grueso del build frío (413 de 524
  solicitudes en la medición del 2026-12-24).
- **Semilla**: el marker de rootfs validado con sha256 (P1.5.5) ya es
  direccionado por contenido; el `CARGO_HOME` compartido con sccache ya
  está instalado (config global de 2026-12-24).
- **Estado**: teoría — no aprobado.

### F.2 — "Reconstruir de cero" como función

- **Qué**: botón de *rebuild limpio* en el IDE que borra el `target/` del
  proyecto y reconstruye desde caché sin castigo.
- **Porqué**: con caché caliente, `rm -rf target` es barato → válvula de
  seguridad contra cualquier estado corrupto. Un IDE tradicional en tablet
  no puede ofrecer esto (rebuild = sentencia de horas).
- **Cómo (teoría)**: flujo clean + rebuild apoyado en la caché de F.1; el
  IDE mide y reporta el tiempo ahorrado (F.3).
- **Semilla**: regla medida el 2026-12-24 — tras limpiar, las deps pegan
  en caché y solo se re-linkean los bins.
- **Estado**: teoría — no aprobado.

### F.3 — Núcleo observable: stats para todo

- **Qué**: el IDE reporta su estado medible: tiempo de build, disco usado,
  hits de caché, RSS por proceso, tiempo ahorrado.
- **Porqué**: un IDE confiable es un IDE que se reporta; es la misma
  disciplina de los labs rojo/verde + ledger, aplicada a Arpía misma.
- **Cómo (teoría)**: expor stats tipo `sccache -s` en la vista
  Diagnóstico (ya existe: 5 chequeos); ledger de métricas por proyecto.
- **Semilla**: labs rojo/verde, ledger `metrics/`, vista Diagnóstico.
- **Estado**: teoría — no aprobado.

### F.4 — RAM como presupuesto de primera clase

- **Qué**: presupuesto explícito por operación del IDE (build, extracción,
  run): tope de jobs, nivel de debug, tamaño de cachés, RSS pico esperado.
- **Porqué**: en Android el LMK es el árbitro — si una operación se come
  la memoria, Android mata el IDE (lección del 2026-12-24: jcode murió a
  mitad de sesión y se perdió el contexto).
- **Cómo (teoría)**: presupuesto configurable por operación; el IDE
  rechaza o degrada la operación que lo exceda (p. ej. jobs=2 en vez de 4
  si el sistema ya viene apretado).
- **Semilla**: `jobs = 4` global + `debug = 1` + caché sccache con tope
  10G (instalados el 2026-12-24).
- **Estado**: teoría — no aprobado.

### F.5 — Patrones de caché avanzados (siguiente paso)

- **Qué**: (a) patrón *lib + bin delgado* — sccache no cachea
  bins/cdylibs porque llaman al linker; mover la lógica pesada a libs
  cacheables hace los rebuilds de las propias herramientas de Arpía
  (arpia-inspect) casi instantáneos. (b) GC tipo LRU de cachés por
  proyecto — aplicar la filosofía "resultado medible suma 1" al disco:
  expular lo no usado, medir antes de expulsar. (c) caché precalentada en
  el store — las deps del sistema viajan listas, el primer arranque de un
  proyecto nuevo sale caliente.
- **Porqué**: cierran el círculo de F.1/F.2 — el costo marginal de un
  proyecto nuevo tiende a cero.
- **Cómo (teoría)**: ver cada sub-ítem; ninguno medido todavía.
- **Semilla**: limitación del linker documentada por sccache; topes y
  stats ya operativos.
- **Estado**: teoría — no aprobado.

---

## Ítems promovidos

(Cuando el socio apruebe un ítem, se mueve aquí con su número de PLAN.md y
su criterio de éxito medible.)