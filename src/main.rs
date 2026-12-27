//! Compilador de Fragua: `fragua run programa.fra`
mod cg;
mod check;
mod discover;
mod front;
mod json;
mod lexer;
mod logic;
mod lsp;
mod own;
mod parser;
mod probe;
mod prove;
mod types;

use front::{Front, Sources};
use json::Json;
use lexer::*;
use parser::*;
use std::path::{Path, PathBuf};
use std::process::{exit, Command};
use std::rc::Rc;
use std::time::Instant;

const RT: &str = include_str!("../rt/rt.c");

const HELP_ES: &str = "\
Fragua 0.4 — lenguaje de programación

  fragua run    programa.fra [argumentos]   compila y ejecuta
  fragua build  programa.fra [-o salida]    crea el ejecutable optimizado
  fragua check  programa.fra                solo busca errores
  fragua test   programa.fra                ejecuta los bloques test
  fragua prove  programa.fra                demuestra lo que prometen las funciones
                                            (--all: y qué funciones no puede parar nada,
                                            o con qué valores se paran)
  fragua new    nombre                      crea un proyecto
  fragua lsp                                servidor para editores (lo arranca el editor)

Opciones: --fast  compila antes, sin optimizar     --time  muestra cuánto tarda cada paso
          --native  exprime este procesador (puede no ir en otros)
          --prove   no comprueba al ejecutar lo que consigue demostrar (tarda más en compilar)
          --ir      escribe también el LLVM IR";
const HELP_EN: &str = "\
Fragua 0.4 — programming language

  fragua run    program.fra [arguments]     compile and run
  fragua build  program.fra [-o output]     build the optimized executable
  fragua check  program.fra                 only look for errors
  fragua test   program.fra                 run test blocks
  fragua prove  program.fra                 prove what functions promise
                                            (--all: also which ones nothing can stop,
                                            or the values that stop them)
  fragua new    name                        create a project
  fragua lsp                                language server (started by the editor)

Options: --fast  compile sooner, without optimizing  --time  show how long each step takes
         --native  use every feature of this CPU (may not run on others)
         --prove   skip run-time checks that it manages to prove (compiling takes longer)
         --ir      also write the LLVM IR";

fn spanish() -> bool {
    let v = ["FRAGUA_LANG", "LC_ALL", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|v| !v.is_empty())).ok_or(());
    match v {
        Ok(v) => v.starts_with("es"),
        Err(_) => {
            #[cfg(windows)]
            unsafe {
                extern "system" {
                    fn GetUserDefaultUILanguage() -> u16;
                }
                GetUserDefaultUILanguage() & 0x3ff == 0x0a
            }
            #[cfg(not(windows))]
            false
        },
    }
}
fn tr<'a>(es: &'a str, en: &'a str) -> &'a str {
    if spanish() { es } else { en }
}
fn fail(msg: String) -> ! {
    eprintln!("fragua: {msg}");
    exit(2)
}

/// Carga el programa y lo comprueba entero, o explica qué está mal y termina.
fn load(path: &Path, stdin: bool) -> Front {
    let typed = stdin.then(|| std::io::read_to_string(std::io::stdin()).unwrap_or_default());
    if typed.is_none() && !path.is_file() {
        fail(format!("{} {}", tr("no puedo leer", "cannot read"), path.display()));
    }
    front::load(path, &|p| typed.clone().filter(|_| p == path).or_else(|| front::disk(p)), false).unwrap_or_else(|(src, e)| {
        report(&src, &e);
        exit(1)
    })
}
fn report(src: &Sources, e: &Error) {
    let (p, msg) = (e.pos, if spanish() { &e.es } else { &e.en });
    eprintln!("error: {msg}");
    if p.line == 0 {
        return;
    }
    let Some(line) = src.texts[p.file as usize].lines().nth(p.line.max(1) as usize - 1) else { return };
    let n = p.line.to_string();
    let pad = " ".repeat(n.len());
    let lead: String = line.chars().take(p.col.max(1) as usize - 1).map(|c| if c == '\t' { '\t' } else { ' ' }).collect();
    eprintln!("{pad}--> {}:{}:{}\n{pad} |\n{n} | {line}\n{pad} | {lead}^\n", src.names[p.file as usize], p.line, p.col);
}
fn check_all(f: &mut Front) {
    let errors = f.check_all();
    if !errors.is_empty() {
        errors.iter().for_each(|e| report(&f.src, e));
        let n = errors.len();
        eprintln!("{n} {}", if n == 1 { "error" } else { tr("errores", "errors") });
        exit(1)
    }
}

