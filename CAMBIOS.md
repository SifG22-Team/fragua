# Cambios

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
