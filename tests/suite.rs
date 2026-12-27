//! Ejecuta en paralelo pruebas/bien (sus bloques test deben pasar) y pruebas/mal
//! (deben rechazarse; la primera línea dice qué: «// error: ...» o «// falla: ...»).
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Mutex;

/// Carpeta temporal que se borra sola, también si la prueba falla.
struct Tmp(PathBuf);
impl Tmp {
    fn new(n: &str) -> Tmp {
        let d = std::env::temp_dir().join(format!("fragua-{n}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn files(d: &str) -> Vec<PathBuf> {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pruebas").join(d);
    let mut v: Vec<_> = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "fra")).collect();
    v.sort();
    v
}
fn fragua(args: &[&str]) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_fragua")).args(args).env("FRAGUA_LANG", "es").env("FRAGUA_GUARD", "1").output().unwrap();
    (o.status.success(), String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr))
}
fn parallel(files: Vec<PathBuf>, f: impl Fn(&str) -> Result<(), String> + Sync) {
    let (next, bad) = (AtomicUsize::new(0), Mutex::new(vec![]));
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get().div_ceil(2)) {
            s.spawn(|| {
                while let Some(p) = files.get(next.fetch_add(1, Relaxed)) {
                    if let Err(e) = f(p.to_str().unwrap()) {
                        bad.lock().unwrap().push(format!("== {}\n{e}", p.file_name().unwrap().to_string_lossy()));
                    }
                }
            });
        }
    });
    let bad = bad.into_inner().unwrap();
    assert!(bad.is_empty(), "\n{}", bad.join("\n"));
}

#[test]
fn bien() {
    // Una primera pasada deja compilado el soporte y evita que todas lo hagan a la vez.
    parallel(files("bien"), |p| match fragua(&["test", p]) {
        (true, _) => Ok(()),
        (false, o) => Err(o),
    });
}

/// Lo mismo vigilando cada bloque de memoria: ni fugas, ni dobles liberaciones, ni tocar lo que ya no
/// es suyo (FRAGUA_GUARD).
#[test]
fn bien_sin_fugas() {
    parallel(files("bien"), |p| match fragua(&["test", "--debug-memory", p]) {
        (true, _) => Ok(()),
        (false, o) => Err(o),
    });
}

/// El demostrador: lo cierto (`si_`) queda demostrado y lo falso (`no_`), jamás. Con
/// --debug-memory se comprueba además con miles de valores lo que dice haber demostrado.
#[test]
fn demostrar() {
    parallel(files("demostrar"), |p| {
        let (_, o) = fragua(&["prove", "--debug-memory", p]);
        let wrong: Vec<&str> = o.lines().filter(|l| l.contains("  si_") && !l.contains("demostrado ") || l.contains("  no_") && l.contains("demostrado ")).collect();
        let seen = o.lines().filter(|l| l.contains("  si_") || l.contains("  no_")).count();
        if wrong.is_empty() && seen > 20 { Ok(()) } else { Err(if wrong.is_empty() { o } else { wrong.join("\n") }) }
    });
}

/// Los ejemplos de la guía: los normales valen y los marcados «error» se rechazan.
#[test]
fn guia() {
    let text = ["guia", "metodo"].map(|n| std::fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("docs/{n}.md"))).unwrap()).concat().replace('\r', "");
    let tmp = Tmp::new("guia");
    let d = tmp.0.clone();
    let mut v = vec![];
    for (kind, mark) in [("test", "```fragua\n"), ("error", "```error\n")] {
        for (i, b) in text.split(mark).skip(1).enumerate() {
            let p = d.join(format!("{kind}{i}.fra"));
            std::fs::write(&p, b.split("\n```").next().unwrap()).unwrap();
            v.push(p);
        }
    }
    assert!(v.len() >= 7);
    parallel(v, |p| {
        let bad = p.contains("error");
        let has = std::fs::read_to_string(p).unwrap().contains("\ntest \"");
        let (ok, o) = fragua(&[if has { "test" } else { "check" }, p]);
        if ok != bad { Ok(()) } else { Err(o) }
    });
}

/// Los ejemplos compilan y sus bloques test pasan.
#[test]
fn ejemplos() {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("ejemplos");
    let v = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "fra")).collect();
    parallel(v, |p| {
        let has = std::fs::read_to_string(p).unwrap().contains("\ntest \"");
        match fragua(&[if has { "test" } else { "check" }, p]) {
            (true, _) => Ok(()),
            (false, o) => Err(o),
        }
    });
}

