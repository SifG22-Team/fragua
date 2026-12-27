# Cifras de Fragua

Todo lo que medimos, cómo se repite y qué no dicen los números. El resumen está en el [README](../README.md) y el método, en
[Cómo demuestra Fragua](metodo.md).

## Cuánto demuestra

- **Las 29 respuestas** son 18 funciones demostradas, 7 que no reciben ni leen nada y se han comprobado ejecutándolas enteras, y 4 con
  un fallo y los valores que lo provocan. En las otras 12, Fragua dice que no lo sabe.
- **Lo que más ha subido** es la [calculadora](../ejemplos/calculadora.fra): de 1 función demostrada de 7 a las 7, sin cambiar el programa.
- **El tiempo esconde dos casos.** Los programas que cierra del todo, como `matrix` o `nbody`, los demuestra en unas 10 veces menos de
  lo que tarda en compilarlos. Lo que pesa es buscar fallos cuando no encuentra la demostración.
- **Los programas los hemos escrito nosotros:** muestran cómo avanza Fragua, no cómo se comportará con cualquier otro. Se repite con
  `python bench/meta.py`, y una prueba automática impide que las respuestas bajen de una versión a otra.
- **«No lo sé» existirá siempre.** Desde Turing se sabe que ningún programa puede decidirlo para todos los programas posibles. Lo que
  buscamos es que sea raro en los que se escriben de verdad.

### El camino

1. **Afirmaciones sobre todos los elementos.** *Hecho en la 0.4:* demuestra que un algoritmo ordena, y no solo que no se detiene.
2. **Demostrado y, por eso, más rápido.** *Hecho en la 0.4,* con `--prove`.
3. **Cerrar el hueco.** *Empezado en la 0.4:* descubre lo que un `struct` cumple siempre. Faltan 33 comprobaciones de 167, y el tiempo.
4. **Fragua demostrada con Fragua.** Empezando por su propia biblioteca.

## Velocidad

Fragua genera código nativo con LLVM, igual que Rust, y su rendimiento es parecido. Media geométrica de diez pruebas en Linux,
cuánto tarda cada lenguaje si Fragua tarda 1:

| | Fragua | Rust | Blood |
|:--|:--|:--|:--|
| ARM64 | 1 | 1,29 | 1,18 |
| x86-64 | 1 | 1,33 | 1,14 |

**Esta media favorece a Fragua más de lo que debería.** Dos de las diez pruebas, `lines` y `trees`, la inflan por motivos que no
tienen que ver con el lenguaje. Sin ellas, Rust queda en 1,08 y 1,02: casi un empate. En algunas pruebas gana Rust y en otras,
Blood. Estas medidas son de la 0.3.

### Lo demostrado corre más

Comprobar cada suma y cada posición cuesta tiempo, sobre todo porque impide al procesador hacer varias a la vez. Si está
demostrado que nunca fallan, sobran. `fragua build --prove` las quita, y solo esas:

| Milisegundos | Fragua | Fragua con `--prove` | Rust | Rust, comprobando sumas |
|:--|--:|--:|--:|--:|
| dot (multiplicar y sumar dos listas) | 591 | **86** | 91 | 268 |
| blur (suavizar una fila de grises) | 514 | **65** | 90 | 530 |

<sub>Windows ARM64, mejor de 15 ejecuciones alternas, el 27-12-2026. Los cuatro dan la misma salida. Los de Rust están escritos
igual, con índices; de otra forma quizá mejoren. Se repite con `python bench/demostrado/medir.py`.</sub>

No es magia ni ocurre siempre: en las diez pruebas de arriba, que no dicen nada sobre sus datos, `--prove` no cambia el tiempo de
forma apreciable. Estas dos dicen en un `requires` entre qué valores están los números, y con eso basta.

### Las diez pruebas y cómo interpretarlas

Milisegundos, mejor de 10 ejecuciones alternas en la misma máquina, el 24-12-2026. En negrita, el mejor de cada fila cuando
gana por más de un 5 %. Los programas hacen lo mismo y dan la misma salida.

