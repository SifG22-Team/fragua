# Guía de Fragua

Los ejemplos de esta guía se comprueban con `cargo test`.

## Lo básico

No hay `;`: cada línea es una instrucción. `let` no cambia, `var` sí.

```fragua
fn double(n: int) -> int { n * 2 }

fn main() {
    let name = "Ana"
    var total = 0
    for i in 1..=10 { total += i }
    print("Hola, {name}: {total} y {double(total)}")
    print("{3.14159:.2} | {42:6} | {42:<6} | {42:06}")
}
```

| Tipo | Qué es |
|---|---|
| `int`, `float`, `bool`, `char`, `byte` | `int` es de 64 bits; también hay `i8`…`u64` y `f32` |
| `str` / `String` | un texto que miras / un texto tuyo |
| `[T]` / `List<T>` | un trozo de lista que miras / una lista tuya |
| `Map<K, V>`, `Set<T>` | conservan el orden de inserción |
| `Option<T>`, `Result<T, E>`, `Box<T>`, `(A, B)` | como en Rust |

Las sumas que no caben, las posiciones fuera de la lista y las conversiones con `as` que
pierden datos paran el programa con un mensaje. Si quieres que den la vuelta, usa
`+%`, `-%`, `*%` y `as%`.

Un texto de varias líneas va entre `"""`. Dentro todo es tal cual, también las comillas y las llaves
sueltas, y los valores se ponen con dos llaves. El sangrado común se quita:

```fragua
fn page(name: str) -> String {
    """
    <style>p { color: teal }</style>
    <p class="hello">Hola, {{name}}</p>
    """
}
```

## Estructuras, enums y match

```fragua
struct Point { x: float, y: float }
impl Point {
    fn len(self) -> float { (self.x * self.x + self.y * self.y).sqrt() }
    fn scale(mut self, k: float) { self.x *= k; self.y *= k }
    fn add(self, o: Point) -> Point { Point { x: self.x + o.x, y: self.y + o.y } }
}
enum Shape { Circle(float), Rect(float, float), Empty }

fn area(s: Shape) -> float {
    match s {
        Circle(r) => PI * r * r
        Rect(w, h) => w * h
        Empty => 0.0
    }
}

test "figuras" {
    var p = Point { x: 3.0, y: 4.0 }
    p.scale(2.0)
    assert(p.len() == 10.0)
    assert(p + p == Point { x: 12.0, y: 16.0 })
    assert(area(Rect(2.0, 3.0)) == 6.0)
    print("{p}")
}
```

Comparar (`==`, `<`), copiar (`.clone()`), escribir (`"{p}"`) y usar como clave de un mapa
funciona solo, sin declarar nada. A un `match` no le puede faltar ningún caso.

## Memoria: tres formas de pasar un valor

| Parámetro | Quien llama escribe | Significa |
|---|---|---|
| `x: T` | `f(x)` | solo lo mira |
| `mut x: T` | `f(mut x)` | lo puede cambiar |
| `move x: T` | `f(x)` | se lo queda |

No hay recolector de basura ni anotaciones de vida: el compilador deduce de dónde sale cada
vista, también entre funciones y dentro de estructuras.

```fragua
struct Parser { text: str, pos: int }
impl Parser {
    fn word(mut self) -> Option<str> {
        while self.pos < self.text.len() && self.text[self.pos] == ' ' { self.pos += 1 }
        let start = self.pos
        while self.pos < self.text.len() && self.text[self.pos] != ' ' { self.pos += 1 }
        if start == self.pos { None } else { Some(self.text[start..self.pos]) }
    }
}
fn longest(a: str, b: str) -> str { if a.len() >= b.len() { a } else { b } }

fn main() {
    var p = Parser { text: "uno dos tres", pos: 0 }
    var best = ""
    while let Some(w) = p.word() { best = longest(best, w) }
    print(best)
}
```

Esto, en cambio, no compila, porque `first` está mirando el texto que se quiere cambiar:

```error
fn main() {
    var s = "hola mundo".to_string()
    let first = s[..4]
    s.push_str("!")
    print(first)
}
```

## Errores

`?` devuelve el error a quien llamó. No se puede ignorar un `Result` sin querer: si es a
propósito, `_ = ...`.

```fragua
fn sum_file(path: str) -> Result<int, String> {
    let text = read_file(path)?
    var total = 0
    for line in text.lines() {
        total += line.trim().to_int().ok_or("no es un número: {line}")?
    }
    Ok(total)
}
fn main() -> Result<(), String> {
    for path in args() { print("{path}: {sum_file(path)?}") }
    Ok(())
}
```

## Listas, mapas y funciones anónimas

```fragua
struct User { name: String, age: int }

test "colecciones" {
    var users = [User { name: "Ana", age: 31 }, User { name: "Luis", age: 25 }]
    users.push(User { name: "Eva", age: 40 })
    users.sort_by(|a, b| a.age < b.age)
    assert(users.map(|u| u.name.clone()).join(", ") == "Luis, Ana, Eva")
    for mut u in users { u.age += 1 }
    assert(users.filter(|u| u.age > 30).len() == 2)

    var counts: Map<String, int> = Map.new()
    for w in "a b a".words() { counts.entry(w, 0) += 1 }
    // Lo que se recorre pieza a pieza (words, chars, split, lines) pasa a lista para filtrarlo.
    assert("pan #casa".words().to_list().filter(|w| w.starts_with("#")) == ["#casa"])
    assert(counts["a"] == 2 && counts.get("z") == None)
}
```

## Promesas y demostraciones

`requires` dice qué pide una función y `ensures`, qué promete (`result` es lo que devuelve).
`fragua prove` intenta demostrar cada promesa **para todos los valores**, sin que escribas la
demostración.

```fragua
fn fact(n: int) -> int { if n <= 0 { 1 } else { n * fact(n - 1) } }

fn fast_fact(n: int) -> int
    ensures result == fact(n)
{
    var r = 1
    for i in 1..=n { r *= i }
    r
}

test "factorial" { assert(fast_fact(5) == 120) }
```

Hay tres respuestas:

- **demostrado**: se cumple siempre que la función termine. Si además algún valor la hace
  pararse (una suma que no cabe, un índice malo), lo dice con el ejemplo.
- **FALSO**: enseña el caso más sencillo que ha encontrado.
- **sin cerrar**: no encuentra la demostración ni un fallo, y dice cuántos casos ha probado.

En los contratos los números son los de las matemáticas, sin límite de tamaño. Al compilar,
Fragua intenta demostrar también las promesas, y las que demuestra no se comprueban al ejecutar. Lo
demás se comprueba siempre: `requires` al entrar, `ensures` al salir, y cada suma y cada posición.

Entiende bien enteros, condiciones, bucles, recursión, listas, struct, enum y tuplas. No sigue los
decimales, el contenido de los textos y mapas, las listas que se recorren con `mut` ni las que
salen de `map` o `filter`.

### Sobre listas enteras

`all x in l { … }` es cierto si todos lo cumplen, y `any x in l { … }`, si lo cumple alguno. Van con
una lista o con un rango, y sirven en cualquier sitio, no solo en los contratos. En un `ensures`,
`old(…)` es lo que valía algo al entrar en la función.

```fragua
fn insertion_sort(mut l: List<int>)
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

fn largest(l: [int]) -> int
    requires l.len() > 0
    ensures all x in l { x <= result }
    ensures any x in l { x == result }
{
    var m = l[0]
    for x in l { if x > m { m = x } }
    m
}

test "ordenar y buscar el mayor" {
    var l = [3, 1, 2]
    insertion_sort(mut l)
    assert(l == [1, 2, 3])
    assert(largest(l) == 3 && all i in 1..l.len() { l[i - 1] < l[i] })
}
```

`fragua prove` demuestra las dos para cualquier lista. Lo que se conserva en cada vuelta lo encuentra
él. `is_sorted()` dice si una lista va de menor a mayor, y `same_items(a, b)`, si dos listas tienen lo
mismo, quizá en otro orden: sin eso, una función que lo borrara todo también «ordenaría».

