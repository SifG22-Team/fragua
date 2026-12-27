//! Del archivo al programa comprobado. Lo usan la línea de órdenes y el servidor para editores.
use crate::bail;
use crate::lexer::*;
use crate::own;
use crate::parser::*;
use crate::types::*;
use std::path::Path;

pub const STD: &[(&str, &str)] = &[
    ("std/core.fra", include_str!("../std/core.fra")),
    ("std/text.fra", include_str!("../std/text.fra")),
    ("std/map.fra", include_str!("../std/map.fra")),
    ("std/sys.fra", include_str!("../std/sys.fra")),
    ("std/par.fra", include_str!("../std/par.fra")),
    ("std/probe.fra", include_str!("../std/probe.fra")),
];

/// Los que solo entran si se piden con `use` y no hay un archivo con ese nombre.
const EXTRA: &[(&str, &str, &str)] = &[
    ("window", "std/window.fra", include_str!("../std/window.fra")),
    ("net", "std/net.fra", include_str!("../std/net.fra")),
    ("json", "std/json.fra", include_str!("../std/json.fra")),
];
/// El C que llevan dentro, y las librerías que pide en Windows y en Linux.
pub const EXTRA_C: &[(&str, &str, &[&str], &[&str])] = &[
    ("std/window.fra", include_str!("../rt/window.c"), &["-lgdi32", "-luser32"], &[]),
    ("std/net.fra", include_str!("../rt/net.c"), &["-lwinhttp", "-lws2_32"], &["-ldl", "-lpthread"]),
];

#[derive(Default)]
pub struct Sources {
    pub names: Vec<String>,
    pub texts: Vec<String>,
}
impl Sources {
    pub fn add(&mut self, name: &str, text: String) -> u16 {
        self.names.push(name.into());
        self.texts.push(text);
        self.names.len() as u16 - 1
    }
}

pub struct Front {
    pub prog: own::Program,
    pub src: Sources,
    pub first_user_fn: usize,
}

/// Lee un archivo del disco.
pub fn disk(p: &Path) -> Option<String> {
    std::fs::read_to_string(p).ok()
}

/// Lee y entiende un programa con todo lo que usa. Con `watch` apunta además qué hay en cada
/// sitio del texto, para los editores.
pub fn load(path: &Path, read: &dyn Fn(&Path) -> Option<String>, watch: bool) -> Result<Front, (Sources, Error)> {
    load_with(path, read, watch, &[])
}
/// Lo mismo, suponiendo además que esos struct cumplen siempre eso.
pub fn load_with(path: &Path, read: &dyn Fn(&Path) -> Option<String>, watch: bool, guess: &[crate::discover::Guess]) -> Result<Front, (Sources, Error)> {
    let mut src = Sources::default();
    let mut cx = Cx::new();
    match files(path, read, &mut src, &mut cx, guess) {
        Ok(first_user_fn) => {
            cx.notes = watch.then(Vec::new);
            Ok(Front { prog: own::Program::new(cx), src, first_user_fn })
        }
        Err(e) => Err((src, e)),
    }
}
fn files(path: &Path, read: &dyn Fn(&Path) -> Option<String>, src: &mut Sources, cx: &mut Cx, guess: &[crate::discover::Guess]) -> R<usize> {
    for (n, t) in STD {
        let id = src.add(n, t.to_string());
        cx.add_module(parse(t, id, true)?)?;
    }
    cx.find_lang();
    let (first_fn, first_adt) = (cx.fns.len(), cx.adts.len());
    let (mut mods, mut extra) = (vec![], vec![]);
    let mut todo = vec![(path.to_path_buf(), Pos::default())];
    let mut seen = vec![];
    while let Some((p, pos)) = todo.pop() {
        if seen.contains(&p) {
            continue;
        }
        let Some(text) = read(&p) else {
            let n = p.display().to_string().replace('\\', "/");
            if p.is_file() {
                bail!(pos, "{n} no es texto UTF-8: ábrelo en tu editor y guárdalo como UTF-8", "{n} is not UTF-8 text: open it in your editor and save it as UTF-8");
            }
            bail!(pos, "no encuentro {n}", "cannot find {n}");
        };
        let text = text.trim_start_matches('\u{feff}').to_string();
        let id = src.add(&p.display().to_string().replace('\\', "/"), text.clone());
        let mut m = parse(&text, id, false)?;
        for (u, pos) in std::mem::take(&mut m.uses) {
            // Junto a este archivo o, si no, desde la carpeta del principal.
            let near = p.with_file_name(format!("{u}.fra"));
            let root = path.with_file_name(format!("{u}.fra"));
            let file = if !near.exists() && root.exists() { root } else { near };
            // Un programa puede llamarse como el módulo que usa: `json.fra` con `use json`.
            if let (Some(x), true) = (EXTRA.iter().find(|x| x.0 == u), file == p || read(&file).is_none() && !file.exists()) {
                if !extra.contains(x) {
                    extra.push(*x);
                }
                continue;
            }
            todo.push((file, pos));
        }
        mods.push(m);
        seen.push(p);
    }
    for (_, name, text) in extra {
        let id = src.add(name, text.to_string());
        cx.add_module(parse(text, id, false)?)?;
    }
    let first_user_fn = cx.fns.len();
    for (name, laws) in guess {
        let text: String = laws.iter().map(|l| format!("requires {l}\n")).collect();
        let id = src.add("std/discover", text.clone());
        for m in &mut mods {
            if let Some(i) = m.adts.iter().position(|a| a.name == *name) {
                suppose(m, i, &text, id)?;
            }
        }
    }
    for m in mods {
        cx.add_module(m)?;
    }
    cx.check_adts(first_adt)?;
    cx.check_foreign(first_fn)?;
    Ok(first_user_fn)
}

impl Front {
    /// Comprueba todas las funciones del usuario que no son genéricas. Devuelve los errores
    /// en el orden del texto.
    pub fn check_all(&mut self) -> Vec<Error> {
        let mut errors: Vec<Error> = vec![];
        for fid in self.first_user_fn..self.prog.cx.fns.len() {
            let d = self.prog.cx.fns[fid].clone();
            if !d.generics.is_empty() || d.params.iter().any(|p| matches!(p.ty, TypeE::Fn(..))) {
                continue;
            }
            let id = self.prog.cx.inst(fid, vec![]);
            if let Err(e) = self.prog.ensure(id) {
                if !errors.iter().any(|x| x.pos == e.pos && x.es == e.es) {
                    errors.push(e);
                }
                self.prog.reset();
            }
        }
        errors.sort_by_key(|e| (e.pos.file, e.pos.line, e.pos.col));
        errors
    }
}
