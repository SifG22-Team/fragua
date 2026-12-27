<div align="center">

<img src="docs/img/fragua.svg" width="88" alt="">

# Fragua

**Un lenguaje de programación que busca por su cuenta<br>la demostración de que tu programa no puede fallar.**

[Descargar](../../releases/latest) &nbsp;·&nbsp; [English](README.en.md)

</div>

Un programa puede pasar todas las pruebas y fallar mañana, con un valor que nadie probó. Fragua compila tu programa y, además,
intenta demostrar que no falla con **ninguno**. Si hay un fallo, te enseña con qué valores ocurre. Si no llega a saberlo, te lo dice.

Tú no escribes ninguna demostración.

```rust
fn last(l: [int]) -> int { l[l.len() - 1] }
```

```console
$ fragua prove --all last.fra
  se para   last
              con l = []: posición -1 fuera de la lista, que tiene 0 elementos
```

> **Versión 0.4, experimental.** Sirve para aprenderla, probarla y hacer programas pequeños. No la uses todavía en nada crítico.

## Qué sabe demostrar

**Que nada detiene tu programa.** Esta lista de canciones vuelve a empezar al llegar al final:

```rust
struct Playlist { songs: List<String>, now: int }

impl Playlist {
    fn next(mut self) { self.now = (self.now + 1) % self.songs.len() }
    fn title(self) -> str { self.songs[self.now] }
}

fn main() {
    var p = Playlist { songs: ["Uno", "Dos", "Tres"], now: 0 }
    p.next()
    print(p.title())
}
```

```console
$ fragua prove --all lista.fra
  siempre cumple  Playlist: now >= 0 · now < songs.len()
  nada la para    next  (con lo que crea este programa)
  nada la para    title  (con lo que crea este programa)
  nada la para    main  (con lo que crea este programa)
```

La primera línea la ha descubierto ella: `now` siempre cae dentro de la lista. De ahí sale que `title` nunca pide una canción que no
existe y que `next` nunca divide entre cero. Si un día añades `p.songs.clear()`, deja de ser verdad y te avisa.

**Que hace lo que prometes.** `ensures` es lo que garantiza una función. Aquí, que la lista acaba ordenada y no pierde nada:

```rust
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

```console
$ fragua prove ordenar.fra
  demostrado   sort_it
```

Vale para cualquier lista, y nadie le ha explicado por qué funcionan los bucles. Con un `<` en vez de `>`, contesta
`FALSO … falla con l = [1, 0]`.

Las respuestas posibles son tres: **nada la para**, demostrado para todos los valores; **se para**, con un ejemplo que se ha ejecutado
de verdad; y **podría pararse**, no lo sabe. Lo que queda sin demostrar se comprueba mientras el programa funciona, así que se detiene
con un mensaje en vez de seguir con un dato falso. [Cómo lo hace](docs/metodo.md).

## Empezar

1. Descarga Fragua de [Releases](../../releases), descomprímela y añade la carpeta al PATH. Hay para Windows y Linux, x64 y ARM64.
2. Instala `clang` 18 o posterior, que crea los ejecutables, y abre una terminal nueva:
   ```
   winget install MartinStorsjo.LLVM-MinGW.UCRT     # Windows
   sudo apt install clang lld                       # Ubuntu
   ```
3. Crea tu primer programa:
   ```
   fragua new hola
   fragua run hola
   ```

| Orden | Para qué |
|:--|:--|
| `fragua run programa.fra` | compilar y ejecutar |
| `fragua build programa.fra` | crear el ejecutable |
| `fragua test programa.fra` | pasar las pruebas |
| `fragua prove programa.fra` | demostrar lo que prometes; con `--all`, también que nada lo detiene |
| `fragua build --prove programa.fra` | quitar del ejecutable las comprobaciones ya demostradas |

Para VS Code, Cursor y Brasa Code, descarga `fragua.vsix` de [Releases](../../releases) e instálala con
`code --install-extension fragua.vsix`. Marca los errores mientras escribes e indica qué promesas están demostradas.

## El lenguaje

```rust
enum Shape {
    Circle(f64)
    Rect(f64, f64)
}

fn area(s: Shape) -> f64 {
    match s {
        Circle(r) => 3.14159 * r * r
        Rect(w, h) => w * h
    }
}