#[test]
fn mal() {
    parallel(files("mal"), |p| {
        let first = std::fs::read_to_string(p).unwrap().lines().next().unwrap().to_string();
        let (cmd, want) = match (first.strip_prefix("// error: "), first.strip_prefix("// falla: ")) {
            (Some(w), _) => ("check", w),
            (_, Some(w)) => ("run", w),
            _ => return Err("falta la primera línea".into()),
        };
        let (ok, out) = fragua(&[cmd, p]);
        if ok {
            return Err(format!("debía rechazarse con «{want}»"));
        }
        if !out.contains(want) { Err(format!("esperaba «{want}» y salió:\n{out}")) } else { Ok(()) }
    });
}

/// Con `--prove` no se comprueba lo demostrado: todo tiene que dar lo mismo, y lo que debe pararse
/// se tiene que seguir parando igual. Se vigila la memoria: aquí ya no la protege cada posición.
#[test]
fn sin_comprobar_lo_demostrado() {
    let mut v = files("bien");
    let first = |p: &PathBuf| std::fs::read_to_string(p).unwrap().lines().next().unwrap().to_string();
    v.extend(files("mal").into_iter().filter(|p| first(p).starts_with("// falla: ")));
    parallel(v, |p| {
        let want = first(&p.into());
        let Some(want) = want.strip_prefix("// falla: ") else {
            return match fragua(&["test", "--prove", "--debug-memory", p]) {
                (true, _) => Ok(()),
                (false, o) => Err(o),
            };
        };
        let (ok, out) = fragua(&["run", "--prove", p]);
        if !ok && out.contains(want) { Ok(()) } else { Err(format!("esperaba «{want}» y salió:\n{out}")) }
    });
}

/// Los comandos de verdad, tal como los usaría alguien.
#[test]
fn comandos() {
    let tmp = Tmp::new("suite");
    let d = tmp.0.clone();
    let at = |args: &[&str], lang: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_fragua")).args(args).current_dir(&d).env("FRAGUA_LANG", lang).output().unwrap();
        (o.status.code(), String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr))
    };
    assert_eq!(at(&["new", "demo"], "es").0, Some(0));
    let r = at(&["run", "--fast", "demo/main.fra"], "es");
    assert_eq!(r.0, Some(0), "{}", r.1);
    std::fs::write(d.join("a.fra"), "fn main() -> Result<(), String> {\n    let a = args()\n    if a.len() < 1 { return Err(\"faltan datos\") }\n    print(\"{a[0]} {a.len()}\")\n    if a.len() == 3 { exit(9) }\n    Ok(())\n}\n").unwrap();
    assert_eq!(at(&["build", "a.fra", "-o", "a.exe"], "es").0, Some(0));
    let run = |a: &[&str]| {
        let o = Command::new(d.join("a.exe")).args(a).output().unwrap();
        (o.status.code(), String::from_utf8_lossy(&o.stdout).to_string())
    };
    assert_eq!(run(&["ñu € x", ""]), (Some(0), "ñu € x 2\n".into()));
    std::fs::write(d.join("e.fra"), "fn main() { for a in args() { print(\"[{a}]\") } }\n").unwrap();
    assert_eq!(at(&["build", "--fast", "e.fra", "-o", "e.exe"], "es").0, Some(0));
    let odd = ["", " ", "a b", "c:\\dir\\", "con espacio\\", "\"", "x\"y z", "\\\"", "\\\\", "ñ€😀", "a\tb", "--x=\"1 2\"", "'", "*"];
    let o = Command::new(d.join("e.exe")).args(odd).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&o.stdout), odd.map(|a| format!("[{a}]\n")).concat());
    assert_eq!(run(&["1", "2", "3"]), (Some(9), "1 3\n".into()));
    assert_eq!(run(&[]).0, Some(1));
    std::fs::write(d.join("b.fra"), "fn main() { let x: int = \"a\" }\n").unwrap();
    assert!(at(&["check", "b.fra"], "en").1.contains("expected int"));
    assert!(at(&["check", "b.fra"], "es").1.contains("esperaba int"));
    std::fs::write(d.join("c.fra"), "fn main() -> Result<(), String> {\n    make_dir(\"ñ\")?\n    write_file(\"ñ/€.txt\", \"a\")?\n    print(\"{is_dir(\"ñ\")} {list_dir(\"ñ\")?} {make_dir(\"ñ\").is_err()} {remove_file(\"ñ\").is_err()}\")\n    Ok(())\n}\n").unwrap();
    let r = at(&["run", "c.fra"], "es");
    assert_eq!(r, (Some(0), "true [\"€.txt\"] true true\n".into()));
    assert_ne!(at(&["run", "no-existe.fra"], "es").0, Some(0));
}