fn cache_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").or_else(|| std::env::var_os("XDG_CACHE_HOME")).map(PathBuf::from);
    let home = || std::env::var_os("HOME").map(|h| Path::new(&h).join(".cache"));
    let base = base.or_else(home).unwrap_or_else(std::env::temp_dir);
    let d = base.join("fragua");
    let _ = std::fs::create_dir_all(&d);
    d
}
/// Para nombrar un programa temporal. El número de proceso no basta: el sistema lo reutiliza, y el
/// programa anterior puede seguir ahí un instante después de borrarlo.
fn unique() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() % 1_000_000_000);
    format!("{}-{t}", std::process::id())
}
/// Borra un programa temporal que acaba de terminar, y los que dejaran otras veces.
fn erase(x: &Path) {
    // El sistema puede tenerlo cogido un instante más, sobre todo si lo emula.
    for _ in 0..40 {
        match std::fs::remove_file(x) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(10)),
            _ => break,
        }
    }
    for f in std::fs::read_dir(cache_dir()).into_iter().flatten().flatten() {
        let ours = f.file_name().to_str().is_some_and(|n| ["run-", "test-", "prove-"].iter().any(|p| n.starts_with(p)) || n.ends_with(".ll"));
        let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|t| t.as_secs() > 300);
        if ours && old {
            let _ = std::fs::remove_file(f.path());
        }
    }
}
fn clang() -> String {
    std::env::var("FRAGUA_CLANG").unwrap_or_else(|_| "clang".into())
}
fn missing(err: &str) -> Option<String> {
    for l in err.lines() {
        if let Some((_, n)) = l.split_once("unable to find library -l") {
            return Some(format!("{} «{}»", tr("no encuentro la librería", "cannot find the library"), n.trim()));
        }
        if let Some((_, n)) = l.split_once("undefined symbol: ") {
            return Some(format!("{} «{}»", tr("ninguna de las librerías tiene la función", "no library has the function"), n.trim()));
        }
    }
    None
}
fn run_clang(args: &[&str], clean: Option<&Path>) {
    let r = Command::new(clang()).args(args).output();
    if let Some(p) = clean {
        let _ = std::fs::remove_file(p);
    }
    match r {
        Err(_) => fail(tr("no encuentro clang. Instálalo con: winget install MartinStorsjo.LLVM-MinGW.UCRT",
            "clang not found. Install LLVM 16 or newer, or set FRAGUA_CLANG").into()),
        // Lo que falta casi siempre es de una librería de C mal escrita o sin instalar.
        Ok(o) if !o.status.success() && missing(&String::from_utf8_lossy(&o.stderr)).is_some() => fail(missing(&String::from_utf8_lossy(&o.stderr)).unwrap()),
        Ok(o) if !o.status.success() => fail(format!("{}\n{}", tr("fallo interno al generar el ejecutable:", "internal error generating the executable:"),
            String::from_utf8_lossy(&o.stderr).lines().take(12).collect::<Vec<_>>().join("\n"))),
        _ => {}
    }
}

/// Lo que hay que enlazar para las funciones de C del programa. Los archivos `.c` se compilan aquí.
fn libraries(f: &Front) -> Vec<String> {
    let (mut out, mut dirs) = (vec![], vec![]);
    for d in &f.prog.cx.fns {
        let Some(lib) = d.c.and_then(|c| c.lib) else { continue };
        let from = &f.src.names[d.pos.file as usize];
        let home = Path::new(from).parent().unwrap_or(Path::new("")).to_path_buf();
        let one = if let Some((_, text, win, other)) = front::EXTRA_C.iter().find(|x| x.0 == from) {
            // De la propia biblioteca de Fragua.
            for l in if cfg!(windows) { *win } else { *other } {
                if !out.iter().any(|o| o == l) {
                    out.push(l.to_string());
                }
            }
            let c = cache_dir().join(format!("{}-{lib}", std::process::id()));
            std::fs::write(&c, text).unwrap_or_else(|e| fail(e.to_string()));
            let o = c_file(&c, text.as_bytes());
            let _ = std::fs::remove_file(&c);
            o
        } else if lib.ends_with(".c") {
            let c = home.join(lib);
            if !c.is_file() {
                let n = c.display().to_string().replace('\\', "/");
                report(&f.src, &Error { pos: d.pos, es: format!("no encuentro {n}"), en: format!("cannot find {n}") });
                exit(1)
            }
            let mut all = std::fs::read(&c).unwrap_or_default();
            all.extend(c.to_string_lossy().bytes());
            let near = if home.as_os_str().is_empty() { Path::new(".") } else { &home };
            let mut heads: Vec<_> = std::fs::read_dir(near).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "h")).collect();
            heads.sort();
            all.extend(heads.iter().flat_map(|h| std::fs::read(h).unwrap_or_default()));
            c_file(&c, &all)
        } else {
            // También junto al programa, no solo donde las guarda el sistema.
            let dir = format!("-L{}", if home.as_os_str().is_empty() { ".".into() } else { home.to_string_lossy() });
            if !dirs.contains(&dir) {
                dirs.push(dir);
            }
            format!("-l{lib}")
        };
        if !out.contains(&one) {
            out.push(one);
        }
    }
    dirs.append(&mut out);
    dirs
}
/// Compila un archivo de C y guarda el resultado hasta que cambie `all`: él y los `.h` de al lado.
fn c_file(c: &Path, all: &[u8]) -> String {
    let h = all.iter().copied().chain(clang().bytes()).fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let o = cache_dir().join(format!("c-{h:016x}.o"));
    if !o.exists() {
        let tmp = o.with_extension(format!("{}.tmp.o", std::process::id()));
        let r = Command::new(clang()).args(["-c", "-O2", "-w"]).arg(c).arg("-o").arg(&tmp).output();
        match r {
            Ok(r) if !r.status.success() => fail(format!("{} {}:\n{}", tr("hay errores en", "there are errors in"), c.display(), String::from_utf8_lossy(&r.stderr).trim_end())),
            Err(_) => run_clang(&[], None),
            _ => {}
        }
        if std::fs::rename(&tmp, &o).is_err() && !o.exists() {
            return tmp.to_string_lossy().into_owned();
        }
    }
    o.to_string_lossy().into_owned()
}

