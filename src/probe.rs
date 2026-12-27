//! Busca ejemplos que rompan una promesa o una prueba con parámetros, y los reduce.
//!
//! Para cada función se escribe un pequeño programa en Fragua que inventa sus argumentos.
//! Cada valor sale de una lista de números sorteados, así que reducir un fallo es siempre
//! lo mismo: quitar números de esa lista o acercarlos a cero, y ver si sigue fallando.
use crate::check::XK;
use crate::lexer::*;
use crate::own::Program;
use crate::parser::*;
use crate::prove::{any, body_of};
use crate::types::*;
use std::path::Path;
use std::process::Command;
use std::rc::Rc;

/// Texto en Fragua que inventa un valor de este tipo, y cómo enseñarlo.
fn make(cx: &mut Cx, t: &TypeE, deep: u32) -> Option<String> {
    Some(match t {
        TypeE::Name(_, n, a) => {
            let r = |lo: i64, hi: i64| format!("(__any_int({lo}, {hi}) as {n})");
            match (*n, a.as_slice()) {
                ("int" | "i64", []) => "__any_int(-9223372036854775807 - 1, 9223372036854775807)".into(),
                ("i32", []) => r(i32::MIN as i64, i32::MAX as i64),
                ("i16", []) => r(i16::MIN as i64, i16::MAX as i64),
                ("i8", []) => r(i8::MIN as i64, i8::MAX as i64),
                ("u32", []) => r(0, u32::MAX as i64),
                ("u16", []) => r(0, u16::MAX as i64),
                ("u8" | "byte", []) => r(0, u8::MAX as i64),
                ("u64", []) => "__any_u64()".into(),
                ("bool", []) => "__any_bool()".into(),
                ("char", []) => "__any_char()".into(),
                ("f64" | "float", []) => "__any_float()".into(),
                ("f32", []) => "(__any_float() as f32)".into(),
                ("str" | "String", []) => "__any_text()".into(),
                ("List", [t]) => format!("__any_list(|| {})", make(cx, t, deep + 1)?),
                // Lo que se contiene a sí mismo se acaba cortando.
                ("Option", _) if deep > 5 => "None".into(),
                ("Option", [t]) => format!("__any_option(|| {})", make(cx, t, deep + 1)?),
                ("Box", [t]) => format!("Box.new({})", make(cx, t, deep + 1)?),
                (n, []) => {
                    let d = cx.adts[*cx.adt_by_name.get(n)? as usize].clone();
                    if !d.generics.is_empty() || deep > 7 {
                        return None;
                    }
                    if d.is_enum {
                        // Pasado cierto fondo, solo las variantes que no llevan nada complicado.
                        let mut arms = vec![];
                        for v in &d.variants {
                            let a: Option<Vec<_>> = v.1.iter().map(|(_, t)| make(cx, t, deep + if deep > 2 { 5 } else { 1 })).collect();
                            if let Some(a) = a {
                                arms.push(if a.is_empty() { v.0.to_string() } else { format!("{}({})", v.0, a.join(", ")) });
                            }
                        }
                        let last = arms.pop()?;
                        let n = arms.len();
                        let arms: String = arms.iter().enumerate().map(|(i, a)| format!("{i} => {a}, ")).collect();
                        return Some(if n == 0 { last } else { format!("(match __any_int(0, {n}) {{ {arms}_ => {last} }})") });
                    }
                    let f: Option<Vec<_>> = d.variants[0].1.iter().map(|(f, t)| Some(format!("{f}: {}", make(cx, t, deep + 1)?))).collect();
                    let new = format!("{n} {{ {} }}", f?.join(", "));
                    let Some(law) = &d.law else { return Some(new) };
                    let ok = intern(&format!("__req_{n}"));
                    cx.alias(ok, cx.methods[&(d.name, LAW)]);
                    let fs: Vec<_> = law.iter().map(|i| format!("x.{}", d.variants[0].1[*i as usize].0)).collect();
                    format!("__any_lawful(|| {new}, |x| {ok}({}))", fs.join(", "))
                }
                _ => return None,
            }
        }
        TypeE::Slice(t) => format!("__any_list(|| {})", make(cx, t, deep + 1)?),
        TypeE::Tuple(v) if !v.is_empty() => format!("({})", v.iter().map(|t| make(cx, t, deep + 1)).collect::<Option<Vec<_>>>()?.join(", ")),
        _ => return None,
    })
}
fn show(cx: &Cx, t: &TypeE, x: &str) -> String {
    match t {
        TypeE::Name(_, "str" | "String", _) => format!("\\\"{{{x}}}\\\""),
        TypeE::Name(_, "char", _) => format!("'{{{x}}}'"),
        TypeE::Tuple(v) => format!("({})", v.iter().enumerate().map(|(i, t)| show(cx, t, &format!("{x}.{i}"))).collect::<Vec<_>>().join(", ")),
        TypeE::Name(_, n, a) if a.is_empty() && cx.adt_by_name.get(n).is_some_and(|d| !cx.adts[*d as usize].is_enum) => {
            let d = &cx.adts[cx.adt_by_name[n] as usize];
            let f: Vec<_> = d.variants[0].1.iter().map(|(f, t)| format!("{f}: {}", show(cx, t, &format!("{x}.{f}")))).collect();
            format!("{n} {{{{ {} }}}}", f.join(", "))
        }
        _ => format!("{{{x}}}"),
    }
}