/// Un editor de mentira que habla con `fragua lsp`.
struct Editor {
    p: std::process::Child,
    out: std::io::BufReader<std::process::ChildStdout>,
}
impl Editor {
    fn new() -> Editor {
        use std::process::Stdio;
        let mut p = Command::new(env!("CARGO_BIN_EXE_fragua")).arg("lsp").env("FRAGUA_LANG", "es").stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        let out = std::io::BufReader::new(p.stdout.take().unwrap());
        Editor { p, out }
    }
    fn send(&mut self, m: &str) {
        use std::io::Write;
        write!(self.p.stdin.as_mut().unwrap(), "Content-Length: {}\r\n\r\n{m}", m.len()).unwrap();
    }
    /// Lee hasta el primer mensaje que contenga `what`.
    fn wait(&mut self, what: &str) -> String {
        use std::io::{BufRead, Read};
        loop {
            let mut size = 0;
            loop {
                let mut l = String::new();
                assert_ne!(self.out.read_line(&mut l).unwrap(), 0, "el servidor se ha cerrado esperando {what}");
                if l.trim().is_empty() {
                    break;
                }
                size = l.trim().rsplit(' ').next().unwrap().parse().unwrap();
            }
            let mut b = vec![0; size];
            self.out.read_exact(&mut b).unwrap();
            let s = String::from_utf8(b).unwrap();
            if s.contains(what) {
                return s;
            }
        }
    }
    fn text(&mut self, uri: &str, t: &str) -> String {
        let t = t.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n");
        self.send(&format!(r#"{{"method":"textDocument/didChange","params":{{"textDocument":{{"uri":"{uri}"}},"contentChanges":[{{"text":"{t}"}}]}}}}"#));
        self.wait("publishDiagnostics")
    }
    fn ask(&mut self, what: &str, uri: &str, line: usize, col: usize) -> String {
        self.send(&format!(r#"{{"id":7,"method":"textDocument/{what}","params":{{"textDocument":{{"uri":"{uri}"}},"position":{{"line":{line},"character":{col}}}}}}}"#));
        self.wait("\"id\":7")
    }
}

#[test]
fn editor() {
    let tmp = Tmp::new("editor");
    // Lo que usa el archivo está en el disco; el propio archivo, solo en el editor.
    std::fs::write(tmp.0.join("otro.fra"), "// Suma uno.\nfn más(n: int) -> int { n + 1 }\n").unwrap();
    let uri = format!("file:///{}", tmp.0.join("a b.fra").to_string_lossy().replace('\\', "/").trim_start_matches('/').replace(' ', "%20").replace(':', "%3A"));
    let mut e = Editor::new();
    e.send(r#"{"id":1,"method":"initialize","params":{"capabilities":{"workspace":{"codeLens":{"refreshSupport":true}}}}}"#);
    assert!(e.wait("\"id\":1").contains("hoverProvider"));
    let good = "use otro\n\nfn doble(n: int) -> int\n    ensures result == n + n\n{\n    2 * n\n}\nfn main() {\n    let s = \"😀\"; let v = [más(1), doble(2)]\n    print(\"{v.len()} {s}\")\n}\n";
    let r = e.text(&uri, good);
    assert!(r.contains("\"diagnostics\":[]"), "{r}");
    e.wait("codeLens/refresh");
    let r = e.ask("codeLens", &uri, 0, 0);
    assert!(r.contains("✓ demostrado · podría pararse") && r.contains("fragua.buscar"), "{r}");
    // Las columnas del editor cuentan los emojis como dos.
    let r = e.ask("hover", &uri, 8, 27);
    assert!(r.contains("fn más(n: int) -> int") && r.contains("Suma uno."), "{r}");
    let r = e.ask("definition", &uri, 8, 27);
    assert!(r.contains("otro.fra") && r.contains(r#""start":{"line":1,"character":3}"#), "{r}");
    assert!(e.ask("hover", &uri, 8, 22).contains("let v: List<int>"));
    assert!(e.ask("hover", &uri, 2, 5).contains("ensures result == n + n"));
    assert!(e.ask("inlayHint", &uri, 0, 0).contains(": List<int>"));
    assert!(e.ask("documentSymbol", &uri, 0, 0).contains("\"doble\""));
    // Lo que un struct cumple siempre se ve en él, y no como si fuera un método.
    e.text(&uri, "struct Hora {\n    h: int,\n    m: int\n}\n    requires h < 24\nfn main() {\n    let a = Hora { h: 1, m: 2 }\n    print(a.m)\n}\n");
    assert!(e.ask("hover", &uri, 0, 8).contains("requires h < 24"));
    let r = e.ask("completion", &uri, 7, 12);
    assert!(r.contains("\"h\"") && !r.contains("requires"), "{r}");
    let r = e.ask("documentSymbol", &uri, 0, 0);
    assert!(r.contains("\"Hora\"") && !r.contains("requires"), "{r}");
    // Con el programa a medio escribir.
    let r = e.text(&uri, &good.replace("print(\"{v.len()} {s}\")", "print(\"a\", v."));
    assert!(r.contains("\"severity\":1"), "{r}");
    let r = e.ask("completion", &uri, 9, 17);
    assert!(r.contains("\"push\"") && r.contains("\"len\"") && !r.contains("\"doble\""), "{r}");
    let r = e.text(&uri, &good.replace("2 * n", "dobel(n)"));
    assert!(r.contains("¿querías decir «doble»?") && r.contains(r#""start":{"line":5,"character":4},"end":{"line":5,"character":9}"#), "{r}");
    // Buscar un fallo usa lo que hay en pantalla, no lo guardado.
    e.text(&uri, &good.replace("2 * n", "3 * n"));
    e.wait("codeLens/refresh");
    e.send(&format!(r#"{{"id":8,"method":"workspace/executeCommand","params":{{"command":"fragua.buscar","arguments":["{uri}"]}}}}"#));
    let r = e.wait("Falso: falla con n = ");
    assert!(r.contains("fragua prove"), "{r}");
    // Si el editor desaparece, el servidor también.
    drop(e.p.stdin.take());
    assert!(e.p.wait().unwrap().success());
}

/// `prove` no ejecuta con valores inventados lo que escribe en el disco, ni aunque lo haga lejos.
#[test]
fn sin_efectos() {
    let tmp = Tmp::new("efectos");
    let t = "struct T { n: int }\nimpl T { fn drop(mut self) { let r = write_file(\"d{self.n}\", \"\") } }\n\
        fn escribe(n: int) -> int ensures result > n { let r = write_file(\"{n}\", \"\"); n }\n\
        fn lejos(n: int) -> int ensures result > n { let l = [n]; l.map(|x| escribe(x)).sum() }\n\
        fn main() { print(\"{lejos(1)}\") }\n";
    let con_drop = "struct T { n: int }\nimpl T { fn drop(mut self) { let r = write_file(\"d{self.n}\", \"\") } }\n\
        fn f(n: int) -> int ensures result > n { let t = T { n: n }; n }\nfn main() { print(\"{f(1)}\") }\n";
    for t in [t, con_drop] {
        std::fs::write(tmp.0.join("a.fra"), t).unwrap();
        let o = Command::new(env!("CARGO_BIN_EXE_fragua")).args(["prove", "a.fra"]).current_dir(&tmp.0).env("FRAGUA_LANG", "es").output().unwrap();
        let out = String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr);
        assert!(out.contains("escribe en el disco") && !out.contains("FALSO"), "{out}");
        let left: Vec<_> = std::fs::read_dir(&tmp.0).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(left, ["a.fra"]);
    }
}

/// El objetivo de Fragua, en un número: cuánto se demuestra solo en los programas de ejemplo y de
/// medir, sin anotar nada. Puede subir (y entonces se sube aquí y en el README), nunca bajar.
#[test]
fn objetivo() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut v = vec![];
    for d in ["ejemplos", "bench"] {
        v.extend(std::fs::read_dir(root.join(d)).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "fra")));
    }
    let total = Mutex::new([0; 6]);
    parallel(v, |p| {
        let (_, out) = fragua(&["prove", "--all", p]);
        let last = out.lines().last().unwrap_or("").to_string();
        let n: Vec<usize> = last.split(|c: char| !c.is_ascii_digit()).filter_map(|w| w.parse().ok()).collect();
        if n.len() != 7 {
            return Err(out);
        }
        let mut t = total.lock().unwrap();
        (0..6).for_each(|i| t[i] += n[i]);
        Ok(())
    });
    let [free, fns, broken, proved, checks, shown] = *total.lock().unwrap();
    println!("{free} de {fns} funciones y {broken} con ejemplo · {proved} de {checks} comprobaciones y {shown} con ejemplo");
    assert!(free >= 19 && free + broken >= 27, "{free} de {fns} funciones, {broken} con ejemplo, {proved} de {checks} comprobaciones");
}

/// Los programas de las carpetas `demostrado` llevan escrito lo que piden, y con eso nada los para.
#[test]
fn anotados() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let all = ["ejemplos", "bench"].map(|d| std::fs::read_dir(root.join(d).join("demostrado")).unwrap());
    let v: Vec<_> = all.into_iter().flatten().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "fra")).collect();
    assert!(v.len() >= 4);
    parallel(v, |p| {
        let (ok, out) = fragua(&["prove", "--all", p]);
        if ok && !out.contains("podría pararse") && !out.contains("se para ") { Ok(()) } else { Err(out) }
    });
}

/// Lo que descubre de cada struct: con eso basta para demostrar unas, y no se traga las otras. Y al
/// quitar comprobaciones por ello, los programas hacen lo mismo.
#[test]
fn descubrir() {
    parallel(files("descubrir"), |p| {
        let (_, out) = fragua(&["prove", "--all", p]);
        let bad: Vec<&str> = if p.contains("ciertas") {
            out.lines().filter(|l| l.contains("podría pararse") || l.contains("se para ")).collect()
        } else {
            out.lines().filter(|l| l.contains("nada la para") && l.contains(" no_") && !l.contains("no_drop_seen")).collect()
        };
        let runs = [vec!["run", p], vec!["run", "--prove", p]].map(|a| fragua(&a));
        let seen = out.matches("siempre cumple").count() >= 5 && out.matches("nada la para").count() + out.matches("se para").count() > 10;
        if bad.is_empty() && seen && runs[0].0 && runs[0] == runs[1] { Ok(()) } else { Err(format!("{}\n{out}\n{:?}", bad.join("\n"), runs)) }
    });
}

/// Sin mentir: de lo que se para de verdad jamás se dice que nada lo para. Aquí el fallo se esconde
/// en un `drop`, un `==`, un mapa… `pruebas/azar/azar.py` busca más mentiras rompiendo programas.
#[test]
fn trampas() {
    let mut v = files("trampas");
    assert!(v.len() >= 10);
    // Quedarse sin memoria o sin pila no cuenta: está dicho en la guía.
    let counts = |t: &str| t.starts_with("// falla") && !["memoria", "llamadas anidadas"].iter().any(|w| t.lines().next().unwrap().contains(w));
    v.extend(files("mal").into_iter().filter(|p| counts(&std::fs::read_to_string(p).unwrap())));
    parallel(v, |p| {
        let text = std::fs::read_to_string(p).unwrap();
        let names = text.lines().next().unwrap().strip_prefix("// trampa: ").unwrap_or("main");
        let (_, out) = fragua(&["prove", "--all", p]);
        let lie = |n: &str| out.lines().any(|l| l.trim_start().starts_with("nada la para") && l.split_whitespace().nth(3) == Some(n));
        let seen = |n: &str| out.lines().any(|l| l.split_whitespace().any(|w| w == n));
        // Si es C quien no cumple lo que declara, basta con que se diga de quién se fía.
        let c = p.ends_with("c_nada.fra") || p.ends_with("c_promesa.fra");
        if names.split(' ').any(|n| lie(n) && !(c && out.contains("(si C cumple: ")) || !seen(n)) { Err(out) } else { Ok(()) }
    });
}

/// Un programa con ventana, manejado por un guion y sin abrir nada en la pantalla.
#[test]
fn ventana() {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pruebas/ventana");
    let o = Command::new(env!("CARGO_BIN_EXE_fragua")).arg("run").arg(d.join("todo.fra")).env("FRAGUA_LANG", "es").env("FRAGUA_WINDOW", d.join("todo.txt")).output().unwrap();
    let (out, err) = (String::from_utf8_lossy(&o.stdout).replace('\r', ""), String::from_utf8_lossy(&o.stderr).to_string());
    if cfg!(windows) {
        let want = std::fs::read_to_string(d.join("todo.sale")).unwrap().replace('\r', "");
        assert!(o.status.success() && out == want, "{out}{err}");
    } else {
        assert!(!o.status.success() && err.contains("las ventanas solo funcionan en Windows"), "{out}{err}");
    }
}

/// Un servidor y un cliente de verdad, sin salir de este ordenador. Lo que un antivirus puede cambiar
/// por el camino (cabeceras repetidas o con caracteres raros) se prueba sin red en `bien/red.fra`.
#[test]
fn red() {
    use std::io::{BufRead, Read, Write};
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pruebas/red");
    let exe = |n: &str| {
        let x = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{n}{}", std::env::consts::EXE_SUFFIX));
        let (ok, out) = fragua(&["build", d.join(format!("{n}.fra")).to_str().unwrap(), "-o", x.to_str().unwrap()]);
        assert!(ok, "{out}");
        x
    };
    let (server, client) = std::thread::scope(|s| {
        let c = s.spawn(|| exe("cliente"));
        (exe("servidor"), c.join().unwrap())
    });
    let mut p = Command::new(server).arg(&d).stdout(std::process::Stdio::piped()).spawn().unwrap();
    let mut port = String::new();
    std::io::BufReader::new(p.stdout.take().unwrap()).read_line(&mut port).unwrap();
    let port = port.trim().to_string();
    let ask = |text: &str| {
        let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
        s.set_read_timeout(Some(std::time::Duration::from_secs(5))).unwrap();
        s.write_all(text.replace('\n', "\r\n").as_bytes()).unwrap();
        let mut out = vec![];
        let end = s.read_to_end(&mut out);
        (String::from_utf8_lossy(&out).to_string(), end.is_ok())
    };
    let mut bad = vec![];
    let end = "Host: x\nConnection: close\n\n";
    for (line, status, body) in [
        ("GET / HTTP/1.1", "200", "<h1>Hola ñ</h1>"), ("GET /web/ HTTP/1.1", "200", "portada"), ("GET /web/a%20b.css HTTP/1.1", "200", "body{}"),
        ("GET /web HTTP/1.1", "404", ""), ("GET /web/.oculto HTTP/1.1", "404", ""), ("GET /web/con HTTP/1.1", "404", ""), ("GET /web/index.html:x HTTP/1.1", "404", ""),
        ("GET /web/%2e%2e/cliente.fra HTTP/1.1", "400", ""), ("GET /web/..%5ccliente.fra HTTP/1.1", "400", ""), ("GET /%zz HTTP/1.1", "400", ""),
        ("GET /nada HTTP/1.1", "500", ""), ("GET / x HTTP/1.1", "400", ""), ("HEAD /grande HTTP/1.1", "200", "\r\n\r\n"),
        ("POST /eco HTTP/1.1\nTransfer-Encoding: chunked", "501", ""), ("POST /eco HTTP/1.1\nContent-Length: 99999999999", "413", ""),
    ] {
        let (out, closed) = ask(&format!("{line}\n{end}"));
        if !closed || !out.starts_with(&format!("HTTP/1.1 {status} ")) || !out.ends_with(body) {
            bad.push(format!("{line}: {out}"));
        }
    }
    // Cien que se quedan a medias y uno que no lee no molestan a los demás.
    let _slow: Vec<_> = (0..100)
        .map(|i| {
            let mut s = std::net::TcpStream::connect(format!("127.0.0.1:{port}")).unwrap();
            s.write_all(if i == 0 { b"GET /grande HTTP/1.1\r\nHost: x\r\n\r\n" } else { b"GET / HT" }).unwrap();
            s
        })
        .collect();
    let o = Command::new(client).arg(&port).env("FRAGUA_LANG", "es").output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout).replace('\r', "") + &String::from_utf8_lossy(&o.stderr);
    let want = std::fs::read_to_string(d.join("cliente.sale")).unwrap().replace('\r', "");
    if !o.status.success() {
        let _ = p.kill();
    }
    let end = p.wait().unwrap();
    assert!(bad.is_empty() && out == want && end.success(), "{}\n{out}", bad.join("\n"));
}

/// Nada de lo que envíe un desconocido puede parar un programa: los módulos que leen lo que llega de
/// fuera están demostrados enteros.
#[test]
fn red_demostrada() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let d = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("demostrada");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::copy(root.join("rt/net.c"), d.join("net.c")).unwrap();
    let files = ["net", "json"].map(|n| {
        let p = d.join(format!("todo_{n}.fra"));
        std::fs::write(&p, std::fs::read_to_string(root.join(format!("std/{n}.fra"))).unwrap() + "\nfn main() {}\n").unwrap();
        p
    });
    parallel(files.to_vec(), |p| {
        let (ok, out) = fragua(&["prove", "--all", p]);
        let whole = ok && !out.contains("podría pararse") && !out.contains("se para ") && out.matches("nada la para").count() > 30;
        if whole { Ok(()) } else { Err(out) }
    });
}
