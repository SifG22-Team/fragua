"""Mide lo que falta para la meta: que demostrar un programa cueste lo mismo que compilarlo.

    python bench/meta.py

Pasa `fragua prove --all` por los programas de `ejemplos/` y `bench/`, tal como están, y cuenta qué
responde. Compara también cuánto tarda en demostrar y en compilar (`fragua build`), de uno en uno
para que no se estorben. Con `VECES=3` repite cada medida y se queda con la mejor."""
import glob, os, re, subprocess, tempfile, time

here = os.path.dirname(os.path.abspath(__file__))
exe = os.environ.get("FRAGUA") or os.path.join(here, "..", "target", "release", "fragua" + (".exe" if os.name == "nt" else ""))
runs, env = int(os.environ.get("VECES", 1)), {**os.environ, "FRAGUA_LANG": "es"}

def run(*args):
    best = float("inf")
    for _ in range(runs):
        t = time.perf_counter()
        r = subprocess.run([exe, *args], capture_output=True, encoding="utf-8", stdin=subprocess.DEVNULL, env=env, timeout=120)
        best = min(best, time.perf_counter() - t)
    return best, r

total = dict.fromkeys(["funciones", "demostradas", "enteras", "con fallo", "comprobaciones", "cubiertas"], 0)
prove = build = 0.0
print(f"{'programa':26} funciones  nada la para  (ejecutadas enteras)  se para  comprobaciones  demostrar  compilar")
with tempfile.TemporaryDirectory() as d:
    for p in sorted(glob.glob(os.path.join(here, "..", "ejemplos", "*.fra")) + glob.glob(os.path.join(here, "*.fra"))):
        a, r = run("prove", "--all", p)
        b, c = run("build", p, "-o", os.path.join(d, "x.exe"))
        assert c.returncode == 0, c.stderr
        free, fns, broken, proved, checks, _ = map(int, re.findall(r"\d+", r.stdout.strip().split("\n")[-1])[:6])
        whole = r.stdout.count("(ejecutada entera")
        for k, n in zip(total, [fns, free - whole, whole, broken, checks, proved]):
            total[k] += n
        prove, build = prove + a, build + b
        print(f"{os.path.basename(p):26} {fns:9}  {free:12}  {whole:20}  {broken:7}  {proved:7} de {checks:3}  {a:7.2f} s  {b:6.2f} s")

t = total
known = t["demostradas"] + t["enteras"] + t["con fallo"]
print(f"\nResponde sobre {known} de {t['funciones']} funciones: {t['demostradas']} demostradas, {t['enteras']} ejecutadas enteras y {t['con fallo']} con un fallo a la vista.")
print(f"Comprobaciones cubiertas: {t['cubiertas']} de {t['comprobaciones']} ({100 * t['cubiertas'] / t['comprobaciones']:.0f} %).")
print(f"Demostrar: {prove:.1f} s. Compilar: {build:.1f} s. Relación: {prove / build:.1f}.")
