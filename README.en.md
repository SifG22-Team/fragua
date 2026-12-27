<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/img/portada-en-dark.svg">
    <img alt="Fragua. It proves on its own what cannot fail, and shows you what breaks the rest." src="docs/img/portada-en-light.svg" width="100%">
  </picture>
</p>

<p align="center">
  <a href="#what-it-does"><b>What it does</b></a> &nbsp;·&nbsp;
  <a href="#get-started"><b>Get started</b></a> &nbsp;·&nbsp;
  <a href="#the-goal">The goal</a> &nbsp;·&nbsp;
  <a href="docs/guia.md">Guide (Spanish)</a> &nbsp;·&nbsp;
  <a href="docs/metodo.md">How it proves (Spanish)</a> &nbsp;·&nbsp;
  <a href="ejemplos">Examples</a> &nbsp;·&nbsp;
  <a href="README.md">Español</a>
</p>

**Fragua is a compiled programming language that tries to prove on its own that your program cannot fail.** When it succeeds, that
holds for every possible value. When it finds a bug, it shows the values that cause it. When it cannot tell, it says so.

You write the program; it looks for the proofs. It is memory-safe without a garbage collector and
[performs similarly to Rust](#speed).

> **Version 0.4, experimental.** Good for learning it, trying it out and writing small programs. The language may change, and we do
> not recommend it yet for anything critical.

## What it does

### 1. It finds what breaks

The average price of a shopping cart. Can you see the bug?

```
struct Cart { prices: List<int> }

fn average(c: Cart) -> int {
    var total = 0
    for p in c.prices { total += p }
    total / c.prices.len()
}
```

```
$ fragua prove --all cart.fra
  stops   average
            with c = Cart { prices: [] }: division by zero
            at cart.fra:6:11
            not proved at line 5
```

With an empty cart it divides by zero. That is not a suspicion: Fragua has run it with that value and it stopped. It also says what
it cannot be sure of, that the sum in line 5 always fits in an integer. And it is right: with huge prices it does not.

### 2. It proves what cannot break, and finds out why

A list of songs that starts again when it reaches the end:

```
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

```
$ fragua prove --all playlist.fra
  always holds    Playlist: now >= 0 · now < songs.len()
  cannot stop   next  (with what this program creates)
  cannot stop   title  (with what this program creates)
  cannot stop   main  (with what this program creates)
```

Nobody told it that `now` always falls inside the list: it found that out and proved it. That is how it knows that `title` never asks
for a song that is not there and that `next` never divides by zero. Add a `p.songs.clear()` later and it is no longer true, so it
tells you:

```
  stops   next
            with self = Playlist { songs: [], now: 0 }: division by zero
            at playlist.fra:4:51
```

### 3. It checks that you keep your promises

`ensures` is what a function guarantees. This one promises that the list ends up sorted and with the same items, none lost or
repeated:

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
$ fragua prove sort.fra
  proved    sort_it
```

Proved for every list, and nobody had to explain why the two loops work. Write `<` instead of `>` by mistake and it answers with a list
that breaks it: `[1, 0]`. [The whole example](ejemplos/demostrado/ordenar.fra).

<sub>The outputs are real, shortened: the final summary and some lines that do not matter here are missing.</sub>

| Answer | What it means |
|:--|:--|
| **cannot stop** | No allowed value causes an overflow, a division by zero, a missing position or a `panic`, here or in what it calls |
| **stops** | A real bug: it was run with those values and it stopped |
| **could stop** | It does not know, and shows the lines left to cover |

"With what this program creates" means that it relies on something it found out: it holds for your program as it is, not for any value
someone could write.

What is not proven is still checked while the program runs: it stops with a message instead of carrying on with wrong data.

## Get started

1. Download the package for your system from [Releases](../../releases), unpack it and add the folder to your PATH.
   Windows and Linux, x64 and ARM64. There is no Mac version yet.
2. Install `clang` 18 or later, which Fragua uses to create the executables, and open a new terminal.
   Windows: `winget install MartinStorsjo.LLVM-MinGW.UCRT`. Ubuntu: `sudo apt install clang lld`.
3. `fragua new hello`, then `fragua run hello`.

The keywords and the library are in English; the guide and the examples are in Spanish. Error messages come in both:
`FRAGUA_LANG=en` forces English. The extension for VS Code and Cursor is `fragua.vsix`, also in Releases.

## The goal

> **Proving a program should cost the same as compiling it.**

Tests find bugs, but only in the cases someone thought of. A proof covers **every** case, and it is expensive: for the seL4 kernel,
7,500 lines of C took about [200,000 lines of handwritten proof](https://trustworthy.systems/projects/OLD/l4.verified/numbers). We
believe the compiler can do a useful part of that work without asking for anything.

We measure how far we are on the 17 programs in [ejemplos/](ejemplos) and [bench/](bench), as they are, with no helpful annotations:

| | Version 0.3 | **Version 0.4** | Goal |
|:--|:--|:--|:--|
| **Proofs you have to write** | none | **none** | none |
| **Functions proven** | 12 | **18** | |
| **Functions it has an answer for**, even if it is a bug | 27 of 41 | **29 of 41** | 41 of 41 |
| **Checks covered**, one by one | 124 of 167 (74 %) | **134 of 167** (80 %) | 167 of 167 |
| **Time to prove**, if compiling takes 1 | about 4 | **about 4** | 1 |

The 29 answers are 18 functions proven, 7 that take and read nothing and were checked by running them in full, and 4 with a bug and
the values that cause it. We wrote those programs ourselves, so the figures show progress, not what to expect from any program.
Repeat them with `python bench/meta.py`.

No program can decide this for all possible programs, so "I don't know" will always exist. The aim is to make it rare in the programs
people really write.

## Speed

Fragua produces native code with LLVM, like Rust, and performs similarly. Geometric mean of ten benchmarks on Linux: if Fragua
takes 1, Rust takes 1.29 on ARM64 and 1.33 on x86-64. **That favours Fragua more than it should:** two benchmarks inflate it for
reasons unrelated to the language. Without them Rust takes 1.08 and 1.02, nearly a tie, and it wins some. The full table is in the
[Spanish README](README.md#velocidad). These figures are from 0.3.

**What is proven runs faster.** `fragua build --prove` leaves out the overflow, position and division checks that it proves, and
only those:

| Milliseconds | Fragua | Fragua with `--prove` | Rust | Rust, checking sums |
|:--|--:|--:|--:|--:|
| dot (multiply and add two lists) | 591 | **86** | 91 | 268 |
| blur (smooth a row of greys) | 514 | **65** | 90 | 530 |

<sub>Windows ARM64, best of 15 alternating runs, 27 December 2026. The Rust versions are written the same way, with indexes; others
might be faster. Repeat with `python bench/demostrado/medir.py`.</sub>

It does not always help: on the ten benchmarks above, which say nothing about their data, it makes no measurable difference. These
two state the range of their numbers in a `requires`, and that is enough.

## What it does not guarantee

- **That the compiler has no bugs.** It is heavily tested, not proven. A bug in the prover could accept a false promise, but it
  cannot break memory, because those checks stay in the program. With `--prove` you trust the prover for that too.
- **That a program ends**, or that it does not run out of memory or stack.
- **What C functions do**, if you call them.
- **That the program does what you meant.** Only what is written is proven.

## Related work

Others go much further in what they prove. [Rattle](https://github.com/anthropics/rattle), by Anthropic, can
prove any property, and in exchange someone, a person or an AI, writes most proofs.
[SPARK](https://docs.adacore.com/spark2014-docs/html/ug/en/source/silver_level.html) has long proven the absence of run-time errors
in critical software; its loops may need invariants written by hand. Fragua proves simpler properties and asks for nothing.

## Licence and contact

[MIT](LICENSE-MIT) or [Apache 2.0](LICENSE-APACHE), at your option. What you compile with Fragua is yours. Questions and bugs:
**[support@sifg.net](mailto:support@sifg.net)**. The most useful thing you can send us is a program that Fragua accepts and that
breaks memory, or a function it claims to have proven and is false.