/// Añade el programa que prueba la función `fid`. None si no sé inventar sus argumentos.
pub fn driver(cx: &mut Cx, add: &mut dyn FnMut(String) -> u16, fid: usize) -> Option<usize> {
    let d = cx.fns[fid].clone();
    if !d.generics.is_empty() {
        return None;
    }
    let (mut lets, mut shows) = (String::new(), String::new());
    let (mut plain, mut call) = (vec![], vec![]);
    for (i, p) in d.params.iter().enumerate() {
        let is_mut = p.mode == Mode::Mut;
        lets += &format!("        {} a{i} = {}\n", if is_mut { "var" } else { "let" }, make(cx, &p.ty, 0)?);
        shows += &format!("            eprint(\"\\u{{1}}={} = {}\")\n", p.name, show(cx, &p.ty, &format!("a{i}")));
        plain.push(format!("a{i}"));
        call.push(format!("{}a{i}", if is_mut { "mut " } else { "" }));
    }
    let unit = matches!(&d.ret, TypeE::Tuple(v) if v.is_empty());
    let text = format!(
        "fn __probe_{fid}() {{\n    rt_limit()\n    while rt_case() == 1 {{\n{lets}        if rt_voided() == 0 && __req_{fid}({}) {{\n            rt_ready()\n            if rt_replay() == 1 {{\n{shows}            }}\n            {}__fn_{fid}({})\n        }}\n    }}\n}}\n",
        plain.join(", "),
        if unit { "" } else { "_ = " },
        call.join(", ")
    );
    // Lo que pide la función, como una función aparte que responde sí o no.
    let pos = d.pos;
    let mut req = Expr { pos, k: E::Bool(true) };
    for r in &d.requires {
        req = Expr { pos, k: E::Bin("&&", Box::new(req), Box::new(r.clone())) };
    }
    let params = d.params.iter().map(|p| Param { name: p.name, mode: Mode::Read, ty: p.ty.clone(), pos: p.pos }).collect();
    let check = FnDecl {
        name: intern(&format!("__req_{fid}")),
        pos,
        generics: vec![],
        params,
        ret: TypeE::Name(pos, "bool", vec![]),
        requires: vec![],
        ensures: vec![],
        body: Some(Expr { pos, k: E::Block(vec![req]) }),
        self_ty: None,
        is_std: false,
        is_test: false,
        c: None,
    };
    cx.alias(intern(&format!("__fn_{fid}")), fid);
    cx.add_module(Module { fns: vec![Rc::new(check)], ..Module::default() }).ok()?;
    let file = add(text.clone());
    let m = parse(&text, file, true).ok()?;
    cx.add_module(m).ok()?;
    Some(cx.inst(cx.fns.len() - 1, vec![]))
}