/// Compila el soporte una sola vez y lo guarda.
fn runtime(fast: bool, debug: bool, threads: bool) -> PathBuf {
    let h = RT.bytes().chain(clang().bytes()).fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    let o = cache_dir().join(format!("rt-{h:016x}-{}{}.o", if debug { "debug" } else if fast { "fast" } else { "bc" }, if threads { "-par" } else { "" }));
    if !o.exists() {
        // Nombres propios de este proceso: puede haber otro haciendo lo mismo.
        let c = o.with_extension(format!("{}.c", std::process::id()));
        let tmp = o.with_extension(format!("{}.tmp.o", std::process::id()));
        std::fs::write(&c, RT).unwrap_or_else(|e| fail(e.to_string()));
        let mut a = vec!["-c", "-O3", "-w"];
        if threads {
            a.push("-DFRAGUA_THREADS");
        }
        if debug {
            // Y cualquier cuenta que C no defina corta el programa.
            a.extend(["-DFRAGUA_DEBUG", "-fsanitize=undefined", "-fsanitize-trap=undefined"]);
        } else if !fast {
            a.push("-emit-llvm");
        }
        let (cs, ts) = (c.to_string_lossy().to_string(), tmp.to_string_lossy().to_string());
        a.extend([cs.as_str(), "-o", ts.as_str()]);
        run_clang(&a, Some(&c));
        if std::fs::rename(&tmp, &o).is_err() && !o.exists() {
            return tmp;
        }
        let _ = std::fs::remove_file(&tmp);
    }
    o
}

struct Opts {
    /// Se crea el programa final, no uno para ejecutarlo ya.
    app: bool,
    fast: bool,
    time: bool,
    ir: bool,
    /// Aprovecha todo el procesador de este equipo; el ejecutable puede no valer en otros.
    native: bool,
    /// Vigila la memoria (para probar el propio compilador).
    debug: bool,
    /// Para los editores: resultado en JSON, y el programa por la entrada estándar.
    json: bool,
    stdin: bool,
    /// `prove`: mira todas las funciones, prometan algo o no.
    all: bool,
    /// Lo demostrado no se comprueba al ejecutar.
    lean: bool,
}

enum What {
    Main,
    Tests,
    /// Buscadores de fallos ya preparados, y funciones cuyas promesas no hace falta mirar.
    Probes(Vec<usize>, std::collections::HashSet<usize>),
}
/// Prepara el buscador de fallos de una función.
fn driver(f: &mut Front, fid: usize) -> Option<usize> {
    let src = &mut f.src;
    probe::driver(&mut f.prog.cx, &mut |text| src.add("std/probe", text), fid)
}

