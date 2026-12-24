"""Busca agujeros en el control de memoria: inventa funciones que miran, mueven, vacían y reordenan
textos y listas, se queda con las que Fragua acepta y las ejecuta con FRAGUA_GUARD=1, donde tocar
memoria liberada corta el programa. Ninguna debería.

    python pruebas/azar/memoria.py [segundos] [semilla]
"""
import os, random, re, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

secs, seed = float(sys.argv[1]) if len(sys.argv) > 1 else 50, int(sys.argv[2]) if len(sys.argv) > 2 else 1
F = os.environ.get("FRAGUA", "fragua")
env = dict(os.environ, FRAGUA_LANG="es", FRAGUA_GUARD="1")
HEAD = '''struct P { s: str, n: int }
struct N { a: String, b: List<String> }
enum E { A(String), B(List<String>), C(int) }
fn mk(n: int) -> List<String> { var l: List<String> = []; for i in 0..n { l.push("texto bastante largo {i} de {n}") }; l }
fn first(l: [String]) -> str { if l.len() > 0 { l[0] } else { "nada" } }
fn pick(a: str, b: str) -> str { if a.len() % 2 == 0 { a } else { b } }
fn half(a: str) -> str { a.cut(0, a.len() / 2) }
fn keep(mut l: List<str>, v: str) { }
fn give(move s: String) -> String { s }
fn edit(mut s: String) { s.push_str(" y más, y más, y más todavía") }
fn look(p: P) -> str { p.s }
fn part(n: N) -> str { if n.b.len() > 1 { n.b[1] } else { n.a } }
fn some(l: [str]) -> List<str> { l.filter(|z| z.len() > 2) }
fn one(l: [str]) -> str { for z in l { if z.len() > 1 { return z } }; "nada" }
fn deep(l: [str]) -> str { one(l.map(|z| z.trim())) }
fn sub(l: [str]) -> [str] { if l.len() > 1 { l[1..] } else { l } }
fn ps(l: [P]) -> str { for z in l { if z.n > 0 { return z.s } }; "" }
fn all(mut l: List<str>, h: [str]) { for z in h { l.push(z) } }
fn tags(l: [String]) -> List<&String> { var r: List<&String> = []; for z in l { r.push(z) }; r }
fn few(r: [&String]) -> List<&String> { r.filter(|z| z.len() > 3) }
fn top(r: [&String]) -> str { if r.len() > 0 { r[0] } else { "nada" } }
fn sum(v: str) -> int { var t = 0; for b in v.bytes() { t = t +% b as int }; t }
'''
VARS = '''    var (s, t) = ("uno muy largo para que no quepa", "dos igual de largo que el otro uno")
    var (s, t) = (s.to_string(), t.to_string())
    var (l, k) = (mk(3), mk(2))
    var (v, w): (str, str) = ("", "x")
    var g: List<str> = []
    var h: [str] = []
    var r: List<&String> = []
    var o: Option<str> = None
    var p = P { s: "p", n: 1 }
    var n = N { a: "campo a, largo también", b: mk(2) }
    var e = B(mk(2))
    var m: Map<String, String> = Map.new()
    var x: Box<String> = Box.new("en una caja con texto largo".to_string())
    var c = 0
'''
END = "    sum(s) +% sum(t) +% l.fold(0, |a, z| a +% sum(z)) +% sum(v) +% sum(w) +% g.fold(0, |a, z| a +% sum(z)) +% h.fold(0, |a, z| a +% sum(z)) +% r.fold(0, |a, z| a +% sum(z)) +% sum(o.or(\"\")) +% sum(p.s) +% sum(n.a) +% c"
ENDS = [END, "    sum(v) +% c", "    sum(p.s) +% sum(w)", "    g.fold(0, |a, z| a +% sum(z))", "    sum(o.or(\"\")) +% c", "    h.fold(0, |a, z| a +% sum(z))", "    r.fold(0, |a, z| a +% sum(z))", "    sum(top(r)) +% c", "    l.len() +% c"]

