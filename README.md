<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/portada-dark.svg">
    <img alt="Fragua. Demuestra sola qué no puede fallar, y te enseña con qué falla lo demás." src="docs/img/portada-light.svg" width="100%">
  </picture>
</p>

<p align="center">
  <a href="#la-meta"><b>La meta</b></a> &nbsp;·&nbsp;
  <a href="#empezar"><b>Empezar</b></a> &nbsp;·&nbsp;
  <a href="docs/guia.md">Guía</a> &nbsp;·&nbsp;
  <a href="docs/metodo.md">Cómo demuestra</a> &nbsp;·&nbsp;
  <a href="ejemplos">Ejemplos</a> &nbsp;·&nbsp;
  <a href="CAMBIOS.md">Novedades</a> &nbsp;·&nbsp;
  <a href="README.en.md">English</a>
</p>

**Fragua es un lenguaje de programación compilado, con memoria segura y sin recolector de basura, que intenta demostrar por
su cuenta que tu programa no puede fallar.** Cuando lo consigue, queda demostrado para todos los valores posibles. Cuando
encuentra un fallo, enseña con qué valores ocurre. Y cuando no llega, lo dice.

> **Estado:** versión 0.4, experimental. Sirve para aprenderla, probarla y hacer programas pequeños. El lenguaje puede
> cambiar y no recomendamos usarla todavía en nada crítico.

## La meta

> **Que demostrar un programa cueste lo mismo que compilarlo.**

### Por qué

Casi todo el software se comprueba con pruebas: se ejecuta con unos cuantos valores y se mira si el resultado es el esperado.
Las pruebas encuentran errores, pero no pueden asegurar que no quede ninguno, porque solo cubren los casos que a alguien se le
ocurrieron.