/// Un programa que ejecuta entera, una sola vez, una función sin parámetros.
pub fn whole(cx: &mut Cx, add: &mut dyn FnMut(String) -> u16, fid: usize) -> Option<usize> {
    let unit = matches!(&cx.fns[fid].ret, TypeE::Tuple(v) if v.is_empty());
    let text = format!("fn __probe_{fid}() {{ rt_limit(); {}__fn_{fid}() }}\n", if unit { "" } else { "_ = " });
    cx.alias(intern(&format!("__fn_{fid}")), fid);
    let file = add(text.clone());
    let m = parse(&text, file, true).ok()?;
    cx.add_module(m).ok()?;
    Some(cx.inst(cx.fns.len() - 1, vec![]))
}
/// ¿Hace siempre exactamente lo mismo? Sin parámetros y sin mirar nada de fuera (archivos, reloj,
/// argumentos, teclado), sí: entonces ejecutarla entera una vez demuestra que nada la para.
pub fn same_always(p: &mut Program, id: usize) -> bool {
    let d = p.cx.fns[p.cx.insts[id].fid].clone();
    // De los hilos solo depende quién hace cada parte, no qué partes hay ni qué hace cada una.
    let calm = ["rt_show_char", "rt_find", "rt_parse_f64", "rt_utf8_ok", "rt_threads"];
    d.params.is_empty() && d.generics.is_empty() && !reaches(p, id, &mut |d| if d.c.is_some() { true } else if d.body.is_none() { !calm.contains(&d.name) } else { d.is_std && d.name == "threads" })
}

/// ¿Puede escribir en el disco, cerrar el programa o llamar a C? Con valores inventados sería un peligro:
/// una función que borra el archivo que le dicen borraría archivos al azar.
pub fn has_effects(p: &mut Program, id: usize) -> bool {
    reaches(p, id, &mut |d| d.c.is_some() || matches!(d.name, "rt_write_file" | "rt_remove_file" | "rt_make_dir" | "rt_exit"))
}
/// ¿Se puede llegar desde `id` a una función así?
fn reaches(p: &mut Program, id: usize, bad: &mut dyn FnMut(&FnDecl) -> bool) -> bool {
    let mut todo = vec![id];
    // `drop` se llama sin que se vea: por si acaso, cuentan todos los del programa.
    for i in 0..p.cx.fns.len() {
        let d = &p.cx.fns[i];
        if d.name == "drop" && !d.is_std && d.generics.is_empty() {
            todo.push(p.cx.inst(i, vec![]));
        }
    }
    let mut seen = std::collections::BTreeSet::new();
    while let Some(i) = todo.pop() {
        if !seen.insert(i) {
            continue;
        }
        let d = p.cx.fns[p.cx.insts[i].fid].clone();
        if bad(&d) {
            return true;
        }
        if d.body.is_none() {
            continue;
        }
        let Some(b) = body_of(p, i) else { return true };
        let mut calls = vec![];
        for x in [&b.root].into_iter().chain(&b.requires).chain(&b.ensures).chain(b.closures.iter().map(|c| &c.body)) {
            any(x, &mut |x| {
                if let XK::Call { fid, targs, .. } = &x.k {
                    calls.push((*fid, targs.clone()));
                }
                false
            });
        }
        todo.extend(calls.into_iter().map(|(f, t)| p.callee(&b, f, &t)));
    }
    false
}