def gen(r):
    R = r.choice
    S = lambda: R(["s", "t", "n.a"])
    L = lambda: R(["l", "k", "n.b"])
    V = lambda: R(["v", "w"])
    def view():
        return R([V, S, lambda: f"first({L()})", lambda: f"pick({V()}, {V()})", lambda: f"pick({V()}, {S()})", lambda: f"half({view()})", lambda: "p.s", lambda: "look(p)", lambda: "part(n)",
                  lambda: "o.or(\"\")", lambda: f"{S()}.trim()", lambda: f"{V()}.trim()", lambda: "\"fijo\"", lambda: "x", lambda: f"{L()}.last().map(|z| z.trim()).or(\"\")",
                  lambda: f"{{ let q = {view0()}; q }}", lambda: f"if c > 2 {{ {view0()} }} else {{ {view0()} }}", lambda: "first(mk(2))", lambda: "m.get(v).map(|z| z.trim()).or(w)",
                  lambda: f"top({rs()})", lambda: f"{rs()}.map(|z| z.trim()).last().or(\"\")", lambda: f"one({many()})", lambda: f"deep({many()})", lambda: f"ps([p, P {{ s: {view0()}, n: 1 }}])", lambda: f"{many()}.last().or(\"\")"])()
    def many():
        return R([lambda: "g", lambda: "h", lambda: "g", lambda: f"{S()}.words().to_list()", lambda: f"{V()}.split(\" \").to_list()", lambda: f"some({many()})", lambda: f"{many()}.map(|z| {R(['z.trim()', 'half(z)', 'pick(z, v)'])})",
                  lambda: f"{many()}.filter(|z| z.len() > {V()}.len())", lambda: f"[{view0()}, {view0()}]", lambda: f"{L()}.map(|z| z.trim())", lambda: f"sub({many()})"])()
    def rs():
        return R([lambda: "r", lambda: "r.clone()", lambda: "m.keys()", lambda: "m.values()", lambda: f"tags({L()})", lambda: f"few({rs()})", lambda: f"few(tags({L()}))", lambda: "r.filter(|z| z.len() > 2)", lambda: "r.to_list()", lambda: f"[{R(['s', 't'])}]"])()
    def view0(): return R([V(), S(), f"first({L()})", "p.s", "\"y\""])
    def own(): return R([f"{S()}.clone()", f"{V()}.to_string()", S(), f"give({S()})", "\"nuevo {c} y bastante largo\"", f"replace(mut {S()}, String.new())", f"{L()}.pop().or(String.new())", "x.clone().into()"])
    def body(d): return "; ".join(stmt(d + 1) for _ in range(R([1, 1, 2, 3])))
    def stmt(d=0):
        a = [lambda: f"{V()} = {view()}"] * 5 + [
            lambda: f"r = {rs()}", lambda: f"r = {rs()}", lambda: f"r.push({R(['s', 't', 'n.a'])})", lambda: "r.sort()", lambda: "r.reverse()", lambda: f"r.extend({rs()})", lambda: "r.clear()",
            lambda: f"if let Some(z) = r.pop() {{ {V()} = z }}", lambda: f"if let Some(z) = r.first() {{ {V()} = z.trim() }}", lambda: f"if let Some(z) = r.max() {{ {V()} = z.trim() }}", lambda: f"if r.len() > 1 {{ r.swap(0, 1); {V()} = r[0] }}", lambda: f"if r.len() > 0 {{ r[0] = {R(['s', 't'])} }}",
            lambda: f"for z in {rs()} {{ {V()} = z }}", lambda: f"r.retain(|z| z.len() > {V()}.len())", lambda: f"if r.len() > 0 {{ {V()} = r.remove(0) }}", lambda: f"if let Some(z) = {L()}.first() {{ r.insert(0, z) }}",
            lambda: f"g = {many()}", lambda: f"g = some({many()})", lambda: f"h = {R(['g', 'sub(g)', 'sub(h)', many()])}", lambda: f"all(mut g, {many()})", lambda: "g = h.to_list()", lambda: f"for z in {many()} {{ {V()} = z }}",
            lambda: f"g.push({view()})", lambda: "g.clear()", lambda: f"if g.len() > 0 {{ {V()} = g[0] }}", lambda: f"keep(mut g, {view()})",
            lambda: f"o = Some({view()})", lambda: "o = None", lambda: f"if let Some(z) = o {{ {V()} = z }}", lambda: f"p = P {{ s: {view()}, n: 2 }}", lambda: f"p.s = {view()}",
            lambda: f"{S()} = {own()}", lambda: f"edit(mut {S()})", lambda: f"{S()}.clear()", lambda: f"{S()}.push_str({view()})",
            lambda: f"{L()}.push({own()})", lambda: f"{L()}.clear()", lambda: f"{L()} = mk({R([0, 1, 4])})", lambda: f"if {L()}.len() > 1 {{ {L()}.swap(0, 1) }}", lambda: f"{L()}.sort()", lambda: f"{L()}.reverse()",
            lambda: f"if let Some(z) = {L()}.pop() {{ {S()} = z }}", lambda: f"if let Some(z) = {L()}.get(0) {{ {V()} = z }}", lambda: f"{L()}.retain(|z| z.len() > {V()}.len())",
            lambda: f"{L()} = {L()}.map(|z| z.clone())", lambda: f"swap(mut {R(['s', 't'])}, mut n.a)", lambda: "swap(mut l, mut k)", lambda: "swap(mut v, mut w)",
            lambda: f"m.insert({own()}, {own()})", lambda: f"if let Some(z) = m.get({V()}) {{ {V()} = z }}", lambda: f"_ = m.remove({V()})", lambda: "m.clear()", lambda: f"for (a, b) in m {{ {V()} = {R(['a', 'b'])} }}",
            lambda: f"x = Box.new({own()})", lambda: f"n = N {{ a: {own()}, b: mk(2) }}", lambda: f"let {{}}".format(""), lambda: "c += 1",
            lambda: f"e = {R([f'A({own()})', 'B(mk(2))', 'C(1)', f'B({L()}.clone())'])}", lambda: f"match e {{ A(z) => {{ {V()} = z }}, B(z) => {{ {V()} = first(z) }}, C(_) => {{}} }}",
            lambda: f"match mut e {{ A(z) => z.push_str({view()}), B(z) => z.push({own()}), C(z) => {{ z += 1 }} }}", lambda: f"match mut e {{ B(z) => {{ {V()} = first(z); {stmt(9)} }}, _ => {{}} }}"]
        if d < 3:
            a += [lambda: f"if c % 2 == {R('01')} {{ {body(d)} }}", lambda: f"if c > 1 {{ {body(d)} }} else {{ {body(d)} }}", lambda: f"for z in {L()} {{ {V()} = z; {body(d)} }}", lambda: f"for mut z in {L()} {{ {R(['edit(mut z)', 'z.clear()', 'z = mk(1)[0].clone()', f'z.push_str({V()})'])}; {body(d)} }}",
                  lambda: f"for i in 0..3 {{ {body(d)}; c += i }}", lambda: f"while c < 5 {{ c += 1; {body(d)} }}", lambda: f"loop {{ {body(d)}; c += 1; if c > 4 {{ break }} }}",
                  lambda: f"{{ let q = mk(2); {V()} = {R(['first(q)', 'w', 'half(q[1])'])}; {body(d)} }}", lambda: f"{{ var q = {own()}; {body(d)}; {S()} = q }}", lambda: f"for z in g {{ {V()} = z; {body(d)} }}",
                  lambda: f"if c > 3 {{ {R(['return 1', body(d)])} }}", lambda: f"{L()}.each(|z| {{ {R(['c += z.len()', f'{V()} = z', f'{S()}.push_str(z)', body(d)])} }})"]
        out = R(a)()
        return "c += 2" if out == "let " else out
    lines = [stmt() for _ in range(r.randrange(3, 11))]
    return "    " + "\n    ".join(lines) + "\n" + r.choice(ENDS)