| Prueba | Fragua | Rust | Blood | | Fragua | Rust | Blood |
|---|---|---|---|---|---|---|---|
| | *ARM64* | | | | *x86-64* | | |
| nbody (decimales) | **136** | 175 | 162 | | 147 | **128** | 170 |
| fannkuch (enteros y listas) | 122 | 129 | 122 | | 147 | 167 | 148 |
| trees (muchos objetos pequeños) | **59** | 177 | 77 | | **48** | 177 | 88 |
| words (textos y mapa) | 122 | 159 | **110** | | 156 | 207 | **129** |
| sort (5 millones de enteros, 3 veces) | 271 | 296 | **246** | | 366 | 359 | 342 |
| matrix | 124 | 120 | 122 | | 87 | 85 | **76** |
| fib (llamadas y sumas) | 360 | 350 | 562 | | 456 | 473 | 775 |
| lines (escribir y leer un millón de líneas) | **85** | 204 | 137 | | 96 | 400 | 92 |
| sums (struct, ordenar por clave, sumar) | 189 | 183 | 306 | | 218 | **189** | 336 |
| mandel (con todos los hilos) | 945 | 959 | 946 | | 1222 | 1235 | 1225 |

- **`lines`:** `println!` de Rust vacía la salida en cada línea. Con un `BufWriter` puesto a mano se acercaría mucho.
- **`trees`:** mide sobre todo el repartidor de memoria. Fragua trae el suyo y Rust usa el del sistema.
- **Fragua y Blood comprueban cada suma; Rust, optimizado, no.** Si Rust también las comprueba, `fib` le cuesta 562 y 944, y
  `sums`, 292 y 304.
- **Las versiones de [Blood](https://github.com/anomalyco/blood) las hemos escrito nosotros**, siguiendo su guía de rendimiento.
  Alguien que lo domine quizá las mejore. Es la 0.0.22, que avisa de que está en una fase muy temprana. Rust es 1.99.1.
- **`sort` usa el doble de memoria** que `sort_unstable` de Rust mientras ordena.

Se repite con `python bench/medir.py`.

## Comparación con Rattle y con Blood

| | Fragua | Rattle | Blood |
|---|---|---|---|
| Qué demuestra | la memoria; las promesas y que nada se detenga, si lo consigue | cualquier propiedad, hasta el ejecutable | la memoria, con huecos conocidos; las promesas se comprueban al ejecutar |
| Quién escribe la demostración | nadie | una persona o una IA; las de memoria suelen salir solas | – |
| Si no puede | busca un valor pequeño que falle | hay que ayudarle | busca un valor que falle, si escribes la prueba |
| En qué hay que confiar | en el demostrador, el compilador y LLVM | en su lógica, el primer paso del compilador y un modelo de x86 y Linux | en el compilador y LLVM |
| Dónde funciona | Windows y Linux, ARM64 y x86-64 | Linux x86-64 | macOS, Linux, Windows x86-64 (experimental) y WebAssembly |
| Bibliotecas | textos, archivos, mapas, hilos, internet, JSON, ventanas (Windows) y las de C | la estándar, al estilo de la de Rust | muchísimas: interfaz, SQL, HTTP… |

La velocidad de Rattle no la hemos medido: no publica ejecutables y construirlo lleva de cuatro a seis horas en 12 núcleos
con 32 GB, según su documentación.

## Cómo se pone a prueba

La batería (`cargo test`) pasa entera en Windows y Linux, en x64 y ARM64, antes de cada lanzamiento. Incluye:

- programas correctos, que se ejecutan también vigilando cada bloque de memoria;
- más de 170 programas con errores que el compilador debe rechazar;
- 105 promesas ciertas que debe demostrar y 114 falsas, que parecen ciertas y no puede dar por buenas;
- todos los programas otra vez con `--prove`, vigilando la memoria: tienen que hacer lo mismo;
- los ejemplos de la guía.

Además, tres programas inventan código sin parar para intentar desmentir a Fragua. `azar.py` altera funciones y busca alguna que
se detenga después de haberla dado por demostrada. `memoria.py` ejecuta las funciones que Fragua acepta en un modo en el que
tocar memoria liberada corta el programa. `structs.py` inventa programas y vigila que se cumpla lo que Fragua descubre de sus
`struct`. En las últimas búsquedas antes de publicar la 0.4, de 425 demostradas no se detuvo ninguna, de 6.734 ejecutadas ninguna
rompió la memoria, y en 217 programas no hubo nada descubierto que fuera mentira.

En la 0.3, en cambio, se les escapó una promesa falsa dada por buena. Está corregida y anotada en [CAMBIOS.md](../CAMBIOS.md).

Eso da confianza, pero no es una demostración. Por eso es tan útil que otras personas intenten romperla.

## Cómo está hecha

`lexer.rs` → `parser.rs` → `check.rs` (tipos) → `own.rs` (memoria) → `cg.rs` (LLVM IR) → clang

- `prove.rs` recorre cada función con letras en vez de números y busca qué se conserva en los bucles.
- `logic.rs` decide si algo se sigue de lo anterior: polinomios y símplex con fracciones exactas.
- `probe.rs` inventa valores y reduce los fallos.
- `lsp.rs` atiende a los editores.