Al ejecutar, `all` y `any` se paran en cuanto saben la respuesta. `old(l)` guarda una copia de `l` si la
promesa no está demostrada, y con listas grandes se nota.

### Un struct que siempre cumple algo

Detrás de un struct, `requires` dice qué cumplen siempre sus campos:

```fragua
struct Clock { hour: int, minute: int }
    requires hour >= 0 && hour < 24
    requires minute >= 0 && minute < 60

impl Clock {
    fn tick(mut self) {
        if self.minute < 59 { self.minute += 1 } else { self.minute = 0; self.hour = (self.hour + 1) % 24 }
    }
    // No hay que pedir nada: un Clock ya lo cumple.
    fn total(self) -> int ensures result >= 0 && result < 1440 { self.hour * 60 + self.minute }
}

test "medianoche" {
    var c = Clock { hour: 23, minute: 59 }
    c.tick()
    assert(c.total() == 0)
}
```

Se comprueba al crearlo y después de cada cambio. Si dos campos tienen que cambiar a la vez, cámbialos en
líneas seguidas y se comprueba tras la última:

```fragua
struct Pairs { keys: List<int>, vals: List<int> }
    requires keys.len() == vals.len()

impl Pairs {
    fn put(mut self, k: int, v: int) {
        self.keys.push(k)
        self.vals.push(v)
    }
}
```

Entre una línea y la otra no puede haber nada más, ni la segunda usar el struct entero o salir de la función.
Un campo del que habla el `requires` no se puede recorrer con `for mut` ni abrir con `match mut`, porque el
cambio se haría sin que nadie mirara. Por lo mismo, no se puede prestar a C un struct con `requires` para que
lo cambie.

### Lo que descubre por su cuenta

Muchas veces no hace falta escribirlo. `fragua prove --all` propone condiciones sencillas para cada `struct`
sin `requires`, se queda con las que se cumplen en todos los sitios que lo crean o lo cambian, y las enseña:

```
$ fragua prove --all calculadora.fra
  siempre cumple  Parser: text.is_boundary(pos)
  nada la para    peek  (con lo que crea este programa)
```

Lo del paréntesis importa: vale para los valores que puede crear **este programa**, no para cualquiera que se
pudiera escribir. Si añades una línea que crea un `Parser` de otra manera, puede dejar de ser cierto, y al
volver a pasar `prove` lo verás. Si quieres que se cumpla siempre, escribe el `requires`.

Propone comparar números entre sí, con el tamaño de las listas y los textos, y con las cifras que aparecen
a su lado en el programa. No supone que una lista nunca está vacía, aunque en tu programa no lo esté: así te sigue
avisando de lo que pasaría. `--prove` también aprovecha lo que descubre. El editor no, porque tardaría en cada tecla.

### Quitar lo que sobra

`fragua build --prove` intenta demostrar cada comprobación de tu programa (sumas, posiciones, divisiones,
contratos) y no pone las que consigue demostrar. Las demás se quedan. Compilar tarda más, y lo que se
gana depende del programa: mucho en un bucle que recorre listas de números, casi nada en otros. Suele
bastar con decir en un `requires` entre qué valores están los datos:

```fragua
fn dot(a: [int], b: [int]) -> int
    requires a.len() == b.len() && a.len() <= 1000000
    requires all x in a { x >= 0 && x < 256 }
    requires all x in b { x >= 0 && x < 256 }
{
    var s = 0
    for i in 0..a.len() { s += a[i] * b[i] }
    s
}
```

Ten en cuenta que entonces te fías del demostrador también para la memoria: sin `--prove`, un error suyo
no puede romperla. Vale igual para `run` y `test`.

### Lo que puede parar un programa

`fragua prove --all` mira además las funciones que no prometen nada y dice cuáles no puede parar
nada: ni un desbordamiento, ni una posición que no existe, ni un `panic`. Mira también lo que se
ejecuta sin verse: tu `drop`, tu `==`, tu `show`. Para cada función hay tres respuestas:

- **nada la para**, demostrado. Si pone «ejecutada entera», no tiene parámetros ni mira nada de
  fuera: siempre hace lo mismo, y se ha comprobado ejecutándola.
- **se para**: con qué valores, por qué y en qué línea.
- **podría pararse**: ni lo demuestra ni encuentra un fallo. Enseña las líneas que faltan; muchas se
  cierran con un `requires` que diga qué valores esperas.

No cuenta quedarse sin memoria (tampoco pedir una lista o un mapa que no cabría en ella) o sin pila,
ni no terminar. Si con algún valor se acaba la pila, lo avisa.

## Pruebas

Los bloques `test` se ejecutan con `fragua test`. Con parámetros, Fragua inventa miles de
valores y, si algo falla, lo reduce al ejemplo más pequeño. `fragua prove` intenta además
demostrar la prueba.

```fragua
test "una prueba normal" { assert([3, 1, 2].len() == 3) }

test "dar la vuelta dos veces no cambia nada"(l: List<int>) {
    var a = l.clone()
    a.reverse()
    a.reverse()
    assert(a == l)
}

test "dividir y volver"(a: int, b: int) requires b > 0 {
    assert(a / b * b + a % b == a)
}
```

Sabe inventar números, `bool`, `char`, textos, listas, `Option`, tuplas y struct hechos de lo
anterior.

## Varios hilos

Las funciones que empiezan por `par_` reparten el trabajo entre los núcleos. No hay cerrojos ni
nada que marcar: si una función anónima cambia algo que otro hilo puede tocar, no compila.

```fragua
fn main() {
    let squares = par_range(1000, |i| i * i)
    let total = squares.par_fold(|| 0, |a, x| a += x, |a, b| a += b)
    let (low, high) = both(|| squares[..500].sum(), || squares[500..].sum())
    assert(low + high == total)
    var l = squares.par_map(|x| x % 7)
    l.par_sort()
    print("{total} {l[0]}")
}
```

```error
fn main() {
    var total = 0
    _ = par_range(100, |i| { total += i; i })
    print(total)
}
```

También hay `par_filter`, `par_each`, `par_chunks` y `par_sort_by`. `FRAGUA_THREADS` cambia
cuántos hilos se usan.

## Llamar a C

Casi todas las librerías del mundo se pueden usar desde C. Se declaran con `extern` y se llaman como
cualquier otra función:

```fragua
extern fn atoi(t: str) -> i32
extern fn toupper(letter: i32) -> i32
extern fn read_env(name: str) -> Option<String> = "getenv"

fn main() {
    print(atoi("42") + toupper(97))
    if let Some(p) = read_env("PATH") { print(p.len()) }
}
```

Detrás de `extern` va de dónde salen: nada para las estándar de C, el nombre de una librería o un
archivo de C que esté junto al programa, y Fragua lo compila por ti. Con llaves caben varias, y con
`= "nombre"` la llamas como quieras:

```text
extern "sqlite3" {
    fn version() -> String = "sqlite3_libversion"
}
extern "suma.c" fn suma(l: [i32], n: int) -> int requires n <= l.len()
```

| En Fragua | En C |
|---|---|
| `int`, `i32`, `u8`… | `int64_t`, `int32_t`, `uint8_t`… **El `int` de C es `i32`.** |
| `f64`, `f32`, `bool` | `double`, `float`, `_Bool` (el `BOOL` de Windows es `i32`) |
| `t: str` | `const char *`, acabado en 0 |
| `l: [u8]`, `mut l: [u8]` | `const uint8_t *`, `uint8_t *`. Cuánto mide se dice aparte |
| `p: Punto`, `mut p: Punto` | `const Punto *`, `Punto *`, si solo tiene números |
| `mut n: i32` | `int32_t *` |
| `-> String`, `-> Option<String>` | `const char *`: se copia. Con `Option`, puede ser `NULL` |
| un puntero que no miras (`FILE *`, `HWND`) | `int` |

