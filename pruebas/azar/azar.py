"""Busca mentiras del demostrador: rompe al azar las funciones de esta carpeta y, a cada una de la
que `fragua prove --all` diga que nada la para, le lanza miles de valores inventados.

    python pruebas/azar/azar.py [segundos] [semilla]

Si encuentra una mentira la enseña, deja el programa en `mentira-N.fra` y acaba con error."""
import os, random, re, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

here = os.path.dirname(os.path.abspath(__file__))
exe = os.environ.get("FRAGUA") or os.path.join(here, "..", "..", "target", "debug", "fragua" + (".exe" if os.name == "nt" else ""))
secs, seed = float(sys.argv[1]) if len(sys.argv) > 1 else 50, int(sys.argv[2]) if len(sys.argv) > 2 else 1
env = {**os.environ, "FRAGUA_LANG": "es"}
SWAP = [["+", "-", "*", "+%", "-%"], ["/", "%"], ["<", "<=", ">", ">=", "==", "!="], ["&&", "||"], ["+=", "-="], ["..", "..="], ["&", "|", "^"], ["min", "max"], ["true", "false"], ["break", "continue"]]
TOKEN = re.compile(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])+\'|\w+|\+%|-%|\*%|&&|\|\||\.\.=|\.\.|[+\-*/<>=!]=|->|=>|<<|>>|\s+|.')

def functions(text):
    """(nombre, principio del cuerpo, final) de cada función de una línea."""
    for m in re.finditer(r"^( *)fn (\w+)\(.*\}$", text, re.M):
        if m[2] != "main":
            yield m[2], m.start(), m.end()

def mutate(r, body):
    t = TOKEN.findall(body)
    # Se cambia el cuerpo, y también lo que pide y lo que promete.
    start = min(t.index(w) for w in ("requires", "ensures", "{") if w in t)
    for _ in range(r.choice([1, 1, 1, 2, 3])):
        spots = [i for i in range(start, len(t)) if t[i].strip()]
        i = r.choice(spots)
        w = t[i]
        group = next((g for g in SWAP if w in g), None)
        if group:
            t[i] = r.choice([x for x in group if x != w])
        elif w.isdigit():
            t[i] = str(r.choice([0, 1, 2, 3, int(w) + 1, max(0, int(w) - 1), int(w) * 2, 9223372036854775807]))
        elif re.fullmatch(r"[a-z_]\w*", w):
            names = [x for x in t if re.fullmatch(r"[a-z]\w?", x)]
            t[i] = r.choice(names) if names else w
        elif w == ";" or r.random() < 0.3:
            # Quita una instrucción entera.
            j = next((k for k in range(i + 1, len(t)) if t[k] in ";}"), None)
            if j and "{" not in t[i:j]:
                t[i + 1:j] = []
    return "".join(t)

def one(job):
    n, path, d = job
    r = random.Random(f"{seed}-{n}")
    text = open(path, encoding="utf-8").read()
    name, a, b = r.choice(list(functions(text)))
    new = mutate(r, text[a:b])
    if new == text[a:b]:
        return None
    f = os.path.join(d, f"m{n}.fra")
    open(f, "w", encoding="utf-8", newline="\n").write(text[:a] + new + text[b:])
    if subprocess.run([exe, "check", f], capture_output=True, env=env).returncode:
        os.remove(f)
        return "no compila", name, new, ""
    try:
        o = subprocess.run([exe, "prove", "--all", f], capture_output=True, env={**env, "FRAGUA_DUDA": name}, timeout=60)
        out = o.stdout.decode("utf-8", "replace") + o.stderr.decode("utf-8", "replace")
    except subprocess.TimeoutExpired:
        return "lento", name, new, ""
    kind = "MENTIRA" if "MENTIRA" in out else "nada la para" if "nada la para  " in out else "se para" if "  se para" in out else "abierta" if "podría pararse" in out else "raro"
    if kind in ("MENTIRA", "raro"):
        keep = os.path.join(here, f"mentira-{seed}-{n}.fra")
        os.replace(f, keep)
    else:
        os.remove(f)
    return kind, name, new, out

seeds = sorted(os.path.join(here, f) for f in os.listdir(here) if f.endswith(".fra") and not f.startswith("mentira"))
count, t0, bad = {}, time.time(), []
with tempfile.TemporaryDirectory() as d, ThreadPoolExecutor(int(os.environ.get("HILOS", 4))) as pool:
    n = 0
    while time.time() - t0 < secs:
        jobs = [(n + i, seeds[(n + i) % len(seeds)], d) for i in range(16)]
        n += 16
        for x in pool.map(one, jobs):
            if x:
                count[x[0]] = count.get(x[0], 0) + 1
                if x[0] in ("MENTIRA", "raro", "lento"):
                    bad.append(x)
for kind, name, new, out in bad[:12]:
    print(f"== {kind} {name}\n{new.strip()}\n{out[:700]}")
print(" · ".join(f"{k}: {v}" for k, v in sorted(count.items())))
sys.exit(any(b[0] != "lento" for b in bad))
