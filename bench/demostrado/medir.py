"""Lo que se gana con `--prove`: el mismo programa comprobándolo todo y sin comprobar lo demostrado.

    python bench/demostrado/medir.py

Compara también con Rust, sin comprobar las sumas (como suele compilarse) y comprobándolas. Las cuatro
versiones tienen que dar la misma salida. Se ejecutan por turnos y cuenta la mejor de cada una."""
import os, subprocess, tempfile, time

here = os.path.dirname(os.path.abspath(__file__))
fra = os.environ.get("FRAGUA") or os.path.join(here, "..", "..", "target", "release", "fragua" + (".exe" if os.name == "nt" else ""))
rustc = ["rustc", "--edition", "2021", "-Awarnings", "-Copt-level=3", "-Ctarget-cpu=native", "-Ccodegen-units=1", "-Cpanic=abort"]

with tempfile.TemporaryDirectory() as d:
    print(f"{'milisegundos':14}{'Fragua':>9}{'--prove':>9}{'Rust':>9}{'Rust+comp.':>12}   gana con --prove")
    for n in ["dot", "blur"]:
        src, exe = os.path.join(here, n), lambda k: os.path.join(d, f"{n}-{k}.exe")
        subprocess.run([fra, "build", "--native", src + ".fra", "-o", exe("fra")], check=True)
        subprocess.run([fra, "build", "--native", "--prove", src + ".fra", "-o", exe("prove")], check=True)
        subprocess.run(rustc + [src + ".rs", "-o", exe("rs")], check=True)
        subprocess.run(rustc + ["-Coverflow-checks=on", src + ".rs", "-o", exe("rsc")], check=True)
        t, out = {k: [] for k in ["fra", "prove", "rs", "rsc"]}, set()
        for _ in range(int(os.environ.get("VECES", 7))):
            for k in t:
                a = time.perf_counter()
                out.add(subprocess.run([exe(k)], capture_output=True, check=True).stdout.replace(b"\r", b""))
                t[k].append((time.perf_counter() - a) * 1000)
        m = {k: min(v) for k, v in t.items()}
        print(f"{n:14}{m['fra']:9.0f}{m['prove']:9.0f}{m['rs']:9.0f}{m['rsc']:12.0f}{m['fra'] / m['prove']:12.1f} veces{'' if len(out) == 1 else '   ¡SALIDAS DISTINTAS!'}", flush=True)