pub enum Found {
    /// Casos probados.
    Nothing(usize),
    Broken { values: String, why: String, at: String, ensures: bool },
}
#[derive(Default)]
struct Run {
    failed: bool,
    draws: Vec<i64>,
    values: Vec<String>,
    lines: Vec<String>,
    /// Casos empezados, y casos que cumplían lo que pide la función.
    seen: usize,
    count: usize,
    slow: bool,
    /// Se paró calculando lo que pide la función: ese caso no dice nada de ella.
    skip: bool,
    ensures: bool,
}
/// Ejecuta el buscador `index` desde el caso `from`; con `cases`, solo esos hasta que uno falle.
fn run(exe: &Path, index: usize, from: usize, cases: Option<(&[Vec<i64>], bool)>) -> Option<Run> {
    let mut c = Command::new(exe);
    c.arg(index.to_string());
    let file = exe.with_extension(format!("{index}.txt"));
    if let Some((v, show)) = cases {
        let mut t = String::from(if show { "=" } else { "" });
        for d in v {
            t += &d.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(" ");
            t.push('\n');
        }
        std::fs::write(&file, t).ok()?;
        c.arg(&file);
    } else if from > 0 {
        c.arg(format!("+{from}"));
    }
    let o = c.output();
    let _ = std::fs::remove_file(&file);
    let o = o.ok()?;
    // 75: se quedó sin la memoria que se le deja; no es un fallo de la función.
    let r = Run { failed: !o.status.success() && o.status.code() != Some(75), ..Run::default() };
    Some(told(r, &String::from_utf8_lossy(&o.stderr)))
}
/// Lo que cuenta el programa mientras se prueba (ver `probe_dump` en rt.c).
fn told(mut r: Run, text: &str) -> Run {
    for l in text.lines() {
        let Some(m) = l.strip_prefix('\u{1}') else {
            if !l.trim().is_empty() {
                r.lines.push(l.trim().to_string());
            }
            continue;
        };
        // El aviso de que se acaba el tiempo puede cortar otro por la mitad.
        let Some((k, v)) = m.split_at_checked(1) else { continue };
        let n = v.trim().parse().unwrap_or(0);
        match k {
            "=" => r.values.push(v.to_string()),
            "d" => r.draws = v.split_whitespace().filter_map(|x| x.parse().ok()).collect(),
            "e" => r.ensures = true,
            "k" => r.seen = n,
            "r" => (r.skip, r.count) = (true, n),
            _ => (r.slow, r.count) = (k == "s", n),
        }
    }
    r
}

/// Ejecuta entera la función sin parámetros `index`. None si no acaba a tiempo.
pub fn run_whole(exe: &Path, index: usize) -> Option<Found> {
    use std::io::Read;
    use std::process::Stdio;
    let mut c = Command::new(exe).arg(index.to_string()).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().ok()?;
    let mut err = c.stderr.take()?;
    let read = std::thread::spawn(move || {
        let mut v = vec![];
        let _ = err.read_to_end(&mut v);
        String::from_utf8_lossy(&v).into_owned()
    });
    let t0 = std::time::Instant::now();
    let done = loop {
        match c.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) if t0.elapsed().as_secs() < 20 => std::thread::sleep(std::time::Duration::from_millis(5)),
            _ => {
                let _ = c.kill();
                let _ = c.wait();
                break None;
            }
        }
    };
    let text = read.join().unwrap_or_default();
    let done = done?;
    if done.code() == Some(75) {
        return None;
    }
    if done.success() {
        return Some(Found::Nothing(1));
    }
    let find = |a: &str, b: &str| text.lines().rev().map(str::trim).find_map(|l| l.strip_prefix(a).or(l.strip_prefix(b))).unwrap_or("").to_string();
    Some(Found::Broken { values: String::new(), why: find("error: ", "error: "), at: find("en ", "at "), ensures: false })
}

