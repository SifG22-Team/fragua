# Licencias

- **Fragua:** licencia MIT o Apache 2.0, a elegir ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
- **Dependencias del compilador:** ninguna aparte de la biblioteca estándar de Rust.
- **LLVM/clang** no se incluye: se usa el que esté instalado (Apache 2.0 con excepción LLVM).
- **Algoritmos conocidos, escritos de nuevo aquí:** splitmix64 (dominio público) e introsort. La
  ordenación de trozos pequeños (`__four` y `__merge` en `std/core.fra`) sigue el diseño de la
  biblioteca estándar de Rust (MIT o Apache 2.0), sin copiar su código.
- **`bench/`:** nbody, fannkuch y binary-trees son problemas clásicos del *Computer Language
  Benchmarks Game*, con código propio.
- **El demostrador** (`src/logic.rs`, `src/prove.rs`) está escrito desde cero con ideas conocidas:
  símplex con la regla de Bland, eliminación de igualdades, sumas de potencias, búsqueda de
  invariantes por descarte (como *Houdini*) y aprender de cada contradicción (como los resolvedores
  *CDCL*). La reducción de fallos sigue la idea de *Hypothesis*
  (reducir los números sorteados, no los valores). No contiene código de ninguno.
- **Rattle** (Apache 2.0) ha servido de inspiración; no hay código suyo aquí.
