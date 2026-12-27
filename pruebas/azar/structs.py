"""Busca mentiras en lo que Fragua descubre de los struct.

    python pruebas/azar/structs.py [segundos] [semilla]

Inventa programas con un struct y métodos que lo cambian de cualquier manera, y los ejecuta con
`--prove` comprobando además todo lo que ha dado por descubierto (FRAGUA_DUDA). Si algo de eso deja de
cumplirse, o si el programa no hace lo mismo que sin `--prove`, es un error grave y se guarda."""
import os, random, re, subprocess, sys, tempfile, threading, time

here = os.path.dirname(os.path.abspath(__file__))
exe = os.environ.get("FRAGUA") or os.path.join(here, "..", "..", "target", "release", "fragua" + (".exe" if os.name == "nt" else ""))
secs, seed = float(sys.argv[1]) if len(sys.argv) > 1 else 60, int(sys.argv[2]) if len(sys.argv) > 2 else 1
threads = int(os.environ.get("HILOS", 4))
count = dict.fromkeys(["inventados", "no compilan", "sin descubrir", "descubren", "se paran", "no acaban", "MENTIRAS"], 0)
lock = threading.Lock()

def gen(r):
    R = r.choice
    num = lambda: str(R([0, 0, 1, 1, 2, 3, 5, 10]))
    field = lambda: R(["n", "k"])
    lst = lambda: R(["l", "m"])
    def val(d=0):
        return R([num, lambda: "a", lambda: f"self.{field()}", lambda: f"self.{lst()}.len()", lambda: f"min({val(d + 1) if d < 2 else 'a'}, self.{lst()}.len())",
                  lambda: f"(self.{field()} + {num()})", lambda: f"(self.{field()} - {num()})", lambda: f"(a % {R([2, 3, 5])})", lambda: f"self.other(a)" if d < 2 else "a",
                  lambda: f"(if {cond(d + 1)} {{ {num()} }} else {{ self.{field()} }})" if d < 2 else num()])()
    def cond(d=0):
        return R([lambda: f"self.{field()} {R(['<', '<=', '>', '>=', '==', '!='])} {num()}", lambda: f"self.{field()} {R(['<', '<=', '>'])} self.{lst()}.len()",
                  lambda: f"a {R(['<', '>', '=='])} {num()}", lambda: f"!self.{lst()}.is_empty()", lambda: "self.n < self.k", lambda: f"self.{lst()}.len() < self.{lst()}.len()"])()
    def stmt(d=0):
        s = R([lambda: f"self.{field()} = {val()}", lambda: f"self.{field()} {R(['+=', '-='])} {num()}", lambda: f"self.{lst()}.push({val()})", lambda: f"_ = self.{lst()}.pop()",
               lambda: f"self.{lst()}.clear()", lambda: "self.l.push(a); self.m.push(a)", lambda: "_ = self.l.pop(); _ = self.m.pop()", lambda: f"self.{field()} += 1; self.{lst()}.push(a)",
               lambda: f"swap(mut self.n, mut self.k)", lambda: f"bump(mut self.{field()}, a)", lambda: f"_ = replace(mut self.{lst()}, [{num()}])",
               lambda: f"self.k = {val()}; self.n = {val()}", lambda: f"[1, 2].each(|x| self.{field()} += x)", lambda: f"self.{lst()}.truncate({val()})",
               lambda: f"any_(mut self, {R(['a', '1.5'])})", lambda: f"self.n = (self.n + 1) % self.l.len()", lambda: f"self.{lst()}[0] = {val()}",
               lambda: f"if {cond()} {{ {body(d + 1)} }}" if d < 2 else "self.n += 0", lambda: f"if {cond()} {{ {body(d + 1)} }} else {{ {body(d + 1)} }}" if d < 2 else "self.k += 0",
               lambda: f"if {cond()} {{ return }}", lambda: f"for i in 0..{R(['a', '3', 'self.l.len()'])} {{ {body(d + 1)} }}" if d < 2 else "self.n += 0",
               lambda: f"while {cond()} {{ {body(d + 1)}; if self.l.len() > 20 || self.n > 50 || self.n < -50 {{ break }}; self.n += 1 }}" if d < 1 else "self.k += 0"])()
        return s
    def body(d=0):
        return "; ".join(stmt(d) for _ in range(r.randint(1, 3)))
    n = r.randint(1, 4)
    text = "struct S { n: int, k: int, l: List<int>, m: List<int> }\nfn bump(mut n: int, a: int) { n += a }\n"
    inner = stmt(2).replace("self", "s").replace("a)", "1)").replace("return", "s.n += 0")
    # Que no se llame a sí misma: no acabaría.
    text += f"fn any_<T>(mut s: S, x: T) {{ {'s.k += 1' if 'any_' in inner else inner} }}\n"
    text += "impl S {\n    fn other(self, a: int) -> int { min(a, self.k) }\n"
    text += "".join(f"    fn m{i}(mut self, a: int) {{ {body()} }}\n" for i in range(n)) + "}\n"
    pair = R(["[], m: []", "[1], m: [2]", "[1, 2], m: [0]", "[], m: [3]"])
    text += f"fn main() {{\n    var s = S {{ n: {num()}, k: {num()}, l: {pair} }}\n    let a = args().len()\n"
    for _ in range(r.randint(2, 8)):
        text += f"    s.m{r.randrange(n)}({R(['a', num(), 'a + ' + num(), '-1'])})\n"
        if r.random() < .3:
            text += "    print(s)\n"
    return text + "    print(s)\n}\n"