Demostrar es distinto: es razonar sobre el programa, como en matemáticas, hasta asegurar algo para **todos** los casos. Se
hace desde hace décadas y funciona, pero sale muy caro. Un ejemplo conocido es seL4, el núcleo de un sistema operativo: para
demostrar 7.500 líneas de C se escribieron a mano unas
[200.000 líneas de demostración](https://trustworthy.systems/projects/OLD/l4.verified/numbers). Por eso se reserva para software muy concreto.

Creemos que una parte útil de ese trabajo puede hacerla el compilador, y que lo que falta para que se use a diario es que no
cueste nada pedirlo. Eso es lo que Fragua persigue.

### Cómo sabremos si hemos llegado

Una meta que no se mide no compromete a nada, así que la dividimos en cuatro partes. «Hoy» es la versión 0.4, en los 17
programas de [ejemplos/](ejemplos) y [bench/](bench), tal como están:

| | Meta | Hoy |
|:--|:--|:--|
| **Trabajo de la persona:** demostraciones que hay que escribir | ninguna | ninguna |
| **Alcance:** funciones sobre las que da una respuesta | 41 de 41 | **29 de 41** |
| **Detalle:** comprobaciones cubiertas, una a una | 167 de 167 | **134 de 167** (80 %) |
| **Tiempo:** cuánto tarda en demostrar, si compilar tarda 1 | 1 | alrededor de **4** |

Las 29 respuestas son de tres clases: **18** funciones demostradas, **7** que no reciben ni leen nada y se han comprobado
ejecutándolas enteras, y **4** con un fallo y los valores que lo provocan. En las otras 12, Fragua dice que no lo sabe.

En la 0.3 las demostradas eran 12. La diferencia está sobre todo en la [calculadora](ejemplos/calculadora.fra): antes demostraba 1
función de 7 y ahora las 7, sin haber cambiado el programa. Fragua descubre sola que la posición por la que va leyendo nunca cae
fuera del texto ni en mitad de una letra. Eso vale para lo que ese programa puede hacer, y la respuesta lo dice.

Ese 4 es una suma y esconde dos casos muy distintos. Los programas que cierra del todo, como `matrix` o `nbody`, los demuestra en unas 10
veces menos de lo que tarda en compilarlos. Lo que pesa es buscar fallos cuando no encuentra la demostración, así que mejorar el
alcance mejora también el tiempo.

Esos programas los hemos escrito nosotros: las cifras muestran cómo avanza Fragua, no cómo se comportará con cualquier
programa. Se repiten con `python bench/meta.py`, y una prueba automática impide que las respuestas bajen de una versión a otra.

### Lo que la meta no dice

Ningún programa puede decidir, para todos los programas posibles, si fallan o no: es un límite matemático conocido desde
Turing. La respuesta «no lo sé» existirá siempre. Lo que buscamos es que sea rara en los programas que se escriben de verdad.

### El camino

1. **Afirmaciones sobre todos los elementos.** *Hecho en la 0.4:* demuestra que un algoritmo ordena, y no solo que no se detiene.
2. **Demostrado y, por eso, más rápido.** *Hecho en la 0.4,* con `--prove`: las comprobaciones demostradas no van en el programa.
3. **Cerrar el hueco.** *Empezado en la 0.4:* descubre por su cuenta lo que un `struct` cumple siempre. Faltan 33 comprobaciones de 167, y el tiempo.
4. **Fragua demostrada con Fragua.** Empezando por su propia biblioteca.

## Un ejemplo

Esta función calcula el precio medio de un carrito de la compra. No lleva ninguna anotación:

```
struct Cart { prices: List<int> }

fn average(c: Cart) -> int {
    var total = 0
    for p in c.prices { total += p }
    total / c.prices.len()
}
```

```
$ fragua prove --all carrito.fra
  se para   average
              con c = Cart { prices: [] }: división entre cero
              en carrito.fra:6:11
              sin demostrar en la línea 5
```

Dice dos cosas. La primera, que con un carrito vacío la función divide entre cero, en la línea 6: no es una sospecha, porque la
ha ejecutado con ese valor. La segunda, que no puede asegurar que la suma de la línea 5 quepa siempre en un entero. Es cierto:
con precios lo bastante grandes, no cabe. *(Hemos quitado de la salida la línea de `main` y el resumen.)*

### Qué significa cada respuesta

| Respuesta | Qué asegura |
|:--|:--|
| **nada la para** | Con ningún valor permitido hay un desbordamiento, una división entre cero, una posición inexistente ni un `panic`, tampoco en lo que llama |
| **se para** | Hay un fallo real: se ha ejecutado con esos valores y se ha detenido |
| **podría pararse** | No lo sabe. Indica qué líneas quedan por cubrir |

Lo que no se demuestra no se ignora: se comprueba mientras el programa funciona y, si falla, el programa se detiene con un
mensaje en vez de seguir con un dato erróneo.

### Cómo lo hace

1. **Recorre la función con letras en vez de números** y sigue todos los caminos a la vez.
2. **En cada sitio peligroso anota lo que tiene que cumplirse:** que el divisor no sea cero, que la posición exista, que la
   suma quepa.
3. **Supone lo contrario y busca una contradicción**, con aritmética exacta. Solo dice que sí cuando la encuentra.
4. **En los bucles busca lo que se cumple en todas las vueltas**, que es lo que en otras herramientas suele escribir la persona.
5. **Si no lo cierra, prueba miles de valores** y reduce el primer fallo al caso más pequeño que encuentra.

El documento [Cómo demuestra Fragua](docs/metodo.md) lo explica entero: qué significa cada respuesta, de qué depende que sea
cierta, qué no entiende todavía y cómo se mide.

## Promesas

Además de no fallar, una función puede prometer algo sobre su resultado. `requires` es lo que pide a quien la llama y
`ensures`, lo que garantiza a cambio. Una forma útil de usarlo es escribir la versión clara, después la rápida, y prometer que
dan lo mismo:

```
fn fib(n: int) -> int { if n < 2 { n } else { fib(n - 1) + fib(n - 2) } }

fn fast_fib(n: int) -> int
    requires n >= 0
    ensures result == fib(n)
{
    var a = 0
    var b = 1
    for _ in 0..n {
        let next = a + b
        a = b
        b = next
    }
    a
}
```

```
$ fragua prove promesa.fra
  demostrado   fast_fib
                 se para con n = 92: el resultado no cabe en el tipo del número
```

Para demostrarlo, Fragua ha descubierto por su cuenta que, tras `k` vueltas, `a` vale `fib(k)` y `b` vale `fib(k + 1)`. Con eso,
la promesa queda demostrada para todo `n`, y no solo para los valores probados. También avisa de que, a partir de 92, la cuenta
no cabe en un entero de 64 bits: en ese caso el programa se detiene, nunca devuelve un número falso.

### Sobre listas enteras

Desde la 0.4, una promesa puede hablar de todos los elementos de una lista. Esta función promete que al terminar la lista está
ordenada y que tiene lo mismo que antes, sin perder ni repetir nada:

```
fn sort_it(mut l: List<int>)
    ensures l.is_sorted() && same_items(l, old(l))
{
    for i in 1..l.len() {
        var j = i
        while j > 0 && l[j - 1] > l[j] {
            l.swap(j - 1, j)
            j -= 1
        }
    }
}
```

```
$ fragua prove ordenar.fra
  demostrado   sort_it
```

Queda demostrado para cualquier lista, y nadie ha tenido que explicar por qué funcionan los dos bucles. Si escribes `<` en vez
de `>`, responde `FALSO` y enseña una lista con la que falla: `[1, 0]`.

En [ejemplos/demostrado](ejemplos/demostrado) está entero, con una búsqueda que si dice «no está» es que no está, y un reloj que
nunca marca las 25:

```
struct Clock { hour: int, minute: int }
    requires hour >= 0 && hour < 24
    requires minute >= 0 && minute < 60
```

Muchas veces ni siquiera hace falta escribirlo: `fragua prove --all` descubre qué cumple siempre cada `struct` en tu programa, y te lo
enseña.

## El lenguaje

Las palabras clave son las habituales, en inglés. Los mensajes de error, en español y en inglés.

- **Memoria segura.** Cada valor tiene un solo dueño y se libera solo cuando deja de usarse. El compilador rechaza lo que
  usaría memoria ya liberada o cambiaría un dato mientras otro lo mira. No hay recolector de basura ni hay que escribir
  anotaciones de vida (`'a`), como a veces ocurre en Rust: las deduce, también entre funciones.
- **Números que no engañan.** Una suma que no cabe detiene el programa, también en la versión optimizada. Si quieres que dé la
  vuelta, lo dices: `+%`.
- **Varios hilos.** `l.par_map(…)` reparte el trabajo entre los núcleos. Si dos hilos pudieran cambiar lo mismo, no compila.
- **Pruebas con cualquier valor.** `test "…"(l: List<int>)` recibe miles de listas inventadas y, si una falla, la reduce.
- **Biblioteca.** Textos, archivos, mapas, conjuntos, hilos, internet (`use net`), JSON (`use json`) y, solo en Windows,
  ventanas (`use window`).
- **C.** `extern "sqlite3" fn …` permite usar cualquier librería de C.

<details>
<summary><b>Un servidor web</b></summary>

```
use net

fn main() -> Result<(), String> {
    var server = Server.open(8080)?
    var visits = 0
    loop {
        let q = server.next()
        visits += 1
        if q.path == "/" { q.html("<h1>Visita {visits}</h1>") } else { q.file("web") }
    }
}
```

La lectura de las peticiones está escrita en Fragua y demostrada: nada de lo que envíe un desconocido puede detenerla. Lo
mismo vale para el lector de JSON. La parte de `net` que habla con el sistema operativo está en C; esa no está demostrada, y
Fragua lo indica en su respuesta.

</details>

<details>
<summary><b>Una aplicación con ventana</b></summary>

```
use window

fn main() {
    var w = Window.open("Contador", 360, 200)
    var n = 0
    while w.next() {
        w.text(24, 64, "Has pulsado {n} veces")
        if w.button(24, 110, 120, 40, "Sumar") { n += 1 }
    }
}
```

El programa es un bucle: en cada vuelta se dibuja la ventana entera y cada botón dice si lo acaban de pulsar. Un ejemplo más
completo, con casillas y texto, está en [ejemplos/ventana.fra](ejemplos/ventana.fra).

</details>

La [guía](docs/guia.md) enseña el lenguaje entero, con ejemplos que se comprueban en cada versión.

## Empezar

**1. Descarga Fragua** para tu sistema desde [Releases](../../releases), descomprímela y añade la carpeta al PATH.

| Tu equipo | Archivo |
|:--|:--|
| Windows con Intel o AMD | `fragua-windows-x64.zip` |
| Windows con Snapdragon (ARM64) | `fragua-windows-arm64.zip` |
| Linux x64 | `fragua-linux-x64.tar.gz` |
| Linux ARM64 | `fragua-linux-arm64.tar.gz` |

Todavía no hay versión para Mac.

**2. Instala `clang`** (versión 18 o posterior). Fragua traduce tu programa y `clang` crea el ejecutable:

```
winget install MartinStorsjo.LLVM-MinGW.UCRT     # Windows
sudo apt install clang lld                       # Ubuntu
```

Después, abre una terminal nueva para que lo encuentre.

**3. Crea tu primer programa y ejecútalo:**

```
fragua new hola
fragua run hola
```

| Orden | Para qué |
|:--|:--|
| `fragua run programa.fra` | compilar y ejecutar |
| `fragua build programa.fra` | crear el ejecutable |
| `fragua test programa.fra` | pasar las pruebas |
| `fragua prove programa.fra` | demostrar lo que prometen tus funciones |
| `fragua prove --all programa.fra` | mirar, además, si algo puede detener cada función |
| `fragua build --prove programa.fra` | crear el ejecutable sin las comprobaciones que ya están demostradas |

**En tu editor.** La extensión para VS Code, Brasa Code y Cursor marca los errores mientras escribes, completa, y encima de
cada promesa indica si está demostrada. Descarga `fragua.vsix` de [Releases](../../releases) e instálala:

```
code   --install-extension fragua.vsix      # VS Code
bscode --install-extension fragua.vsix      # Brasa Code
```

Si no encuentra Fragua, indícale dónde está en el ajuste `fragua.ruta`. No ejecuta tu código hasta que se lo pides. Para otros
editores, mira la [guía](docs/guia.md#en-tu-editor).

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

<details>
<summary><b>Las diez pruebas y cómo interpretarlas</b></summary>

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

</details>

## Otros proyectos

Demostrar programas no es idea nuestra, y otros llegan mucho más lejos que Fragua en lo que demuestran:

- **[Rattle](https://github.com/anthropics/rattle)**, de Anthropic, puede demostrar cualquier propiedad de un programa, hasta el
  ejecutable. A cambio, casi todas las demostraciones las tiene que escribir alguien, sea persona o IA.
- **[SPARK](https://docs.adacore.com/spark2014-docs/html/ug/en/source/silver_level.html)**, basado en Ada, demuestra desde hace
  años que un programa no tiene errores al ejecutarse, y se usa en software crítico. En los bucles puede hacer falta que la
  persona escriba el invariante.

Fragua elige otro equilibrio: demuestra propiedades más sencillas, a cambio de no pedir nada.

<details>
<summary><b>Comparación con Rattle y con Blood</b></summary>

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

</details>

## Qué garantiza y qué no

**Garantiza**, si el compilador no tiene errores:

- No compila lo que usaría memoria ya liberada, la liberaría dos veces, cambiaría algo mientras otro lo mira o dejaría a dos
  hilos pisarse.
- Los números que no caben y las posiciones que no existen se comprueban siempre, también en el programa optimizado. Con
  `--prove`, salvo donde está demostrado que no puede ocurrir.
- Lo que aparece como demostrado se cumple para todos los valores que admite la función, siempre que termine.

**No garantiza:**

- **Que el compilador no tenga errores.** Está muy probado, pero no demostrado. Un error del demostrador podría dar por cierta
  una promesa falsa. No puede romper la memoria, porque esas comprobaciones se quedan en el programa, salvo que lo compiles
  con `--prove`: entonces te fías del demostrador también para eso.
- **Que un programa termine**, ni que no se quede sin memoria o sin pila.
- **Lo que hagan las funciones de C.** Si las declaras mal, pueden romper la memoria.
- **Que el programa haga lo que querías.** Solo se demuestra lo que está escrito.

**Todavía faltan** los *traits*, los paquetes, los servidores `https`, las ventanas fuera de Windows, una versión para Mac y dar
una función de Fragua a C.

<details>
<summary><b>Cómo se pone a prueba</b></summary>

La batería (`cargo test`) pasa entera en Windows y Linux, en x64 y ARM64, antes de cada lanzamiento. Incluye:

- programas correctos, que se ejecutan también vigilando cada bloque de memoria;
- más de 170 programas con errores que el compilador debe rechazar;
- 105 promesas ciertas que debe demostrar y 114 falsas, que parecen ciertas y no puede dar por buenas;
- todos los programas otra vez con `--prove`, vigilando la memoria: tienen que hacer lo mismo;
- los ejemplos de la guía.

Además, tres programas inventan código sin parar para intentar desmentir a Fragua. `azar.py` altera funciones y busca alguna que
se detenga después de haberla dado por demostrada. `memoria.py` ejecuta las funciones que Fragua acepta en un modo en el que
tocar memoria liberada corta el programa. `structs.py` inventa programas y vigila que se cumpla lo que Fragua descubre de sus
`struct`. En la versión final de la 0.4, de 306 demostradas no se detuvo ninguna, de 4.371 ejecutadas ninguna rompió la memoria, y
en 146 programas no hubo nada descubierto que fuera mentira.

En la 0.3, en cambio, se les escapó una promesa falsa dada por buena. Está corregida y anotada en [CAMBIOS.md](CAMBIOS.md).

Eso da confianza, pero no es una demostración. Por eso es tan útil que otras personas intenten romperla.

</details>

<details>
<summary><b>Cómo está hecha y cómo construirla</b></summary>

Unas 17.500 líneas de Rust sin dependencias, más la biblioteca en Fragua (`std/`) y unas 2.000 líneas de soporte en C (`rt/`).
Con Rust instalado, `cargo build --release` deja el compilador en `target/release`.

`lexer.rs` → `parser.rs` → `check.rs` (tipos) → `own.rs` (memoria) → `cg.rs` (LLVM IR) → clang

- `prove.rs` recorre cada función con letras en vez de números y busca qué se conserva en los bucles.
- `logic.rs` decide si algo se sigue de lo anterior: polinomios y símplex con fracciones exactas.
- `probe.rs` inventa valores y reduce los fallos.
- `lsp.rs` atiende a los editores.

</details>

## Licencia y contacto

[MIT](LICENSE-MIT) o [Apache 2.0](LICENSE-APACHE), a tu elección. Lo que compiles con Fragua es tuyo. La procedencia de cada
idea está en [LICENCIAS.md](LICENCIAS.md).

Dudas y errores: **[support@sifg.net](mailto:support@sifg.net)**. Lo que más nos ayuda es un programa que Fragua acepte y rompa la
memoria, o una función que diga haber demostrado y sea falsa.

<p align="center"><sub>Un proyecto de <a href="https://www.sifg.net">SifG22</a></sub></p>
