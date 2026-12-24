<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/portada-en-dark.svg">
    <img alt="Fragua. It proves on its own what cannot fail, and shows you what breaks the rest." src="docs/img/portada-en-light.svg" width="100%">
  </picture>
</p>

<p align="center">
  <a href="#get-started"><b>Get started</b></a> &nbsp;·&nbsp;
  <a href="docs/guia.md">Guide (Spanish)</a> &nbsp;·&nbsp;
  <a href="ejemplos">Examples</a> &nbsp;·&nbsp;
  <a href="README.md">Español</a>
</p>

**Fragua is a compiled programming language, as fast as Rust, that checks your code for you.** For each function it
tells you one of these: nothing can stop it, the exact values that stop it, or that it does not know yet. You never
write a proof.

> Version 0.3, experimental: good for trying it out and for small programs. The language may still change.

## See it in ten seconds

An ordinary function, with no hints. Can you see the bug?

```
struct Cart { prices: List<int> }

fn average(c: Cart) -> int {
    var total = 0
    for p in c.prices { total += p }
    total / c.prices.len()
}
```

Fragua can:

```
$ fragua prove --all cart.fra
  stops   average
            with c = Cart { prices: [] }: division by zero
            at cart.fra:6:11
```

(Shortened output.)

## Get started

1. Download the package for your system from [Releases](../../releases), unpack it and add the folder to your PATH.
   Windows and Linux, x64 and ARM64. There is no Mac version yet.
2. Install `clang` 18 or later, which Fragua uses to create the executables, and open a new terminal.
   Windows: `winget install MartinStorsjo.LLVM-MinGW.UCRT`. Ubuntu: `sudo apt install clang lld`.
3. `fragua new hello`, then `fragua run hello`.

The keywords and the library are in English; the guide and the examples are in Spanish. Error messages come in both:
`FRAGUA_LANG=en` forces English. The extension for VS Code and Cursor is `fragua.vsix`, also in Releases.

## A web server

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

The part that reads requests is proven whole: nothing a stranger sends can stop it. So is the JSON reader.

## Where it stands today

On the 17 programs in [ejemplos/](ejemplos) and [bench/](bench), with no hints, it answers for **27 of 41** functions: 19
that nothing can stop and 8 with the values that stop them. It proves **124 of 167** checks.

On average over ten benchmarks on Linux, Rust takes 1.29 times as long as Fragua on ARM64 and 1.33 on x86-64. **Two of
them inflate that average**: without them it is nearly a tie (1.08 and 1.02), and Rust wins some.

"Proven" assumes that the compiler is right. It does not promise that a program ends, and it does not cover running out
of memory or C code.

## Licence and contact

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option. What you compile with Fragua is yours. Questions and
bugs: [support@sifg.net](mailto:support@sifg.net). The most useful thing you can send us is a program that Fragua accepts
and that breaks memory, or a function it claims to have proven and is false.