/// Compila el programa de un archivo.
fn compile(p: &Path, out: &Path, o: &Opts, t0: Instant) {
    let mut f = load(p, false);
    check_all(&mut f);
    // Lo que se descubre de los struct solo sirve aquí para quitar comprobaciones.
    if o.lean {
        if let Some((g, known, _)) = discover::discover(&f, p, &front::disk) {
            if build(g, known, out, What::Main, o, t0).is_some() {
                return;
            }
        }
    }
    build(f, prove::Known::default(), out, What::Main, o, t0);
}
/// Crea el ejecutable. None si se ha dado algo por supuesto que al final no estaba demostrado.
fn build(mut f: Front, mut known: prove::Known, out: &Path, what: What, o: &Opts, t0: Instant) -> Option<Vec<(Name, bool)>> {
    let t1 = Instant::now();
    let mut names = vec![];
    let (mut entries, mut main_result) = (vec![], false);
    let mut proved = std::collections::HashSet::new();
    if let What::Probes(v, p) = what {
        (entries, proved) = (v, p);
    } else if let What::Tests = what {
        for fid in f.first_user_fn..f.prog.cx.fns.len() {
            let d = f.prog.cx.fns[fid].clone();
            if d.is_test {
                names.push((d.name, !d.params.is_empty()));
                entries.push(if d.params.is_empty() {
                    f.prog.cx.inst(fid, vec![])
                } else {
                    driver(&mut f, fid).unwrap_or_else(|| {
                        report(&f.src, &Error {
                            pos: d.pos,
                            es: "no sé inventar valores para esta prueba: usa números, bool, char, texto, listas, Option, tuplas o struct".into(),
                            en: "cannot make up values for this test: use numbers, bool, char, text, lists, Option, tuples or structs".into(),
                        });
                        exit(1)
                    })
                });
            }
        }
        if entries.is_empty() {
            fail(tr("este programa no tiene bloques test", "this program has no test blocks").into());
        }
    } else {
        let Some(m) = f.prog.cx.free_fn("main", false) else {
            fail(tr("falta la función main: fn main() {{ ... }}", "missing main function: fn main() {{ ... }}").replace("{{", "{").replace("}}", "}"));
        };
        let d = f.prog.cx.fns[m].clone();
        if !d.params.is_empty() {
            report(&f.src, &Error { pos: d.pos, es: "main no recibe nada: usa args()".into(), en: "main takes no parameters: use args()".into() });
            exit(1)
        }
        let unit = matches!(&d.ret, TypeE::Tuple(v) if v.is_empty());
        let mut e = f.prog.cx.inst(m, vec![]);
        if !unit {
            // fn main() -> Result<(), E>: se envuelve para mostrar el error.
            let text = "fn __start() -> int { __main_result(main()) }";
            let id = f.src.add("std/start.fra", text.into());
            let md = parse(text, id, true).ok().unwrap();
            f.prog.cx.add_module(Module { fns: md.fns.into_iter().map(|d| Rc::new(Rc::try_unwrap(d).ok().unwrap())).collect(), ..Module::default() }).ok();
            e = f.prog.cx.inst(f.prog.cx.fns.len() - 1, vec![]);
            main_result = true;
        }
        entries.push(e);
        // Lo demostrado no se vuelve a comprobar al ejecutar.
        for fid in prove::promises(&mut f.prog, f.first_user_fn) {
            let id = f.prog.cx.inst(fid, vec![]);
            if prove::verify(&mut f.prog, &mut known, id).keeps() {
                proved.insert(id);
            }
        }
    }
    let libs = libraries(&f);
    let src = f.src;
    let mut cg = cg::Cg::new(f.prog, src.names.clone());
    cg.proved = proved;
    cg.lean = o.lean;
    cg.known = known;
    let ir = cg.program(&entries, main_result).unwrap_or_else(|e| {
        report(&src, &e);
        exit(1)
    });
    if cg.loose {
        return None;
    }
    let t2 = Instant::now();
    let rt = runtime(o.fast, o.debug, ir.contains("@rt_par("));
    let ll = if o.ir { out.with_extension("ll") } else { cache_dir().join(format!("{}.ll", std::process::id())) };
    std::fs::write(&ll, ir).unwrap_or_else(|e| fail(e.to_string()));
    let (l, r, x) = (ll.to_string_lossy().to_string(), rt.to_string_lossy().to_string(), out.to_string_lossy().to_string());
    let mut a = vec![l.as_str(), "-o", x.as_str(), "-w", "-fuse-ld=lld", "-Wl,-s"];
    if o.fast || o.debug {
        a.extend([r.as_str(), if o.fast { "-O0" } else { "-O2" }]);
    } else {
        // El soporte entra en el mismo módulo: así LLVM puede integrarlo en el programa.
        a.extend(["-O3", "-Xclang", "-mlink-builtin-bitcode", "-Xclang", r.as_str()]);
    }
    if o.native {
        a.push(if cfg!(target_arch = "x86_64") { "-march=native" } else { "-mcpu=native" });
    }
    if cfg!(windows) {
        a.push("-Wl,--stack,268435456");
    } else {
        a.extend(["-lm", "-pthread"]);
    }
    a.extend(libs.iter().map(|l| l.as_str()));
    // Un programa con ventana no abre además una consola.
    if cfg!(windows) && o.app && libs.iter().any(|l| l == "-luser32") {
        a.push("-mwindows");
    }
    run_clang(&a, (!o.ir).then_some(ll.as_path()));
    if o.time {
        let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
        eprintln!("{} {:.1} ms · {} {:.1} ms · LLVM {:.0} ms", tr("comprobar", "check"), ms(t0, t1), tr("generar", "generate"), ms(t1, t2), ms(t2, Instant::now()));
    }
    Some(names)
}
/// Lo que se ha descubierto que cumple siempre cada struct.
fn show_guesses(p: &mut own::Program, known: &mut prove::Known, found: &[discover::Guess]) {
    for (n, laws) in found {
        let v: Vec<&str> = prove::needed(p, known, n).into_iter().filter_map(|i| laws.get(i)).map(|l| l.as_str()).collect();
        if !v.is_empty() {
            println!("  {}  {n}: {}", tr("siempre cumple", "always holds  "), v.join(" · "));
        }
    }
}