Para el texto que C escribe en una lista está `String.from_c(l)`, y para el UTF-16 de Windows,
`t.to_wide()` y `String.from_wide(l)`.

**De C te fías tú.** Fragua no ve lo que hace: si la declaración no es la de verdad, o C escribe fuera
de su sitio, el programa puede romperse. Para acotarlo sirven los contratos. `requires` se comprueba
antes de llamar y `ensures` al volver, y el demostrador los usa y dice de quién se fía:
`nada la para  main  (si C cumple: suma)`. Una función que llama a C nunca se prueba con valores
inventados.

Aún no se le puede dar a C una función de Fragua, ni llamar a las que admiten cualquier número de
argumentos, como `printf`.

## Ventanas

De momento, solo en Windows. Con `use window`, una aplicación es un bucle que dibuja y pregunta, y
tus datos son variables normales:

```fragua
use window

fn main() {
    var w = Window.open("Contador", 360, 200)
    var n = 0
    while w.next() {
        w.title(24, 20, 24, "Contador")
        w.text(24, 64, "Has pulsado {n} veces")
        if w.button(24, 110, 120, 40, "Sumar") { n += 1 }
    }
}
```

`w.next()` enseña lo que has dibujado, espera a que pase algo y empieza de nuevo con la ventana
limpia; devuelve `false` cuando la cierran. Si no pasa nada, el programa no gasta procesador. Para lo
que se mueve solo, `w.tick(16)` no espera más de 16 milésimas.

| Para | |
|---|---|
| Usar | `button(x, y, ancho, alto, texto) -> bool`, `input(x, y, ancho, alto, mut texto) -> bool` (Intro), `check(x, y, texto, mut sí)` |
| Escribir | `text(x, y, texto)`, `title(x, y, tamaño, texto)`, `write(x, y, tamaño, color, texto)`, `text_width(tamaño, texto)` |
| Dibujar | `rect`, `round` (esquinas redondas), `circle`, `line`; los colores son `0xRRGGBB` |
| Preguntar | `mouse()`, `clicked()`, `held()`, `over(x, y, ancho, alto)`, `typed()`, `pressed(Enter)`, `width()`, `height()` |
| Cambiar el aspecto | `w.back`, `w.ink`, `w.accent`: fondo, letras y color de lo que se pulsa |

`fragua build` crea un `.exe` que se abre sin consola; si falla, el error sale en un aviso. En
[ejemplos/ventana.fra](../ejemplos/ventana.fra) hay una lista de tareas en 30 líneas.

Para probar una aplicación sin mirarla, la variable `FRAGUA_WINDOW` puede señalar un guion con una
cosa por línea (`click 50 25`, `type hola`, `key 0`, `shot foto.bmp`…): el programa no abre ninguna
ventana y hace lo que diga.

## Internet

Con `use net`. Pedir algo es una línea; una respuesta como 404 no es un error, está en `status`:

```fragua
use net

fn main() -> Result<(), String> {
    let r = Http.get("https://example.com")?
    print("{r.status} {r.header("Content-Type")} {r.text().len()}")

    let sent = Http.post("https://example.com/login", "application/x-www-form-urlencoded", "name={url_encode("Ana & Luis")}")?
    print(sent.ok())
    Ok(())
}
```

Para lo demás está `var h = Http.new("PUT", url)`: `h.header(nombre, valor)`, `h.body`, `h.wait` (cuánto
puede estar callado el otro lado, en milésimas) y `h.max` (cuánto puede ocupar la respuesta), y luego
`h.send()`. Los certificados se comprueban siempre. Si el servidor manda a otra dirección se va, pero
nunca de `https` a `http`, y la contraseña que lleves en `Authorization` no pasa a otro sitio.

Ser un servidor es un bucle, como una ventana:

