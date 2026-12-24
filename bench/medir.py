"""Compara Fragua con Rust y, si está instalado, con Blood: misma salida, ejecuciones alternas y
el mejor tiempo de varias. Blood se busca en la variable BLOOD o en el PATH."""
import math, os, shutil, statistics, subprocess, sys, tempfile, time
from concurrent.futures import ThreadPoolExecutor

here = os.path.dirname(os.path.abspath(__file__))
fra = os.path.join(here, "..", "target", os.environ.get("PERFIL", "release"), "fragua.exe" if os.name == "nt" else "fragua")
blood = os.environ.get("BLOOD") or shutil.which("blood")
names = sys.argv[1:] or ["nbody", "fannkuch", "trees", "words", "sort", "matrix", "fib", "lines", "sums", "mandel"]
RUNS = int(os.environ.get("VECES", 5))

with tempfile.TemporaryDirectory() as d:
    exe = lambda n, k: os.path.join(d, f"{n}-{k}.exe")
    def build(n):
        subprocess.run([fra, "build", "--native", os.path.join(here, n + ".fra"), "-o", exe(n, "fra")], check=True)
        base = ["rustc", "--edition", "2021", "-Awarnings", "-Copt-level=3", "-Ctarget-cpu=native", "-Ccodegen-units=1", "-Cpanic=abort", os.path.join(here, n + ".rs")]
        subprocess.run(base + ["-o", exe(n, "rs")], check=True)
        subprocess.run(base + ["-Coverflow-checks=on", "-o", exe(n, "rsc")], check=True)
    with ThreadPoolExecutor(3) as p:
        list(p.map(build, names))
    kinds = ["fra", "rs", "rsc"]
    if blood:
        # Con sus opciones de siempre y con las más fuertes: cuenta la que salga mejor.
        src = os.path.join(d, "blood")
        shutil.copytree(os.path.join(here, "blood"), src)
        env = {**os.environ, "BLOOD_CPU": "native"}
        for n in names:
            for k, more in (("bl", []), ("bl3", ["--opt", "3", "--lto", "thin"])):
                subprocess.run([blood, "build", n + ".main", *more, "-o", exe(n, k)], cwd=src, env=env, check=True, stdout=subprocess.DEVNULL)
        kinds += ["bl", "bl3"]
    print(f"{'':10}{'Fragua':>9}{'Rust':>9}{'Rust+comp.':>12}{'Blood':>9}   Rust/Fragua   Blood/Fragua   ruido")
    ratios = {"rs": [], "bl": []}
    for n in names:
        t, out = {k: [] for k in kinds}, {}
        for _ in range(RUNS):
            for k in t:
                a = time.perf_counter()
                out[k] = subprocess.run([exe(n, k)], capture_output=True, check=True).stdout.replace(b"\r", b"")
                t[k].append((time.perf_counter() - a) * 1000)
        same = "" if len(set(out.values())) == 1 else "   ¡SALIDAS DISTINTAS!"
        m = {k: min(v) for k, v in t.items()}
        m["bl"] = min(m["bl"], m["bl3"]) if blood else math.nan
        for k in ratios:
            ratios[k].append(m[k] / m["fra"])
        noise = max(statistics.median(v) / min(v) - 1 for v in t.values()) * 100
        print(f"{n:10}{m['fra']:9.0f}{m['rs']:9.0f}{m['rsc']:12.0f}{m['bl']:9.0f}{ratios['rs'][-1]:13.2f}x{ratios['bl'][-1]:14.2f}x{noise:8.0f} %{same}", flush=True)
    mean = lambda v: math.exp(sum(map(math.log, v)) / len(v))
    print(f"{'media':10}{mean(ratios['rs']):52.2f}x{mean(ratios['bl']):14.2f}x")
