<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/portada-dark.svg">
    <img alt="Fragua. Demuestra sola qué no puede fallar, y te enseña con qué falla lo demás." src="docs/img/portada-light.svg" width="100%">
  </picture>
</p>

<p align="center">
  <a href="#empezar"><b>Empezar</b></a> &nbsp;·&nbsp;
  <a href="docs/guia.md">Guía</a> &nbsp;·&nbsp;
  <a href="ejemplos">Ejemplos</a> &nbsp;·&nbsp;
  <a href="CAMBIOS.md">Novedades</a> &nbsp;·&nbsp;
  <a href="README.en.md">English</a>
</p>

**Fragua es un lenguaje de programación compilado y tan rápido como Rust, que revisa tu código por ti.** De cada
función te dice una de estas cosas: que nada puede pararla, con qué valores exactos se para, o que todavía
no lo sabe. Tú no escribes ninguna demostración.

> Versión 0.3, experimental: sirve para probarla y hacer programas pequeños, y el lenguaje aún puede cambiar.

## Míralo en diez segundos

Una función normal, sin ninguna pista. ¿Ves el fallo?

```
struct Cart { prices: List<int> }

fn average(c: Cart) -> int {
    var total = 0
    for p in c.prices { total += p }
    total / c.prices.len()
}
```

Fragua sí:

```
$ fragua prove --all carrito.fra
  se para   average
              con c = Cart { prices: [] }: división entre cero
              en carrito.fra:6:11
```

Con el carrito vacío, divide entre cero. No has escrito una prueba ni se te ha ocurrido el caso: lo ha
encontrado ella. (Salida resumida.)

## Empezar

**1. Descarga Fragua** para tu sistema desde [Releases](../../releases), descomprímela y añade la carpeta al PATH.

| Tu equipo | Archivo |
|:--|:--|
| Windows con Intel o AMD | `fragua-windows-x64.zip` |
| Windows con Snapdragon (ARM64) | `fragua-windows-arm64.zip` |
| Linux x64 | `fragua-linux-x64.tar.gz` |
| Linux ARM64 | `fragua-linux-arm64.tar.gz` |

Todavía no hay versión para Mac.

**2. Instala `clang`** (versión 18 o posterior), que Fragua usa para crear los ejecutables:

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
| `fragua prove --all programa.fra` | mirar todas las funciones: cuáles no puede parar nada y cuáles sí |

¿Ya programas? La [guía](docs/guia.md) enseña el lenguaje entero con ejemplos que puedes copiar.

## Qué puedes hacer con ella

### Prometer algo y que quede demostrado

Escribes la versión clara, luego la rápida, y prometes que dan lo mismo. `requires` es lo que la función pide y
`ensures`, lo que promete:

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

Lo ha demostrado para **todos** los números, no para unos cuantos. Y de paso avisa de que a partir de 92 las
cuentas ya no caben en un entero: en ese caso el programa se detiene con un error, nunca da un número falso.

Si no consigue demostrar algo, lo dice y prueba miles de valores. Si es falso, enseña el caso más pequeño que lo rompe.

### Una web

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

La parte que entiende las peticiones está demostrada entera: **nada de lo que envíe un desconocido puede
pararla**. Pedir una página es una línea: `Http.get("https://example.com")?.text()`. El lector de JSON (`use json`)
también está demostrado entero.

### Una ventana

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

Un bucle y variables normales. La lista de tareas de [ejemplos/ventana.fra](ejemplos/ventana.fra) son 30 líneas y un
`.exe` de 35 KB. De momento, solo en Windows.

### Y además

- **Memoria segura sin esfuerzo.** Sin recolector de basura, y sin las anotaciones de vida (`'a`) de Rust.
- **Varios hilos sin peligro.** `l.par_map(…)` reparte el trabajo. Si dos hilos pudieran pisarse, no compila.
- **Pruebas que se inventan los datos.** `test "…"(l: List<int>)` recibe miles de listas y reduce el fallo a la más pequeña.
- **Cualquier librería de C.** `extern "sqlite3" fn …` y a usarla.
- **Errores que se entienden**, en español y en inglés. Si vienes de otro lenguaje, te dicen cómo se llama aquí lo que buscas.