/// Demuestra lo que puede y busca fallos en el resto. True si algo es falso.
/// Reparte `n` trabajos entre unos pocos hilos.
fn spread<T: Send>(n: usize, work: impl Fn(usize) -> T + Sync) -> Vec<T> {
    let (next, got) = (std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new((0..n).map(|_| None).collect::<Vec<_>>()));
    std::thread::scope(|s| {
        for _ in 0..n.min(4) {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= n {
                    break;
                }
                let r = work(i);
                got.lock().unwrap()[i] = Some(r);
            });
        }
    });
    got.into_inner().unwrap().into_iter().flatten().collect()
}
/// Dice de cada función si algo puede pararla (un desbordamiento, un índice malo, un `panic`…) o
/// enseña con qué valores se para. Devuelve si alguna afirmación ha resultado falsa.
fn nothing_stops(mut f: Front, path: &Path, x: &Path, o: &Opts, t0: Instant) -> bool {
    use probe::Found::*;
    // Para probar el propio demostrador: busca fallos también en lo que dice que no se para.
    let doubt = std::env::var("FRAGUA_DUDA").ok();
    // Primero, para cualquier valor. Si con eso no basta, para los que puede crear este programa.
    let mut known = prove::Known::default();
    let mut always = std::collections::HashMap::new();
    let all = prove::everything(&f.prog, f.first_user_fn);
    for fid in &all {
        let id = f.prog.cx.inst(*fid, vec![]);
        let v = prove::verify(&mut f.prog, &mut known, id);
        if v.never_stops() {
            always.insert(f.prog.cx.fns[*fid].pos, v);
        }
    }
    let mut laws = vec![];
    if always.len() < all.len() && !o.stdin {
        if let Some(d) = discover::discover(&f, path, &front::disk) {
            (f, known, laws) = d;
            show_guesses(&mut f.prog, &mut known, &laws);
        }
    }
    let (mut items, mut drivers, mut once) = (vec![], vec![], vec![]);
    let mut kept = std::collections::HashSet::new();
    for fid in prove::everything(&f.prog, f.first_user_fn) {
        let d = f.prog.cx.fns[fid].clone();
        // Con un nombre, solo esa función.
        if doubt.as_ref().is_some_and(|n| n != "1" && n != d.name) {
            continue;
        }
        let id = f.prog.cx.inst(fid, vec![]);
        let whole = always.get(&d.pos).cloned();
        let here = whole.is_none();
        let v = whole.unwrap_or_else(|| prove::verify(&mut f.prog, &mut known, id));
        let mut slot = None;
        // Al buscar mentiras, lo prometido se comprueba aunque esté demostrado.
        if v.keeps() && doubt.is_none() {
            kept.insert(id);
        }
        if !v.never_stops() || doubt.is_some() {
            let src = &mut f.src;
            let same = probe::same_always(&mut f.prog, id);
            let p = if same {
                probe::whole(&mut f.prog.cx, &mut |t| src.add("std/probe", t), fid)
            } else if probe::has_effects(&mut f.prog, id) || d.params.is_empty() {
                None
            } else {
                driver(&mut f, fid)
            };
            if let Some(p) = p.filter(|p| f.prog.ensure(*p).is_ok()) {
                slot = Some(drivers.len());
                drivers.push(p);
                once.push(same);
            }
        }
        // Lo que un struct cumple siempre se enseña con su nombre: «Hora.requires».
        items.push((if d.name == parser::LAW { f.prog.cx.fn_name(id) } else { d.name.to_string() }, v, slot, here));
    }
    let std_open = std::env::var_os("FRAGUA_BIBLIOTECA").map(|_| {
        // Para quien trabaja en Fragua: qué falta por demostrar en la biblioteca que se usa.
        let (mut seen, mut out) = (Default::default(), vec![]);
        for fid in prove::everything(&f.prog, f.first_user_fn) {
            let id = f.prog.cx.inst(fid, vec![]);
            prove::weak(&mut f.prog, &mut known, id, &mut seen, &mut out);
        }
        out.retain(|(id, _)| f.prog.cx.fns[f.prog.cx.insts[*id].fid].is_std);
        let at = |v: &prove::Verdict| v.open.iter().map(|o| format!("{:?} {}:{}", o.0, f.src.names[o.1.file as usize], o.1.line)).collect::<Vec<_>>().join(", ");
        out.iter().map(|(id, v)| format!("  std {} {} {}", f.prog.cx.fn_name(*id), v.gave_up.unwrap_or(""), at(v))).collect::<Vec<_>>()
    });
    let found = if drivers.is_empty() {
        vec![]
    } else {
        let n = drivers.len();
        build(f, known, x, What::Probes(drivers, kept), o, t0);
        spread(n, |i| if once[i] { probe::run_whole(x, i) } else { probe::search(x, i, false) })
    };
    let (mut free, mut broken, mut asked, mut proved, mut shown, mut lies) = (0, 0, 0, 0, 0, 0);
    let n = items.len();
    for (name, v, slot, here) in items {
        let mut r = slot.and_then(|i| found[i].as_ref());
        // Quedarse sin pila no cuenta, ni a favor ni en contra; pero viene bien saberlo.
        let mut deep = None;
        if let Some(Broken { values, why, at, .. }) = r {
            if at.is_empty() && matches!(&**why, "demasiadas llamadas anidadas: se ha acabado la pila" | "too many nested calls: stack overflow") {
                deep = Some(values);
                r = None;
            }
        }
        let whole = matches!(r, Some(Nothing(_))) && slot.is_some_and(|i| once[i]);
        let mut open: Vec<Pos> = v.open.iter().map(|o| o.1).collect();
        asked += v.asked.len();
        if v.never_stops() && matches!(r, Some(Broken { .. })) {
            lies += 1;
            println!("  MENTIRA  {}", name);
        }
        if v.never_stops() || whole {
            free += 1;
            proved += v.asked.len();
            let mut how = String::new();
            if !v.never_stops() {
                how += tr("  (ejecutada entera: siempre hace lo mismo)", "  (run in full: it always does the same)");
            } else {
                how = trusting(&v);
                if here && !laws.is_empty() {
                    how += tr("  (con lo que crea este programa)", "  (with what this program creates)");
                }
            }
            println!("  {}  {}{how}", tr("nada la para  ", "cannot stop "), name);
            continue;
        }
        proved += v.asked.len() - open.len();
        if let Some(Broken { values, why, at, .. }) = r {
            broken += 1;
            println!("  {}  {}", tr("se para       ", "stops       "), name);
            let with = if values.is_empty() { String::new() } else { format!("{} {values}: ", tr("con", "with")) };
            println!("                    {with}{why}");
            if !at.is_empty() {
                println!("                    {} {at}", tr("en", "at"));
            }
            let same = |p: &Pos| at.ends_with(&format!(":{}:{}", p.line, p.col));
            if open.iter().any(same) {
                shown += 1;
                open.retain(|p| !same(p));
            }
        } else {
            println!("  {}  {}", tr("podría pararse", "could stop  "), name);
            if let Some(v) = deep {
                println!("                    {} {v} {}", tr("con", "with"), tr("se acaba la pila: demasiadas llamadas anidadas", "the stack runs out: too many nested calls"));
            }
            if let Some(w) = v.gave_up {
                println!("                    {w}");
            }
            if let Some(f) = &v.blame {
                println!("                    {} «{f}»", tr("ejecuta algo que podría pararse:", "it runs something that could stop:"));
            }
        }
        let mut lines: Vec<u32> = open.iter().map(|p| p.line).collect();
        lines.sort_unstable();
        lines.dedup();
        if !lines.is_empty() {
            let l: Vec<String> = lines.iter().map(u32::to_string).collect();
            println!("                    {} {}", tr("sin demostrar en la línea", "not proved at line"), l.join(", "));
        }
    }
    std_open.iter().flatten().for_each(|l| println!("{l}"));
    println!(
        "{} {free} {} {n}, {} {broken} · {} {proved} {} {asked}, {} {shown} ({:.0} ms)",
        tr("funciones que nada para:", "functions nothing can stop:"),
        tr("de", "of"),
        tr("con un ejemplo que las para:", "with an example that stops them:"),
        tr("comprobaciones demostradas:", "checks proved:"),
        tr("de", "of"),
        tr("con ejemplo:", "with an example:"),
        t0.elapsed().as_secs_f64() * 1000.0
    );
    lies > 0
}