def run(cmd, t):
    try:
        o = subprocess.run(cmd, capture_output=True, timeout=t, env=env, stdin=subprocess.DEVNULL)
        return o.returncode & 0xFFFFFFFF, (o.stdout + o.stderr).decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return -1, "tarda"

end, total, lies = time.time() + secs, [0, 0, 0], []
def one(i):
    if time.time() > end: return
    r = random.Random(seed * 1000003 + i)
    fns = [gen(r) for _ in range(40)]
    p = os.path.join(d, f"m{i}.fra")
    made = len(fns)
    for _ in range(12):
        text, owner = HEAD, []
        owner += [-1] * HEAD.count("\n")
        for j, f in enumerate(fns):
            one = f"fn f{j}() -> int {{\n{VARS}{f}\n}}\n"
            text += one
            owner += [j] * one.count("\n")
        text += "fn main() {\n    let a = args()\n    let i = a[0].to_int().unwrap()\n" + "".join(f"    if i == {j} {{ print(f{j}()) }}\n" for j in range(len(fns))) + "}\n"
        open(p, "w", encoding="utf-8", newline="").write(text)
        code, out = run([F, "check", p], 30)
        if code == 0: break
        bad = {owner[int(n) - 1] for n in re.findall(r"\.fra:(\d+):", out) if int(n) <= len(owner)} - {-1}
        if code != 1 or not bad: lies.append(("el compilador falla", text, out[:500])); return
        fns = [f for j, f in enumerate(fns) if j not in bad]
        if not fns: return
    else: return
    x = p[:-4] + ".exe"
    code, out = run([F, "build", "--debug-memory", p, "-o", x], 60)
    if code: lies.append(("no se genera", text, out[:500])); return
    for j, f in enumerate(fns):
        code, out = run([x, str(j)], 4)
        total[2] += 1
        # 101 es pararse con un aviso; -1, un bucle sin fin. 102 es la vigilancia.
        if code not in (0, 101, -1) or "MEMORIA" in out: lies.append((f"función f{j}: {code:x} {out[-200:]}", f, ""))
    total[0] += made; total[1] += len(fns)
    os.remove(x)

with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as d, ThreadPoolExecutor(int(os.environ.get("HILOS", 4))) as pool:
    i = 0
    while time.time() < end and len(lies) < 6:
        list(pool.map(one, range(i, i + 16))); i += 16
for what, text, out in lies[:6]: print("==", what, "\n" + text, "\n" + out)
print(f"inventadas: {total[0]} · aceptadas: {total[1]} · ejecutadas: {total[2]} · rotas: {len(lies)}")
sys.exit(bool(lies))