## En tu editor

La extensión para **VS Code, Brasa Code y Cursor** marca los errores mientras escribes, completa, y encima de cada
promesa pone si está **demostrada**. Descarga `fragua.vsix` de [Releases](../../releases) e instálala:

```
code   --install-extension fragua.vsix      # VS Code
bscode --install-extension fragua.vsix      # Brasa Code
```

Si no encuentra Fragua, dile dónde está en el ajuste `fragua.ruta`. No ejecuta tu código hasta que se lo pides. Para
otros editores, mira la [guía](docs/guia.md#en-tu-editor).

## Hasta dónde llega hoy

**La meta: que demostrar un programa cueste lo mismo que compilarlo.** Todavía no es así, y medimos cuánto falta. En los
17 programas de [ejemplos/](ejemplos) y [bench/](bench), sin darle una sola pista:

| | Hoy |
|:--|:--|
| Funciones de las que da una respuesta | **27 de 41** |
| · nada puede pararlas | 19 |
| · se paran, y enseña con qué valores | 8 |
| Comprobaciones demostradas | **124 de 167** (74 %) |

En las otras 14 dice que no lo sabe. Una prueba automática vigila estas cifras: pueden subir, nunca bajar.

<details>
<summary><b>El camino que queda</b></summary>

1. **Cerrar el hueco.** Que descubra solo lo que un `struct` cumple siempre y entre qué valores están los elementos de
   una lista o de un mapa.
2. **Demostraciones con recibo.** Que cada una deje una prueba escrita y la revise un verificador pequeño e independiente.
3. **Demostrado, luego más rápido.** Con recibo, las comprobaciones demostradas sobran y se quitan.
4. **«Para todo elemento…».** Demostrar que `sort` ordena, no solo que no se para.
5. **Fragua demostrada por Fragua.** Su biblioteca y el propio verificador.

También faltan los *traits*, los paquetes, los servidores `https`, las ventanas fuera de Windows y dar una función de
Fragua a C.

</details>

## Velocidad

Tan rápido como Rust. Media de diez pruebas en Linux, cuánto tarda cada uno si Fragua tarda 1:

| | Fragua | Rust | Blood |
|:--|:--|:--|:--|
| ARM64 | **1** | 1,29 | 1,18 |
| x86-64 | **1** | 1,33 | 1,14 |

**Dos de las pruebas inflan esa media.** Sin ellas, Fragua y Rust quedan casi empatados (1,08 y 1,02), y en algunas gana
Rust o gana Blood.

<details>
<summary><b>Las diez pruebas, y cómo leerlas sin engañarse</b></summary>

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

- **`lines` y `trees` son las que inflan la media.** En `lines`, `println!` de Rust vacía la salida en cada línea: con un
  `BufWriter` puesto a mano se acercaría mucho. `trees` mide sobre todo el repartidor de memoria: Fragua trae el suyo y
  Rust usa el del sistema.
- **Fragua y Blood comprueban cada suma; Rust, optimizado, no.** Si Rust también las comprueba, `fib` le cuesta 562 y 944,
  y `sums`, 292 y 304.
- **Las versiones de [Blood](https://github.com/anomalyco/blood) las hemos escrito nosotros**, con su guía de rendimiento
  delante. Alguien que lo domine quizá las mejore. Es la 0.0.22, que avisa de que está en una fase muy temprana. Rust es 1.99.1.
- **`sort` usa el doble de memoria** que `sort_unstable` de Rust mientras ordena.

Se repite con `python bench/medir.py`.

</details>

<details>
<summary><b>Al lado de Rattle y de Blood</b></summary>

La idea de llevar demostraciones a un lenguaje de sistemas viene de [Rattle](https://github.com/anthropics/rattle), que
**llega muchísimo más lejos** en lo que demuestra. A cambio, casi todas las demostraciones las tiene que escribir alguien,
persona o IA. Fragua demuestra cosas mucho más sencillas, pero sola.

| | Fragua | Rattle | Blood |
|---|---|---|---|
| Qué demuestra | la memoria; lo que prometes y que nada se pare, si lo consigue | cualquier propiedad, hasta el ejecutable | la memoria, con huecos conocidos; las promesas se comprueban al ejecutar |
| Quién escribe la demostración | nadie | tú o una IA; las de memoria suelen salir solas | – |
| Si no puede | busca el valor más pequeño que lo rompe | hay que ayudarle | busca un valor que falle, si escribes la prueba |
| En qué te fías | en el demostrador, el compilador y LLVM | en su lógica, el primer paso del compilador y un modelo de x86 y Linux | en el compilador y LLVM |
| Dónde funciona | Windows y Linux, ARM64 y x86-64 | Linux x86-64 | macOS, Linux, Windows x86-64 (experimental) y WebAssembly |
| Bibliotecas | textos, archivos, mapas, hilos, internet, JSON, ventanas (Windows) y las de C | la estándar, al estilo de la de Rust | muchísimas: interfaz, SQL, HTTP… |

La velocidad de Rattle no la hemos medido: no publica ejecutables y construirlo lleva de cuatro a seis horas en 12 núcleos
con 32 GB, según su documentación.

</details>

## Qué garantiza y qué no

**Sí:**

- No compila lo que usaría memoria ya liberada, la liberaría dos veces, cambiaría algo mientras otro lo mira o dejaría a
  dos hilos pisarse.
- Los números que no caben y las posiciones que no existen se comprueban siempre, también en el programa optimizado.

**No:**

- «Demostrado» supone que el compilador no tiene fallos: está muy probado, pero no demostrado. Un error del demostrador no
  puede romper la memoria, porque esas comprobaciones se quedan en el programa.
- Tampoco asegura que un programa termine, ni cubre quedarse sin memoria.
- De las funciones de C te fías tú: si las declaras mal, pueden romper la memoria.

<details>
<summary><b>Cómo se pone a prueba</b></summary>

`cargo test` pasa en Windows y Linux, x64 y ARM64. Incluye programas correctos (también vigilando cada bloque de memoria),
programas que se deben rechazar, 29 promesas ciertas que debe demostrar y 47 falsas que parecen ciertas y no puede dar por buenas.

Además hay dos cazadores que inventan programas sin parar:

- `python pruebas/azar/azar.py` busca **mentiras**: rompe funciones al azar y, de las que el demostrador da por buenas, prueba
  miles de valores a ver si se paran.
- `python pruebas/azar/memoria.py` busca **agujeros de memoria**: ejecuta las funciones que Fragua acepta en un modo en el que
  tocar memoria liberada corta el programa. En la 0.3, de 4.293 no se rompió ninguna.

Que no encuentren nada no quiere decir que no lo haya: por eso nos sirve tanto que intentes romperla.

</details>

<details>
<summary><b>Cómo está hecha, y cómo construirla</b></summary>

Unas 14.000 líneas de Rust sin dependencias, más la biblioteca en Fragua (`std/`) y el soporte en C (`rt/`). Con Rust
instalado, `cargo build --release` deja el compilador en `target/release`.

`lexer.rs` → `parser.rs` → `check.rs` (tipos) → `own.rs` (memoria) → `cg.rs` (LLVM IR) → clang

- `prove.rs` recorre cada función con letras en vez de números y busca qué se conserva en los bucles.
- `logic.rs` decide si algo se sigue de lo anterior: polinomios y símplex con fracciones exactas.
- `probe.rs` inventa valores y reduce los fallos. No ejecuta así nada que escriba en el disco.
- `lsp.rs` atiende a los editores.

</details>

## Licencia y contacto

[MIT](LICENSE-MIT) o [Apache 2.0](LICENSE-APACHE), la que prefieras. Lo que compiles con Fragua es tuyo. De dónde viene
cada idea está en [LICENCIAS.md](LICENCIAS.md).

¿Un fallo o una duda? **[support@sifg.net](mailto:support@sifg.net)**. Lo que más nos ayuda: un programa que Fragua acepte y
rompa la memoria, o una función que diga haber demostrado y sea falsa.

<p align="center"><sub>Un proyecto de <a href="https://www.sifg.net">SifG22</a></sub></p>
