# Cambios

## 0.4.0

Fragua ya puede demostrar que un algoritmo ordena, y lo que demuestra corre más. Sigue siendo experimental:
el lenguaje puede cambiar.

**Lo nuevo**

- **Promesas sobre listas enteras.** `all x in l { … }` y `any x in l { … }`, con una lista o un rango, y
  `old(…)`, lo que valía algo al entrar en la función. Con `l.is_sorted()` y `same_items(a, b)` se escribe
  «ordena sin perder nada», y `fragua prove` lo demuestra solo para ordenaciones de varios tipos, búsquedas,
  máximos o mezclas. Lo que se conserva en cada vuelta lo encuentra él.
- **Struct que siempre cumplen algo.** Un `struct` puede llevar `requires`. Se comprueba al crearlo y tras cada
  cambio, y a cambio el demostrador lo da por sabido. Los cambios en líneas seguidas se comprueban juntos.
- **Y si no lo escribes, lo descubre.** `fragua prove --all` averigua qué cumple siempre cada `struct` en tu
  programa: que una hora es menor que 24, que dos listas miden lo mismo, que una posición cae dentro de un
  texto. La calculadora de los ejemplos, sin cambiarle nada, pasa de 1 función demostrada de 7 a todas.
- **Sigue más bucles:** `for mut`, los que van del revés, y `map`, `filter`, `fold` y `count` con lo que hace la
  función que les das.
- **Lo demostrado corre más.** `fragua build --prove` (también `run` y `test`) no pone las comprobaciones que
  consigue demostrar. En bucles sobre listas de números puede ir varias veces más rápido; en otros programas
  no se nota. Con esa opción te fías del demostrador también para la memoria.
- `texto.is_boundary(i)`: si en `i` empieza una letra.
- El demostrador razona mejor cuando hay muchos casos, y entra en funciones cortas que tienen un bucle.
- El editor conoce lo nuevo y enseña lo que cumple cada `struct`.
- Una ordenación demostrada, en `ejemplos/demostrado`.

**Fallos corregidos**

- **`prove` podía dar por demostrada una promesa falsa** si en el bucle había un límite calculado con algo que
  cambia en cada vuelta, como `i < n / (m + 1)` cuando `m` crece. Estaba en la 0.3.0.
- **Un `ensures` que hablaba de un parámetro `move` leía memoria ya liberada** al comprobarse. También en la 0.3.0.
- Muy de vez en cuando, `prove` se cerraba de golpe mientras buscaba un ejemplo.

Si usas la 0.3.0, actualiza: los dos primeros afectan a programas que compilaba sin avisar.

**Cómo instalarlo**

Como la 0.3.0: baja el paquete de tu sistema de aquí abajo, descomprímelo, pon la carpeta en el PATH e instala
`clang` 18 o posterior (en Windows, `winget install MartinStorsjo.LLVM-MinGW.UCRT`; en Ubuntu,
`sudo apt install clang lld`). Para el editor, `fragua.vsix`.

## 0.3.0

La primera versión pública. Fragua sigue siendo experimental: el lenguaje puede cambiar.

**Lo nuevo**

- **Internet** con `use net`: `Http.get(url)?`, y un servidor en un bucle normal. Está demostrado que
  nada de lo que envíe un desconocido puede pararlo, si la parte en C que habla con el sistema cumple.
- **JSON** con `use json`, también demostrado entero.
- **Ventanas** con `use window` (de momento, solo en Windows): botones, casillas, texto y dibujo.
- **Librerías de C** con `extern "sqlite3" fn …`, con contratos que se comprueban al ir y al volver.
- Textos de varias líneas entre `"""`, con los valores en `{{valor}}`.
- `fragua prove --all` enseña con qué valores se para cada función, entra en la biblioteca y sigue los
  cambios hechos dentro de un `match mut`.
- Si vienes de otro lenguaje, los errores te dicen cómo se llama aquí lo que buscas (`file_exists` →
  `exists`, `collect` → `to_list`…) y cómo envolver un valor (`Int(x)`).
- `words()`, `chars()`, `split()` y `lines()` tienen `to_list()`; un `Option<&int>` vale donde se pide un
  `Option<int>`, y `ok_or("texto")?` se convierte solo.
- `fragua run` a secas usa el `main.fra` de la carpeta, y `fragua run carpeta`, el suyo.

**Fallos corregidos**

- `prove --all` podía decir «nada la para» de una función que incumplía su `ensures`, o cuyo contrato
  se desbordaba al calcularse.
- **Las listas de referencias, como las que dan `keys()` y `values()` de un mapa, rompían la memoria.**
- `var t = m.entry(…)` guardaba una copia y los cambios se perdían sin avisar: ahora no compila.
- Buscar un texto en otro vacío (`"".contains("ab")`) podía leer memoria ajena con `clang` 18.
- Comparar u ordenar textos vacíos hacía en C una operación que C no define. No daba resultados falsos,
  pero con `--debug-memory` cortaba el programa en Linux.
- Se rechazaba cambiar una lista y recorrerla después dentro de otro bucle, que es correcto.
- Se rechazaba guardar `s.words().to_list().filter(…)` sin una variable en medio, que es correcto.
- Un número que no cabe en su tipo dentro de un `match` se aceptaba y coincidía con otro.
- Un archivo que no es UTF-8 daba un error que señalaba a la biblioteca.

**Cómo instalarlo**

1. Baja el paquete de tu sistema de aquí abajo, descomprímelo y pon la carpeta en el PATH.
2. Instala `clang` 18 o posterior. En Windows, `winget install MartinStorsjo.LLVM-MinGW.UCRT`; en
   Ubuntu, `sudo apt install clang lld`.
3. `fragua new hola` y `fragua run hola`.

La extensión para VS Code, Brasa Code y Cursor es `fragua.vsix`. Dudas y fallos: support@sifg.net.
