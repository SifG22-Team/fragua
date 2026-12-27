<div align="center">

<img src="docs/img/fragua.svg" width="88" alt="">

# Fragua

**A programming language that looks on its own<br>for the proof that your program cannot fail.**

[Download](../../releases/latest) &nbsp;·&nbsp; [Español](README.md)

</div>

A program can pass every test and fail tomorrow, with a value nobody tried. Fragua compiles your program and also tries to prove that
**no** value makes it fail. If there is a bug, it shows the values that cause it. If it cannot tell, it says so.

You write no proofs.

```rust
fn last(l: [int]) -> int { l[l.len() - 1] }
```

```console
$ fragua prove --all last.fra
  stops   last
            with l = []: index -1 out of bounds, length is 0
```

> **Version 0.4, experimental.** Good for learning it, trying it out and writing small programs. Do not use it yet for anything critical.

## What it can prove

**That nothing stops your program.** This list of songs starts again when it reaches the end:

```rust
struct Playlist { songs: List<String>, now: int }

impl Playlist {
    fn next(mut self) { self.now = (self.now + 1) % self.songs.len() }
    fn title(self) -> str { self.songs[self.now] }
}

fn main() {
    var p = Playlist { songs: ["One", "Two", "Three"], now: 0 }
    p.next()
    print(p.title())
}
```

```console
$ fragua prove --all playlist.fra
  always holds    Playlist: now >= 0 · now < songs.len()
  cannot stop   next  (with what this program creates)
  cannot stop   title  (with what this program creates)
  cannot stop   main  (with what this program creates)
```

It found the first line by itself: `now` always falls inside the list. So `title` never asks for a song that is not there, and `next`
never divides by zero. If one day you add `p.songs.clear()`, that is no longer true and it warns you.

**That it does what you promise.** `ensures` is what a function guarantees. Here, that the list ends up sorted and loses nothing:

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
$ fragua prove sort.fra
  proved    sort_it
```

It holds for every list, and nobody explained why the loops work. With `<` instead of `>`, it answers with a list that breaks it: `[1, 0]`.

There are three possible answers: **cannot stop**, proven for every value; **stops**, with an example that was really run; and **could
stop**, it does not know. What is left unproven is checked while the program runs, so it stops with a message instead of carrying on with
wrong data.

## Get started

1. Download Fragua from [Releases](../../releases), unpack it and add the folder to your PATH. Windows and Linux, x64 and ARM64.
2. Install `clang` 18 or later, which creates the executables, and open a new terminal:
   ```
   winget install MartinStorsjo.LLVM-MinGW.UCRT     # Windows
   sudo apt install clang lld                       # Ubuntu
   ```
3. Create your first program:
   ```
   fragua new hello
   fragua run hello
   ```

`fragua prove` proves what your functions promise; with `--all`, also that nothing stops them. `fragua build --prove` leaves the checks that
are already proven out of the executable.

The keywords and the library are in English; the [guide](docs/guia.md) and the [examples](ejemplos) are in Spanish. Error messages come in
both, and `FRAGUA_LANG=en` forces English. For VS Code and Cursor, install `fragua.vsix`, also in Releases.

## The language

- **Memory-safe without a garbage collector**, and without lifetime annotations (`'a`): it infers them.
- **Honest numbers.** A sum that does not fit stops the program, in optimised builds too.
- **Threads without surprises.** If two of them could change the same thing, it does not compile.
- **What you need is included:** text, files, maps, networking, JSON and, on Windows, windows. And any C library.
- **Tests with any value.** `test "…"(l: List<int>)` gets thousands of made-up lists and shrinks the first one that fails.

## How far it gets

> **The goal: proving a program should cost the same as compiling it.**

On the 17 programs in [ejemplos](ejemplos) and [bench](bench), with nothing written to help:

| | 0.3 | **0.4** | Goal |
|:--|:--|:--|:--|
| Functions proven | 12 | **18** | |
| Functions it has an answer for, even if it is a bug | 27 of 41 | **29 of 41** | 41 of 41 |
| Checks covered, one by one | 74 % | **80 %** | 100 % |
| Time to prove, if compiling takes 1 | about 4 | **about 4** | 1 |

We wrote those programs: they show how it advances, not how it will do on yours.

**It performs similarly to Rust** on our ten benchmarks. It falls furthest behind in loops over lists of numbers, because it checks every
sum and every position. If it proves that they cannot fail, `--prove` removes those checks:

| Milliseconds | Fragua | Fragua with `--prove` | Rust |
|:--|--:|--:|--:|
| Multiply and add two lists | 591 | **86** | 91 |
| Smooth a row of greys | 514 | **65** | 90 |

In other programs you hardly notice it. Every measurement, with its caveats, is in
[Figures (Spanish)](docs/cifras.md).

## What it does not guarantee

- **That the compiler itself has no bugs.** It is heavily tested, not proven. A bug in the prover could accept a false promise; with
  `--prove`, it could also affect memory.
- **That a program ends**, or that it does not run out of memory or stack.
- **What the C functions you use do.**
- **That it does what you meant.** Only what is written is proven.

Traits, packages, `https` servers, windows outside Windows and a Mac version are still missing.

## Related work

Others go much further: [Rattle](https://github.com/anthropics/rattle), by Anthropic, can prove any property, and
[SPARK](https://docs.adacore.com/spark2014-docs/html/ug/en/source/silver_level.html) has long been used in critical software. In exchange, they
usually ask someone to write part of the proof. Fragua proves simpler things and asks for nothing.

## Licence and contact

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option. What you compile with Fragua is yours.

The most useful thing you can send us is a program that Fragua accepts and that breaks memory, or a function it claims to have proven and is
false: **[support@sifg.net](mailto:support@sifg.net)**.

<sub>A project by [SifG22](https://www.sifg.net).</sub>