/// De qué funciones de C se fía una demostración.
fn trusting(v: &prove::Verdict) -> String {
    let c: Vec<_> = v.trust.iter().copied().collect();
    if c.is_empty() { String::new() } else { format!("  ({} {})", tr("si C cumple:", "if C behaves:"), c.join(", ")) }
}
fn prove_all(mut f: Front, x: &Path, o: &Opts, t0: Instant) -> bool {
    use probe::Found::*;
    let fids = prove::subjects(&mut f.prog, f.first_user_fn);
    if fids.is_empty() {
        fail(tr("no hay nada que demostrar: escribe «ensures» en una función o pon parámetros a un test", "nothing to prove: write `ensures` on a function or give parameters to a test").into());
    }
    let (mut known, mut items, mut drivers) = (prove::Known::default(), vec![], vec![]);
    let (mut proved, mut broken) = (std::collections::HashSet::new(), vec![]);
    for fid in fids {
        let d = f.prog.cx.fns[fid].clone();
        let id = f.prog.cx.inst(fid, vec![]);
        let v = prove::verify(&mut f.prog, &mut known, id);
        // Una prueba que se para es una prueba que falla.
        let sure = v.keeps() && (!d.is_test || v.never_stops());
        // Lo que no es seguro del todo se prueba además con miles de valores.
        let safe = v.keeps() && v.never_stops();
        let risky = !safe && probe::has_effects(&mut f.prog, id);
        let probe = if safe || risky { None } else { driver(&mut f, fid) };
        let slot = probe.map(|p| {
            broken.push(!d.is_test && !v.keeps());
            drivers.push(p);
            drivers.len() - 1
        });
        // Al probar el propio compilador se comprueba también lo demostrado.
        if v.keeps() && !o.debug {
            proved.insert(id);
        }
        items.push((d, sure, v, slot, risky));
    }
    let found: Vec<_> = if drivers.is_empty() {
        vec![]
    } else {
        let n = drivers.len();
        build(f, known, x, What::Probes(drivers, proved), o, t0);
        spread(n, |i| probe::search(x, i, broken[i]))
    };
    if o.json {
        // Para los editores: una ficha por promesa.
        let mut out = vec![];
        for (d, sure, v, slot, risky) in &items {
            let f = slot.and_then(|i| found[i].as_ref());
            let is_false = matches!(f, Some(Broken { ensures, .. }) if d.is_test || *ensures);
            let mut j = vec![("line".to_string(), Json::from(d.pos.line as usize)), ("name".to_string(), d.name.into())];
            let summary = match f {
                Some(Broken { values, why, .. }) => {
                    j.push(("broken".into(), format!("{values}: {why}").into()));
                    j.push(("false".into(), is_false.into()));
                    format!("{} {values}", if is_false { tr("✗ falla con", "✗ fails with") } else { tr("se para con", "stops with") })
                }
                Some(Nothing(n)) if *sure => format!("{} · {n} {}", tr("✓ demostrado", "✓ proved"), tr("casos sin pararse", "cases without stopping")),
                Some(Nothing(n)) => format!("{} · {n} {}", tr("? sin demostrar", "? not proved"), tr("casos sin fallos", "cases without a failure")),
                None if *risky => tr("escribe en el disco o llama a C: no la pruebo", "it writes to disk or calls C: not tried").into(),
                None if *sure => format!("{}{}", tr("✓ demostrado", "✓ proved"), trusting(v)),
                None => v.gave_up.unwrap_or(tr("? sin demostrar", "? not proved")).into(),
            };
            j.push(("summary".into(), summary.into()));
            out.push(Json::Obj(j));
        }
        println!("{}", Json::List(out));
        return false;
    }
    let (mut good, mut bad, mut open) = (0, 0, 0);
    for (d, sure, v, slot, risky) in &items {
        let f = slot.and_then(|i| found[i].as_ref());
        let false_ = matches!(f, Some(Broken { ensures, .. }) if d.is_test || *ensures);
        let head = if false_ {
            bad += 1;
            tr("FALSO      ", "FALSE   ")
        } else if *sure {
            good += 1;
            tr("demostrado ", "proved  ")
        } else {
            open += 1;
            tr("sin cerrar ", "open    ")
        };
        println!("  {head}  {}{}", d.name, if *sure { trusting(v) } else { String::new() });
        for l in &v.found {
            println!("                 {l}");
        }
        if let Some(Broken { values, why, at, .. }) = f {
            let k = if false_ { tr("falla", "fails") } else { tr("se para", "stops") };
            let with = if values.is_empty() { String::new() } else { format!(" {} {values}", tr("con", "with")) };
            println!("                 {k}{with}: {why}");
            if !at.is_empty() {
                println!("                 {} {at}", tr("en", "at"));
            }
        }
        if !false_ && !sure {
            let why = v.gave_up.unwrap_or(tr("no he encontrado la demostración", "no proof found"));
            let lines: Vec<String> = v.open.iter().map(|o| o.1.line.to_string()).collect();
            println!("                 {why}{}", if lines.is_empty() { String::new() } else { format!(" ({} {})", tr("línea", "line"), lines.join(", ")) });
            if *risky {
                println!("                 {}", tr("escribe en el disco o llama a C: no la pruebo con valores inventados", "it writes to disk or calls C: not tried with made-up values"));
            }
            if let Some(Nothing(n)) = f {
                println!("                 {n} {}", tr("casos probados sin ningún fallo", "cases tried without a failure"));
            }
        }
    }
    println!("{good} {} · {bad} {} · {open} {} ({:.0} ms)", tr("demostrado", "proved"), tr("falso", "false"), tr("sin cerrar", "open"), t0.elapsed().as_secs_f64() * 1000.0);
    bad > 0
}

