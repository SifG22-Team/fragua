//! Descubre lo que un struct cumple siempre, sin que nadie lo escriba.
//!
//! De cada struct del programa se proponen condiciones sencillas sobre sus campos. Se dan todas por
//! buenas a la vez y se intenta demostrar que se cumplen en cada sitio que crea o cambia uno de esos
//! struct. Las que fallan en alguno se quitan y se vuelve a empezar, porque quizá sostenían a otras.
//! Cuando ya no cae ninguna, lo que queda se cumple siempre: la primera vez que dejara de cumplirse
//! tendría que ser en uno de esos sitios, y hasta entonces todo lo supuesto era verdad.
//!
//! Vale para los valores que puede crear este programa, no para cualquiera que se pudiera escribir.
use crate::front::{self, Front};
use crate::lexer::*;
use crate::parser::*;
use crate::prove::{self, Known};
use std::path::Path;

/// Un struct y lo que se supone de él.
pub type Guess = (Name, Vec<String>);

/// El mismo programa con lo descubierto puesto, lo ya demostrado con ello, y qué es. None si no hay
/// nada que suponer o no ha quedado nada en pie.
pub fn discover(f: &Front, path: &Path, read: &dyn Fn(&Path) -> Option<String>) -> Option<(Front, Known, Vec<Guess>)> {
    let mut all = candidates(f);
    let mut known = Known::default();
    for _ in 0..30 {
        all.retain(|g| !g.1.is_empty());
        if all.is_empty() {
            return None;
        }
        let mut f = front::load_with(path, read, false, &all).ok()?;
        let errors = f.check_all();
        let fallen = if f.prog.cx.lent.is_empty() && errors.is_empty() { prove::fallen(&mut f.prog, &mut known, f.first_user_fn)? } else { vec![] };
        // Lo que se presta para cambiarlo sin que se vea dónde no se puede seguir.
        let lent = std::mem::take(&mut f.prog.cx.lent);
        if !lent.is_empty() {
            all.retain(|g| !lent.contains(&g.0));
        } else if !errors.is_empty() {
            return None;
        } else if fallen.is_empty() {
            return Some((f, known, all));
        }
        for g in &mut all {
            let mut i = 0;
            g.1.retain(|_| {
                i += 1;
                !fallen.contains(&(g.0, i - 1))
            });
        }
        known.again();
    }
    None
}

/// Lo que merece la pena suponer de cada struct: cómo se comparan sus números entre sí, con los
/// tamaños de sus listas y textos, y con los números que el programa pone a su lado. Que una lista nunca
/// está vacía no se propone: casi siempre es casualidad de los datos de muestra, y taparía el aviso de
/// qué pasa cuando lo está.
fn candidates(f: &Front) -> Vec<Guess> {
    let cx = &f.prog.cx;
    let mine = |file: u16| f.src.names.get(file as usize).is_some_and(|n| !n.starts_with("std/"));
    let mut out = vec![];
    for (i, d) in cx.adts.iter().enumerate().skip(cx.std_adts) {
        // Los que cruzan a C pueden cambiar allí.
        if d.is_enum || d.law.is_some() || !mine(d.pos.file) || cx.c_adts.contains(&(i as u32)) {
            continue;
        }
        let (mut ints, mut lists, mut texts) = (vec![], vec![], vec![]);
        for (n, t) in &d.variants[0].1 {
            match t {
                TypeE::Name(_, t @ ("int" | "i64" | "i32" | "i16" | "i8" | "u64" | "u32" | "u16" | "u8" | "byte"), _) => ints.push((*n, *t)),
                TypeE::Name(_, "str" | "String", _) => texts.push(*n),
                TypeE::Name(_, "List", a) => lists.push((*n, matches!(a.as_slice(), [TypeE::Name(_, "int", _)]))),
                TypeE::Slice(a) => lists.push((*n, matches!(**a, TypeE::Name(_, "int", _)))),
                _ => {}
            }
        }
        let mut v: Vec<String> = vec![];
        for (n, t) in ints.iter().take(6) {
            if !t.starts_with(['u', 'b']) {
                v.push(format!("{n} >= 0"));
            }
            v.push(format!("{n} > 0"));
            for c in near(f, n) {
                v.push(format!("{n} <= {c}"));
                v.push(format!("{n} < {c}"));
            }
            if matches!(*t, "int" | "i64") {
                for l in lists.iter().map(|l| l.0).chain(texts.iter().copied()).take(4) {
                    v.extend(["<=", "<", "=="].map(|op| format!("{n} {op} {l}.len()")));
                }
                v.extend(texts.iter().take(3).map(|l| format!("{l}.is_boundary({n})")));
            }
        }
        if ints.len() < 5 {
            for (a, t) in &ints {
                v.extend(ints.iter().filter(|b| b.0 != *a && b.1 == *t).flat_map(|b| ["<=", "<"].map(|op| format!("{a} {op} {}", b.0))));
            }
        }
        for (i, (l, nums)) in lists.iter().enumerate().take(4) {
            v.extend(lists.iter().skip(i + 1).take(3).map(|m| format!("{l}.len() == {}.len()", m.0)));
            if *nums {
                v.push(format!("all x in {l} {{ x >= 0 }}"));
                v.extend(lists.iter().filter(|m| m.0 != *l).take(2).map(|m| format!("all x in {l} {{ x < {}.len() }}", m.0)));
            }
        }
        v.truncate(48);
        out.push((d.name, v));
    }
    out
}
/// Los números que hay en el programa justo detrás de ese nombre: `hora < 24`, `minuto: 59`.
fn near(f: &Front, name: Name) -> Vec<u128> {
    let mut out: Vec<u128> = vec![];
    for (i, (n, text)) in f.src.names.iter().zip(&f.src.texts).enumerate() {
        if n.starts_with("std/") {
            continue;
        }
        let Ok(t) = Lexer::new(text, i as u16).all() else { continue };
        for (k, w) in t.iter().enumerate().filter(|w| w.1.t == Tok::Ident(name)) {
            for x in t[k + 1..].iter().take(6).take_while(|x| x.pos.line == w.pos.line) {
                if let Tok::Int(c) = x.t {
                    let c = c as u128;
                    if c > 0 && c < 1 << 31 && !out.contains(&c) {
                        out.push(c);
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out.truncate(5);
    out
}