def call(args, secs, **more):
    return subprocess.run(args, capture_output=True, encoding="utf-8", errors="replace", stdin=subprocess.DEVNULL, env={**os.environ, "FRAGUA_LANG": "es", **more}, timeout=secs)

def run(p, *more, **env):
    # Se compila aparte: si el programa no acaba, lo que hay que parar es el programa.
    x = p[:-4] + ".exe"
    r = call([exe, "build", *more, p, "-o", x], 60, **env)
    if r.returncode:
        return "no se genera", r.stdout, r.stderr
    r = call([x, "x"], 5)
    return r.returncode, r.stdout, r.stderr

def work(k, d, end):
    r = random.Random(seed * 1000 + k)
    while time.time() < end:
        text = gen(r)
        p = os.path.join(d, f"s{k}.fra")
        with open(p, "w", encoding="utf-8", newline="\n") as f:
            f.write(text)
        try:
            c = call([exe, "prove", "--all", p], 60)
            what = "sin descubrir"
            if "aquí no" in c.stderr or "error" in c.stderr:
                what = "no compilan"
            elif "siempre cumple" in c.stdout:
                a, b = run(p, "--prove", FRAGUA_DUDA="1"), run(p)
                what = "se paran" if b[0] else "descubren"
                if a != b or "deja de cumplir" in a[2] or "MENTIRA" in c.stdout or "panicked" in a[2]:
                    what = "MENTIRAS"
        except subprocess.TimeoutExpired:
            what = "no acaban"
        with lock:
            count["inventados"] += 1
            count[what] += 1
            if what == "MENTIRAS":
                with open(os.path.join(here, f"mentira-struct-{seed}-{count[what]}.fra"), "w", encoding="utf-8") as f:
                    f.write(f"// {c.stdout.strip().splitlines()[0]}\n// {a[2].strip()[:300]!r}\n{text}")

with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d:
    end = time.time() + secs
    ts = [threading.Thread(target=work, args=(k, d, end)) for k in range(threads)]
    [t.start() for t in ts]
    [t.join() for t in ts]
print(" · ".join(f"{k}: {v}" for k, v in count.items()))
sys.exit(count["MENTIRAS"] > 0)