fn main() {
    // La comprobación es recursiva: se le da una pila amplia.
    let t = std::thread::Builder::new().stack_size(512 << 20).spawn(real_main).unwrap();
    let _ = t.join();
}

fn real_main() {
    let t0 = Instant::now();
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut o = Opts { app: false, fast: false, time: false, ir: false, native: false, debug: false, json: false, stdin: false, all: false, lean: false };
    let help = || println!("{}", tr(HELP_ES, HELP_EN));
    if args.is_empty() {
        return help();
    }
    let cmd = args.remove(0);
    // Las opciones van antes que el programa; lo de después es para él.
    let mut out = None;
    let mut file = None;
    let mut rest = vec![];
    let mut it = args.into_iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            _ if file.is_some() && cmd == "run" => rest.push(a),
            "--fast" => o.fast = true,
            "--time" => o.time = true,
            "--ir" => o.ir = true,
            "--native" => o.native = true,
            "--debug-memory" => o.debug = true,
            "--json" => o.json = true,
            "--stdin" => o.stdin = true,
            "--all" => o.all = true,
            "--prove" => o.lean = true,
            "-o" => out = it.next().map(PathBuf::from),
            _ => file = Some(PathBuf::from(a)),
        }
    }
    // Sin archivo, o con una carpeta, su `main.fra`.
    let need = |f: Option<PathBuf>| {
        let main = f.as_deref().unwrap_or(Path::new("")).join("main.fra");
        match f {
            Some(f) if !f.is_dir() => f,
            _ if main.is_file() => main,
            Some(f) => fail(format!("{} {}", tr("no hay ningún main.fra en", "there is no main.fra in"), f.display())),
            None => fail(tr("falta el archivo .fra (o un main.fra en esta carpeta)", "missing .fra file (or a main.fra in this folder)").into()),
        }
    };
    let ext = std::env::consts::EXE_SUFFIX;
    match cmd.as_str() {
        "check" => {
            let mut f = load(&need(file), false);
            check_all(&mut f);
            println!("{} ({:.1} ms)", tr("todo correcto", "no errors"), t0.elapsed().as_secs_f64() * 1000.0);
        }
        "build" => {
            o.app = true;
            let p = need(file);
            let x = out.unwrap_or_else(|| PathBuf::from(format!("{}{ext}", p.file_stem().unwrap().to_string_lossy())));
            compile(&p, &x, &o, t0);
        }
        "run" => {
            let p = need(file);
            let x = cache_dir().join(format!("run-{}{ext}", unique()));
            compile(&p, &x, &o, t0);
            let s = Command::new(&x).args(rest).status();
            erase(&x);
            exit(s.ok().and_then(|s| s.code()).unwrap_or(1));
        }
        "test" => {
            let p = need(file);
            let x = cache_dir().join(format!("test-{}{ext}", unique()));
            let mut f = load(&p, false);
            check_all(&mut f);
            let names = build(f, prove::Known::default(), &x, What::Tests, &o, t0).unwrap();
            let mut bad = 0;
            for (i, (n, law)) in names.iter().enumerate() {
                if *law {
                    match probe::search(&x, i, false) {
                        Some(probe::Found::Nothing(k)) => println!("  {}  {n} ({k} {})", tr("bien", "ok  "), tr("casos", "cases")),
                        Some(probe::Found::Broken { values, why, at, .. }) => {
                            bad += 1;
                            println!("  {}  {n}\n        {} {values}", tr("MAL ", "FAIL"), tr("falla con", "fails with"));
                            println!("        error: {why}\n          {} {at}", tr("en", "at"));
                        }
                        None => fail(x.display().to_string()),
                    }
                    continue;
                }
                let r = Command::new(&x).arg(i.to_string()).output().unwrap_or_else(|e| fail(e.to_string()));
                if r.status.success() {
                    println!("  {}  {n}", tr("bien", "ok  "));
                } else {
                    bad += 1;
                    println!("  {}  {n}", tr("MAL ", "FAIL"));
                    for l in String::from_utf8_lossy(&r.stdout).lines().chain(String::from_utf8_lossy(&r.stderr).lines()) {
                        println!("        {l}");
                    }
                }
            }
            erase(&x);
            println!("{} {} {}", names.len() - bad, tr("de", "of"), names.len());
            exit((bad > 0) as i32);
        }
        "prove" => {
            let p = need(file);
            let mut f = load(&p, o.stdin);
            check_all(&mut f);
            let x = cache_dir().join(format!("prove-{}{ext}", unique()));
            if o.all {
                let lies = nothing_stops(f, &p, &x, &o, t0);
                erase(&x);
                exit(lies as i32)
            }
            let bad = prove_all(f, &x, &o, t0);
            erase(&x);
            exit(bad as i32)
        }
        "new" => {
            let d = file.unwrap_or_else(|| fail(tr("falta el nombre: fragua new mi-programa", "missing name: fragua new my-program").into()));
            if d.exists() {
                fail(format!("{} {}", d.display(), tr("ya existe", "already exists")));
            }
            let hello = "fn greet(name: str) -> String {\n    \"Hola, {name}\"\n}\n\nfn main() {\n    print(greet(\"Fragua\"))\n}\n\ntest \"greet\" {\n    assert(greet(\"Ana\") == \"Hola, Ana\")\n}\n";
            std::fs::create_dir_all(&d).and_then(|_| std::fs::write(d.join("main.fra"), hello)).unwrap_or_else(|e| fail(e.to_string()));
            let d = d.display().to_string();
            println!("fragua run {}", if d.contains(' ') { format!("\"{d}\"") } else { d });
        }
        "lsp" => lsp::serve(),
        "help" | "--help" | "-h" => help(),
        "version" | "--version" => println!("fragua {}", env!("CARGO_PKG_VERSION")),
        "" => {
            help();
            exit(2)
        }
        // `fragua programa.fra` se entiende como lo que es.
        c if c.ends_with(".fra") => fail(format!("{} fragua run {c}", tr("¿querías decir?:", "did you mean:"))),
        c => fail(format!("{} «{c}». {}", tr("no conozco la orden", "unknown command"), tr("Las que hay: fragua help", "See: fragua help"))),
    }
}