fn main() -> Result<(), String> {
    let shapes = [Circle(1.0), Rect(2.0, 3.5)]
    for s in shapes { print("{s}: {area(s)}") }

    var count: Map<String, int> = Map.new()
    for w in "uno dos uno".words() { count.entry(w, 0) += 1 }
    print(count)

    let big = [3, 1, 2].par_map(|x| x * 1000)       // repartido entre los núcleos
    let year = "2026".to_int().ok_or("no es un número")?
    print(big, year)
    Ok(())
}

test "sumar no depende del orden"(a: i32, b: i32) {  // con miles de valores inventados
    assert(a as int + b as int == b as int + a as int)
}
```

- **Memoria segura, sin recolector de basura** y sin anotaciones de vida (`'a`): las deduce.
- **Números que no engañan.** Una suma que no cabe detiene el programa, también en la versión optimizada.
- **Hilos sin sorpresas.** Si dos pudieran cambiar lo mismo, no compila.
- **Con lo necesario dentro:** textos, archivos, mapas, internet, JSON y, en Windows, ventanas. Y cualquier librería de C.
- **Errores en español y en inglés**, que explican cómo arreglarlos.

La [guía](docs/guia.md) enseña el lenguaje entero, y en [ejemplos](ejemplos) hay un servidor web, una aplicación con ventana y una
calculadora.

## Hasta dónde llega

> **La meta: que demostrar un programa cueste lo mismo que compilarlo.**

En los 17 programas de [ejemplos](ejemplos) y [bench](bench), sin nada escrito para ayudar:

| | 0.3 | **0.4** | Meta |
|:--|:--|:--|:--|
| Funciones demostradas | 12 | **18** | |
| Funciones con respuesta, aunque sea un fallo | 27 de 41 | **29 de 41** | 41 de 41 |
| Comprobaciones cubiertas, una a una | 74 % | **80 %** | 100 % |
| Tiempo de demostrar, si compilar tarda 1 | unas 4 | **unas 4** | 1 |

Son programas nuestros: enseñan cómo avanza, no cómo se portará con el tuyo.

**En velocidad, va parecida a Rust** en nuestras diez pruebas. Donde más se aleja es en los bucles sobre listas de números, porque
comprueba cada suma y cada posición. Si demuestra que no pueden fallar, `--prove` quita esas comprobaciones:

| Milisegundos | Fragua | Fragua con `--prove` | Rust |
|:--|--:|--:|--:|
| Multiplicar y sumar dos listas | 591 | **86** | 91 |
| Suavizar una fila de grises | 514 | **65** | 90 |

En otros programas apenas se nota. Todas las medidas, con sus peros, están en [Cifras](docs/cifras.md).

## Qué no garantiza

- **Que el propio compilador no tenga errores.** Está muy probado, pero no demostrado. Un error del demostrador podría dar por buena una
  promesa falsa; con `--prove`, también afectar a la memoria.
- **Que el programa termine**, ni que no se quede sin memoria o sin pila.
- **Lo que hagan las funciones de C** que uses.
- **Que haga lo que querías.** Solo se demuestra lo que está escrito.

Todavía faltan los *traits*, los paquetes, los servidores `https`, las ventanas fuera de Windows y una versión para Mac.

## Otros proyectos

Otros llegan mucho más lejos demostrando: [Rattle](https://github.com/anthropics/rattle), de Anthropic, puede con cualquier propiedad, y
[SPARK](https://docs.adacore.com/spark2014-docs/html/ug/en/source/silver_level.html) se usa desde hace años en software crítico. A cambio,
suelen pedir que alguien escriba parte de la demostración. Fragua demuestra cosas más sencillas y no pide nada.

## Construirla

Unas 17.500 líneas de Rust sin dependencias, más la biblioteca en Fragua (`std/`) y el soporte en C (`rt/`). Con Rust instalado,
`cargo build --release` la deja en `target/release`, y `cargo test` pasa todas las pruebas.

## Licencia y contacto

[MIT](LICENSE-MIT) o [Apache 2.0](LICENSE-APACHE), a tu elección. Lo que compiles con Fragua es tuyo. La procedencia de cada idea está
en [LICENCIAS.md](LICENCIAS.md), y lo nuevo de cada versión, en [CAMBIOS.md](CAMBIOS.md).

Lo que más nos ayuda es un programa que Fragua acepte y rompa la memoria, o una función que diga haber demostrado y sea falsa:
**[support@sifg.net](mailto:support@sifg.net)**.

<sub>Un proyecto de [SifG22](https://www.sifg.net).</sub>