/// Versiones más sencillas de una lista de números, de más a menos atrevidas.
fn simpler(d: &[i64]) -> Vec<Vec<i64>> {
    let mut r = vec![];
    for size in [d.len() / 2, d.len() / 4, 4, 2, 1] {
        if size > 0 && size <= d.len() {
            for i in 0..=d.len() - size {
                let mut v = d.to_vec();
                v.drain(i..i + size);
                r.push(v);
            }
        }
    }
    for i in 0..d.len() {
        let x = d[i];
        let mut with = |t: i64| {
            let mut v = d.to_vec();
            v[i] = t;
            r.push(v);
        };
        with(0);
        with(x.saturating_neg());
        [40, 24, 16, 8, 4, 2].into_iter().for_each(|k| with(x / (1 << k)));
        // De mayor a menor salto hacia cero: así se llega en pocos pasos al límite exacto.
        let mut gap = x / 2;
        while gap != 0 {
            with(x - gap);
            gap /= 2;
        }
    }
    // Uno se va al extremo para que otro pueda ser pequeño: se lee mucho mejor.
    if d.len() <= 12 {
        for i in 0..d.len() {
            for j in 0..d.len() {
                if i != j && d[i] != 0 && d[j] != 0 {
                    for t in [0, 1, -1, 2] {
                        let mut v = d.to_vec();
                        v[i] = if d[i] < 0 { i64::MIN } else { i64::MAX };
                        v[j] = t;
                        r.push(v);
                    }
                }
            }
        }
    }
    r
}
/// Más corto, luego con menos cifras, luego más cerca de cero, y mejor positivo.
fn cost(d: &[i64]) -> (usize, u32, u128) {
    let size = |x: &i64| 64 - x.unsigned_abs().leading_zeros();
    (d.len(), d.iter().map(size).sum(), d.iter().map(|x| x.unsigned_abs() as u128 * 2 + (*x < 0) as u128).sum())
}

/// Con `broken`, una parada cualquiera no basta: sigue buscando una promesa incumplida.
pub fn search(exe: &Path, index: usize, broken: bool) -> Option<Found> {
    let mut first: Option<Run> = None;
    let (mut from, mut count, mut slow, mut skips) = (0, 0, 0, 0);
    let mut left = 12;
    while left > 0 {
        let r = run(exe, index, from, None)?;
        from = r.seen;
        count += r.count;
        if r.skip && skips < 40 {
            skips += 1;
            continue;
        }
        left -= 1;
        slow += r.slow as u32;
        let (failed, stop) = (r.failed, !r.failed && !r.slow || slow == 3 || from == 0);
        if failed && (first.is_none() || r.ensures) {
            let enough = !broken || r.ensures;
            first = Some(r);
            if enough {
                break;
            }
        }
        if stop {
            break;
        }
    }
    let Some(first) = first else {
        return Some(Found::Nothing(count));
    };
    let mut best = first.draws.clone();
    let (mut runs, mut slow) = (0, 0);
    'better: loop {
        let mut tries: Vec<_> = simpler(&best).into_iter().filter(|d| cost(d) < cost(&best)).collect();
        while !tries.is_empty() && runs < 120 && slow < 4 {
            runs += 1;
            let r = run(exe, index, 0, Some((&tries, false)))?;
            slow += r.slow as u32;
            if r.failed && r.ensures == first.ensures && cost(&r.draws) < cost(&best) {
                best = r.draws;
                continue 'better;
            }
            // Un fallo distinto, o un caso eterno: se sigue con los de después.
            if !r.failed && !r.slow && !r.skip || r.seen == 0 {
                break;
            }
            tries.drain(..r.seen.min(tries.len()));
        }
        break;
    }
    // Si no se repite (depende del reloj, del disco...), se enseña lo del principio.
    let last = run(exe, index, 0, Some((&[best], true))).filter(|r| r.failed).unwrap_or(first);
    let at = last.lines.iter().rev().find_map(|l| l.strip_prefix("en ").or(l.strip_prefix("at "))).unwrap_or("").to_string();
    let why = last.lines.iter().find_map(|l| l.strip_prefix("error: ")).unwrap_or("").to_string();
    Some(Found::Broken { values: last.values.join(", "), why, at, ensures: last.ensures })
}

#[cfg(test)]
mod tests {
    use super::*;
    /// El programa puede acabar con un aviso a medias.
    #[test]
    fn cut_short() {
        let r = told(Run::default(), "algo\n\u{1}\n\u{1}k 7\n\u{1}s 3\n\u{1}");
        assert!(r.seen == 7 && r.count == 3 && r.slow && r.lines == ["algo"]);
    }
}
