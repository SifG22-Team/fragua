# Fragua

**Un lenguaje de programación tan rápido como Rust que demuestra solo qué partes de tu código no pueden
fallar, y te enseña con qué valores fallan las demás.**

Compilado, sin recolector de basura, con la memoria controlada al compilar y sin anotaciones de
vida. Mensajes de error en español e inglés. *Versión 0.3, experimental: un proyecto de SifG22.* [English](README.en.md)

```
fn main() {
    var counts: Map<String, int> = Map.new()
    for w in "el perro y el gato".words() { counts.entry(w, 0) += 1 }
    for (w, n) in counts { print("{w:<8} {n}") }
}
```

## Empezar

1. Baja el paquete de tu sistema de [Releases](../../releases), descomprímelo y pon la carpeta en el PATH.
2. Instala `clang` 18 o posterior. En Windows, `winget install MartinStorsjo.LLVM-MinGW.UCRT`; en Ubuntu,
   `sudo apt install clang lld`.
3. `fragua new hola` y `fragua run hola`.

Funciona en Windows y Linux, x64 y ARM64. La [guía](docs/guia.md) lo explica todo y en
[ejemplos/](ejemplos) hay programas enteros. Qué hay de nuevo: [CAMBIOS.md](CAMBIOS.md).

## El objetivo

**Que demostrar un programa cueste lo mismo que compilarlo.**

