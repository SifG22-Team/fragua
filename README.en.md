# Fragua

**A programming language as fast as Rust that proves, on its own, which parts of your code cannot crash,
and shows you the values that crash the rest.**

Compiled, no garbage collector, memory checked at compile time, no lifetime annotations. Error
messages in English and Spanish. *Version 0.3, experimental, by SifG22.* [Español](README.md)

```
use net

fn main() -> Result<(), String> {
    var server = Server.open(8080)?
    var visits = 0
    loop {
        let q = server.next()
        visits += 1
        if q.path == "/" { q.html("<h1>Visit {visits}</h1>") } else { q.file("web") }
    }
}
```

`fragua prove --all` looks at every function of an ordinary program, with nothing annotated, and either
proves that nothing can stop it (no overflow, no bad index, no `panic`) or shows the values that break it:

```
  se para         peek
                    con self = Parser { text: "", pos: -1 }: posición -1 fuera de la lista
```

It answers for 27 of the 41 functions in [ejemplos/](ejemplos) and [bench/](bench), with no hints. The
HTTP server and the JSON reader are proven whole: no request or document, however malformed, can stop them.
"Proven" assumes that the compiler is right and does not cover running out of memory, or C code.

## Install

1. Download the package for your system from [Releases](../../releases), unpack it and add it to your PATH.
2. Install `clang` 18 or later. Windows: `winget install MartinStorsjo.LLVM-MinGW.UCRT`. Ubuntu:
   `sudo apt install clang lld`.
3. `fragua new hello`, then `fragua run hello`.

Windows and Linux, x64 and ARM64. The editor extension is `fragua.vsix`. The [guide](docs/guia.md) is in
Spanish, and so are the examples; keywords and the library are in English. `FRAGUA_LANG=en` forces English
messages.

## Licence and contact

Fragua is available under the [MIT](LICENSE-MIT) or the [Apache 2.0](LICENSE-APACHE) licence, at your option.
What you compile with it is yours. Questions and bugs: [support@sifg.net](mailto:support@sifg.net).