```fragua
use net

fn main() -> Result<(), String> {
    var server = Server.open(8080)?
    var visits = 0
    loop {
        let q = server.next()
        visits += 1
        if q.path == "/" { q.html("<h1>Visita {visits}</h1>") }
        else if q.path == "/hello" { let name = q.param("name").or("nadie"); q.plain("Hola, {name}") }
        else { q.file("web") }
    }
}
```

| De la petición `q` | |
|---|---|
| Leer | `method`, `path`, `param(nombre)` (`?nombre=…`), `field(nombre)` (un formulario), `header(nombre)`, `text()`, `body` |
| Contestar | `html`, `plain`, `json`, `send(número, tipo, texto)`, `bytes(número, tipo, bytes)`, `redirect(ruta)`, `file(carpeta)` |
| Antes de contestar | `set(cabecera, valor)`, con `var q` |

Contestar gasta la petición: hacerlo dos veces no compila. `Server.open` solo atiende a este ordenador;
para que lleguen otros, `Server.public`. `server.tick(ms)` no espera más de ese tiempo.

Lo que envían los demás se lee en Fragua, y está demostrado que nada de ello puede parar el programa
(si cumplen las conexiones, que son C). Quien se queda a medias o no lee no molesta al resto. Lo que
escriban otros no lo pongas tal cual en una página: en [ejemplos/servidor.fra](../ejemplos/servidor.fra)
está cómo hacerlo.

Para el JSON, `use json`:

```fragua
use json

test "json" {
    let j = Json.parse("""{"user": {"name": "Ana", "tags": ["a", "b"]}, "age": 31}""").unwrap()
    assert(j.text("user.name") == "Ana" && j.text("user.tags.1") == "b" && j.int("age") == 31)
    for t in j.items("user.tags") { print(t.text("")) }

    var out = Json.object()
    out.set("name", Text("Luis"))
    out.set("age", Int(25))
    assert("{out}" == """{"name":"Luis","age":25}""")
}
```

Lo que no está, o no es de esa clase, da un texto vacío, 0 o `false`; para distinguirlo, `j.has(ruta)` y
`j.find(ruta)`. También está demostrado que ningún JSON, por raro que sea, para el programa.

`Conn.open(servidor, puerto)`, con `send` y `read`, es una conexión a pelo para otros protocolos. En
Linux, `Http` usa la `libcurl` del sistema.

## Varios archivos

`use partes/figuras` trae todo lo de `partes/figuras.fra`, junto al archivo actual o desde la
carpeta del principal. Todos los nombres comparten un mismo espacio.

## En tu editor

La extensión de `editores/vscode` sirve para VS Code, Brasa Code y Cursor. Al escribir verás los
errores, el tipo de cada variable y, encima de cada función con `ensures` y de cada prueba con
parámetros, una de estas líneas:

- `✓ demostrado`: se cumple para todos los valores.
- `✓ demostrado · podría pararse`: lo que devuelve es correcto, pero con algunos valores el
  programa se pararía antes, por ejemplo por un desbordamiento.
- `? sin demostrar`: no lo sabe.

«Buscar un fallo» prueba miles de valores y marca el más pequeño que falla. Es lo único que ejecuta
tu código sin que pulses «ejecutar», y nunca lo hace con funciones que escriben en el disco.

En otros editores basta con decirles que arranquen `fragua lsp` para los archivos `.fra`. En Neovim:

```
vim.filetype.add({ extension = { fra = "fragua" } })
vim.lsp.config("fragua", { cmd = { "fragua", "lsp" }, filetypes = { "fragua" } })
vim.lsp.enable("fragua")
```

## Lo que todavía no hay

- Un servidor cifrado (`https`): de momento va detrás de otro que lo haga. WebSockets.
- Ventanas fuera de Windows, y en ellas imágenes, listas largas que se deslicen o copiar y pegar.
- Dar una función de Fragua a C.
- Exigir por escrito qué debe saber hacer un tipo genérico (*traits*): se comprueba al usarlo.
- Paquetes y espacios de nombres.
- Guardar funciones en variables o estructuras: solo se pueden pasar como argumento.
- Listas de tamaño fijo dentro de una estructura.