[Rattle](https://github.com/anthropics/rattle) quiere que el software esté demostrado
matemáticamente, hasta los bytes que ejecuta el procesador, y acepta el precio: casi todas las
demostraciones las tiene que escribir alguien, persona o IA. Fragua va a por la otra mitad del problema: que **no las
escriba nadie**. Coges un programa normal, sin anotar nada, y el compilador demuestra que nada puede
pararlo (ni un desbordamiento, ni una posición que no existe, ni un `panic`) o te enseña con qué
valor se rompe. En lo que tardas en guardar el archivo.

Hoy no es así, y se puede medir cuánto falta. `fragua prove --all` mira todas las funciones de un
programa. En los 17 de [ejemplos/](ejemplos) y [bench/](bench), sin una sola pista:

| | Hoy | Meta |
|---|---|---|
| Funciones con respuesta | **27 de 41** | todas |
| · nada puede pararlas | 19 | |
| · se paran, y enseña con qué valores | 8 | |
| Comprobaciones demostradas solas | **124 de 167 (74 %)** | todas, o un ejemplo que las rompa |

De las 19, 7 son funciones sin parámetros que no miran nada de fuera: siempre hacen lo mismo, así
que ejecutarlas enteras una vez ya es una demostración. Así se ve lo que contesta:

```
$ fragua prove --all ejemplos/calculadora.fra
  nada la para    eval
  se para         peek
                    con self = Parser { text: "", pos: -1 }: posición -1 fuera de la lista, que tiene 0 elementos
                    en ejemplos/calculadora.fra:27:54
```

La prueba `objetivo` guarda esas cifras: pueden subir, nunca bajar. Y como un demostrador que miente
es peor que ninguno, [`pruebas/azar`](pruebas/azar) lo persigue: rompe funciones al azar y, a cada
una de la que el demostrador diga «nada la para», le lanza miles de valores a ver si se para.

El camino:

1. **Cerrar el hueco.** El demostrador ya conoce la biblioteca por dentro. Falta que descubra solo lo
   que un `struct` cumple siempre (que `pos` nunca se sale del texto) y entre qué valores están los
   elementos de una lista o de un mapa.
2. **Demostraciones con recibo.** Que cada una deje una prueba escrita y la revise un verificador
   pequeño e independiente. Así un fallo del demostrador no podría colar nada.
3. **Demostrado, luego más rápido.** Con recibo, las comprobaciones demostradas sobran y se quitan.
   Cuanto más se demuestre un programa, más correrá.
4. **«Para todo elemento…».** Demostrar que `sort` ordena, no solo que no se para.
5. **Fragua demostrada por Fragua.** Su biblioteca y el propio verificador, escritos en Fragua y
   demostrados con ella.

`--all` no cuenta quedarse sin memoria o sin pila, ni no terminar nunca.

## Lo especial: demuestra lo que prometes

Escribes la versión clara y la versión rápida, y prometes que hacen lo mismo:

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

Y `fragua prove` busca la demostración, para **todos** los números, no para unos cuantos:

```
$ fragua prove ejemplos/demostrar.fra
  demostrado   fast_fib
                 se para con n = 92: el resultado no cabe en el tipo del número
  demostrado   sum_squares
                 s = (2·i³ - 3·i² + i) / 6
  demostrado   search
  demostrado   middle
                 se para con a = 1, b = 9223372036854775807: el resultado no cabe en el tipo del número
  demostrado   el cuadrado de una suma
  sin cerrar   ordenar no pierde nada
                 2000 casos probados sin ningún fallo
```

(Salida resumida.) Qué ha pasado ahí:

- **Hace inducción sin que se lo pidas**: las dos versiones de Fibonacci son iguales siempre.
- **Encuentra la fórmula de los bucles**: la de `sum_squares` la ha deducido el compilador.
- **`search` es una búsqueda binaria** que nunca se sale de la lista y, si responde una
  posición, ahí está lo buscado.
- **`middle` es un fallo clásico**: `(a + b) / 2` está bien pensado, pero la suma puede no caber.
  Da el ejemplo exacto.
- **Si no sabe, lo dice** y prueba miles de valores. Si algo es falso, enseña el caso más
  pequeño que lo rompe: `falla con l = [51, 122, 127]`.

Lo demostrado no se vuelve a comprobar al ejecutar: prometer que `fast_fib` da lo mismo que la
versión lentísima no cuesta nada.

La idea de llevar demostraciones a un lenguaje de sistemas viene de
[Rattle](https://github.com/anthropics/rattle), que llega muchísimo más lejos: verifica hasta los
bytes del ejecutable y puede demostrar cualquier teorema, pero las demostraciones hay que
escribirlas. Fragua demuestra cosas mucho más sencillas, a cambio de hacerlo solo.

## Velocidad

Contra Rust y contra [Blood](https://github.com/anomalyco/blood), los tres en la misma máquina
Linux. Milisegundos, mejor de 10 ejecuciones alternas, el 24-12-2026; en negrita, el mejor de cada
fila cuando gana por más de un 5 %. Los programas hacen lo mismo y dan la misma salida.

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
| **Media: veces lo que tarda Fragua** | 1 | 1,29 | 1,18 | | 1 | 1,33 | 1,14 |

Cómo leerla sin engañarse:

- **La media la inflan dos pruebas.** Sin `trees` ni `lines`, Fragua y Rust quedan casi empatados
  (1,08 y 1,02), y Rust gana `sums` y `nbody` en x86-64. Blood gana `words` y `matrix`.
- **`lines` gana a Rust por una decisión, no por magia**: `println!` vacía la salida en cada línea.
  Con un `BufWriter` puesto a mano, Rust se acercaría mucho. `trees` mide sobre todo el repartidor
  de memoria: Fragua trae el suyo y Rust usa el del sistema.
- **Fragua y Blood comprueban cada suma; Rust, optimizado, no.** Si Rust también las comprueba,
  `fib` le cuesta 562 y 944, y `sums`, 292 y 304.
- **Las versiones de Blood las hemos escrito nosotros**, con su guía de rendimiento delante y
  quedándonos con sus mejores opciones, pero alguien que lo domine quizá las mejore. Blood 0.0.22
  avisa de que está en una fase muy temprana. Rust es 1.99.1.
- **`sort` usa el doble de memoria** que `sort_unstable` de Rust mientras ordena.
- Con Rattle no hay cifras: ver abajo.

Se repite con `python bench/medir.py` o, en Linux, con el flujo «Medir» de Actions.

## Al lado de Rattle y de Blood

| | Fragua | Rattle | Blood |
|---|---|---|---|
| Qué demuestra | la memoria; lo que prometes y que nada se pare, si lo consigue | cualquier propiedad, hasta el ejecutable | la memoria, con huecos conocidos; las promesas se comprueban al ejecutar |
| Quién escribe la demostración | nadie | tú o una IA; las de memoria suelen salir solas | – |
| Si no puede | busca el valor más pequeño que lo rompe | hay que ayudarle | busca un valor que falle, si escribes la prueba |
| En qué te fías | en el demostrador, el compilador y LLVM | en su lógica, el primer paso del compilador y un modelo de x86 y Linux | en el compilador y LLVM |
| Dónde funciona | Windows y Linux, ARM64 y x86-64 | Linux x86-64 | macOS, Linux, Windows x86-64 (experimental) y WebAssembly |
| Bibliotecas | textos, archivos, mapas, hilos, internet, JSON, ventanas (Windows) y las de C | la estándar, al estilo de la de Rust | muchísimas: interfaz, SQL, HTTP… |

**Rattle llega muchísimo más lejos** en lo que demuestra: tiene un compilador y un descompresor zlib
verificados. **No lo hemos medido**: solo funciona en Linux x86-64, no publica ejecutables y
construirlo lleva de cuatro a seis horas en 12 núcleos con 32 GB, según su propia documentación. **Blood
lleva muchísima ventaja** en bibliotecas y herramientas. Lo de Fragua es demostrar sin escribir
demostraciones, en milisegundos y dentro del editor.

## Varios hilos, sin cerrojos

```
let squares = par_range(1000000, |i| i * i)
var l = squares.par_map(|x| x % 1000)
l.par_sort()
let (a, b) = both(|| left.sum(), || right.sum())
```

Si una función cambia algo que otro hilo puede tocar, no compila. Ordenar 5 millones de enteros
pasa de unos 60 ms a unos 25.

## Pruebas con cualquier valor

```
test "dar la vuelta dos veces no cambia nada"(l: List<int>) {
    var a = l.clone()
    a.reverse()
    a.reverse()
    assert(a == l)
}
```

`fragua test` inventa miles de listas y, si alguna falla, la reduce a la más pequeña.

## Usarlo

```
fragua run   ejemplos/hola.fra
fragua test  ejemplos/calculadora.fra
fragua prove ejemplos/demostrar.fra
fragua prove --all ejemplos/demostrar.fra
fragua build ejemplos/contar.fra -o contar.exe
fragua help
```

Para construir el compilador hace falta Rust: `cargo build --release` lo deja en `target/release`.

### En tu editor

`fragua lsp` es un servidor de lenguaje, y en [editores/vscode](editores/vscode) está la extensión
para VS Code, Brasa Code y Cursor:

- los errores salen mientras escribes, sin guardar;
- encima de cada promesa pone si está **demostrada**, y un botón busca un ejemplo que la rompa;
- enseña los tipos que no has escrito, completa y salta a cada definición, también a la biblioteca.

```
python editores/vscode/empaquetar.py
code   --install-extension editores/vscode/fragua.vsix      # VS Code
bscode --install-extension editores/vscode/fragua.vsix      # Brasa Code
```

Si `fragua` no está en el PATH, di dónde está en el ajuste `fragua.ruta`. La extensión no ejecuta tu
código hasta que se lo pides. Otros editores: la [guía](docs/guia.md#en-tu-editor) dice cómo.

La guía completa está en [docs/guia.md](docs/guia.md) y hay programas en [ejemplos/](ejemplos).

## Internet, sin que nadie te tumbe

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

`fragua prove --all` demuestra que **nada de lo que envíe un desconocido puede parar este módulo**: 67 de
67 funciones y 99 de 99 comprobaciones en 3 segundos, con una sola promesa escrita, de una línea. No
cubre quedarse sin memoria ni lo que hace en C el sistema (abrir conexiones y el cifrado). Además, 26
millones de peticiones estropeadas al azar no encontraron ningún fallo.

Lo mismo sale con la lista de la compra de [ejemplos/servidor.fra](ejemplos/servidor.fra), entera:
`nada la para  main  (si C cumple: …)`. Y pedir es una línea: `Http.get("https://example.com")?.text()`.

El lector de JSON (`use json`) también está demostrado entero, 32 de 32 funciones, y entiende lo mismo
que el de Python en 1,5 millones de textos, buenos y estropeados.

## Aplicaciones con ventana, y las librerías de C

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

Un bucle y variables normales: nada de funciones que se avisan unas a otras. La lista de tareas de
[ejemplos/ventana.fra](ejemplos/ventana.fra) son 30 líneas y un `.exe` de 35 KB. De momento, solo en
Windows.

`extern "sqlite3" fn …` llama a cualquier librería de C, y `extern "suma.c" fn …` compila el archivo
de al lado. Lo que declares que pide y promete se comprueba al ir y al volver, y las demostraciones
dicen de quién se fían: `nada la para  main  (si C cumple: suma)`.

## Qué garantiza y qué no

- Rechaza al compilar los usos de memoria liberada, las dobles liberaciones, los cambios mientras
  algo mira y las carreras entre hilos. `pruebas/mal` guarda los programas que se rechazan.
- Los desbordamientos y las posiciones de las listas se comprueban siempre, también optimizado.
- «Demostrado» quiere decir *si la función termina* y *si el compilador no tiene fallos*: el
  demostrador está muy probado, pero no está demostrado él mismo. Un fallo suyo nunca puede
  romper la memoria, porque esas comprobaciones no se quitan.
- La biblioteca estándar usa punteros por dentro y el compilador se fía de ella. De las funciones de
  C te fías tú: si la declaración no es la de verdad, pueden romper la memoria.
- La batería de pruebas pasa entera en Windows ARM64, en Windows x86-64 (emulado) y en Linux x86-64 y
  ARM64.

## Lo que falta

Exigir por escrito qué sabe hacer un tipo genérico (*traits*), paquetes, servidores `https`, ventanas fuera de
Windows, dar una función de Fragua a C y demostrar propiedades de todos los elementos de una lista.

## Pruebas

`cargo test` ejecuta los programas correctos (también vigilando cada bloque de memoria), los que
se deben rechazar, los ejemplos, la guía, los comandos, el servidor para editores y dos baterías para el demostrador: 29
promesas ciertas, que debe demostrar, y 47 falsas que parecen ciertas, que no puede dar por buenas.
`pruebas/trampas` son programas que esconden el fallo donde no se ve (en un `drop`, un `==`, un mapa)
y `python pruebas/azar/azar.py` busca trampas nuevas rompiendo funciones al azar.

`python pruebas/azar/memoria.py` busca agujeros en el control de memoria: inventa funciones que miran,
mueven y vacían textos y listas, y ejecuta las que Fragua acepta en un modo en el que tocar memoria
liberada corta el programa. En la versión 0.3, de 4.293 aceptadas no se rompió ninguna. Quitando a propósito una regla del
compilador, encuentra el fallo en menos de un minuto.

## Cómo está hecho

Unas 14.000 líneas de Rust sin dependencias, más la biblioteca en Fragua (`std/`) y el soporte en
C (`rt/rt.c`).

`lexer.rs` → `parser.rs` → `check.rs` (tipos) → `own.rs` (memoria) → `cg.rs` (LLVM IR) → clang

- `prove.rs` recorre cada función con letras en vez de números y busca qué se conserva en los bucles.
- `logic.rs` decide si algo se sigue de lo anterior: polinomios y símplex con fracciones exactas.
- `probe.rs` inventa valores y reduce los fallos. No ejecuta así nada que escriba en el disco.
- `lsp.rs` atiende a los editores: comprueba en cada cambio y demuestra cuando paras de escribir.

## Licencia y contacto

Fragua se puede usar, copiar y cambiar con la licencia [MIT](LICENSE-MIT) o la [Apache 2.0](LICENSE-APACHE), la
que prefieras. Lo que compiles con ella es tuyo. De dónde viene cada idea: [LICENCIAS.md](LICENCIAS.md).

¿Un fallo, una duda? Escribe a [support@sifg.net](mailto:support@sifg.net). Lo más útil de recibir: un
programa que Fragua acepte y rompa la memoria, o una función que diga haber demostrado y sea falsa.
