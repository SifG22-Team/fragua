//! Comprueba la memoria: quién es dueño de cada valor, qué vistas siguen vivas y
//! qué se ha movido. No hay anotaciones de vida: cada función se resume sola
//! (de qué argumentos sale lo que devuelve) y quien la llama usa ese resumen.
//!
//! Reglas:
//!  1. Un valor tiene un solo dueño; al moverlo, el antiguo nombre deja de valer.
//!  2. Mientras una vista se vaya a usar, su dueño no se puede cambiar ni mover.
//!  3. Una vista no puede vivir más que su dueño.
//!  4. En una llamada, lo que se pasa con `mut` no puede aparecer en otro argumento.
use crate::bail;
use crate::check::*;
use crate::lexer::*;
use crate::parser::{Mode, Par, TypeE};
use crate::types::*;
use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;

/// De dónde sale una vista: variable raíz y campos hasta el dato.
#[derive(Clone, PartialEq, Debug)]
pub struct Org {
    root: u32,
    path: Vec<u32>,
    exact: bool,
}
const TEMP: u32 = 1 << 20;
/// Raíces de los parámetros: par = su memoria, impar = lo que mira por dentro.
const PARAM: u32 = 1 << 24;

type Orgs = Vec<Org>;

fn org(root: u32) -> Org {
    Org { root, path: vec![], exact: false }
}
fn add(a: &mut Orgs, b: &[Org]) -> bool {
    let n = a.len();
    for o in b {
        if !a.iter().any(|x| x.root == o.root && x.path == o.path) {
            a.push(Org { exact: false, ..o.clone() });
        }
    }
    a.len() != n
}
fn overlap(a: &[Org], b: &[Org]) -> Option<u32> {
    a.iter().find(|x| b.iter().any(|y| x.root == y.root && x.path.iter().zip(&y.path).all(|(p, q)| p == q))).map(|x| x.root)
}

/// Qué hace una función con las vistas de sus argumentos.
#[derive(Default, Debug, PartialEq)]
pub struct Summary {
    ret: Vec<u32>,
    /// (parámetro que guarda, de dónde sale lo guardado)
    adds: Vec<(usize, Vec<u32>)>,
}

impl Summary {
    fn join(&mut self, o: &Summary) {
        self.ret.extend(&o.ret);
        self.adds.extend(o.adds.iter().cloned());
    }
    /// Forma única, para poder comparar dos resúmenes.
    fn sort(&mut self) {
        self.ret.sort();
        self.ret.dedup();
        let mut by: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
        for (i, v) in self.adds.drain(..) {
            by.entry(i).or_default().extend(v);
        }
        for v in by.values_mut() {
            v.sort();
            v.dedup();
        }
        self.adds = by.into_iter().collect();
    }
}

#[derive(Clone, Default)]
struct State {
    moved: BTreeMap<u32, Pos>,
    dead: bool,
}
impl State {
    fn join(a: State, b: &State) -> State {
        match (a.dead, b.dead) {
            (true, _) => b.clone(),
            (_, true) => a,
            _ => {
                let mut a = a;
                a.moved.extend(b.moved.iter().map(|(k, v)| (*k, *v)));
                a
            }
        }
    }
}

#[derive(Default)]
struct LoopCx {
    /// Bloques abiertos al entrar.
    depth: usize,
    breaks: Vec<State>,
    conts: Vec<State>,
}
struct Place {
    orgs: Orgs,
    content: Orgs,
}
struct ArgInfo {
    mode: Mode,
    acc: Orgs,
    content: Orgs,
    writes: Orgs,
    pos: Pos,
}

/// Función ya comprobada, lista para generar código.
pub struct Checked {
    pub body: Rc<Body>,
    pub moved_ever: Vec<bool>,
}
pub enum Slot {
    /// A medias; el número es su puesto en `stack`.
    Busy(usize),
    /// Ya vista en esta vuelta de un ciclo de funciones que se llaman entre sí.
    Round(usize),
    Done(Rc<Checked>, Rc<Summary>),
}

/// Una función a medio comprobar.
struct Frame {
    id: usize,
    /// El puesto más bajo de cuyo resumen provisional depende: si no es el suyo, el
    /// ciclo lo cierra otra función.
    low: usize,
    cyclic: bool,
    members: Vec<(usize, Vec<bool>)>,
}

/// Las funciones recursivas empiezan con un resumen vacío y se repasan hasta que el
/// de todo el ciclo deja de crecer: así no hace falta suponer lo peor.
pub struct Program {
    pub cx: Cx,
    pub slots: Vec<Option<Slot>>,
    bodies: HashMap<usize, Rc<Body>>,
    guess: HashMap<usize, Rc<Summary>>,
    stack: Vec<Frame>,
    /// Veces que ha crecido algún resumen provisional.
    grown: usize,
}

impl Program {
    pub fn new(cx: Cx) -> Program {
        Program { cx, slots: vec![], bodies: HashMap::new(), guess: HashMap::new(), stack: vec![], grown: 0 }
    }
    /// Tras un error: lo que quedó a medias se podrá volver a intentar.
    pub fn reset(&mut self) {
        self.stack.clear();
        for s in &mut self.slots {
            if !matches!(s, Some(Slot::Done(..))) {
                *s = None;
            }
        }
    }
    /// Resumen de una función ya pasada por `ensure`, aunque sea provisional.
    fn summary(&mut self, id: usize) -> Option<Rc<Summary>> {
        let low = match self.slots.get(id)? {
            Some(Slot::Done(_, s)) => return Some(s.clone()),
            Some(Slot::Busy(d)) | Some(Slot::Round(d)) => *d,
            None => return None,
        };
        self.stack[low].cyclic = true;
        let top = self.stack.last_mut().unwrap();
        top.low = top.low.min(low);
        Some(self.guess.entry(id).or_default().clone())
    }

    /// Comprueba una instancia (y antes, las que llama).
    pub fn ensure(&mut self, id: usize) -> R<()> {
        if self.slots.len() <= id {
            self.slots.resize_with(id + 1, || None);
        }
        if self.slots[id].is_some() || self.cx.fns[self.cx.insts[id].fid].body.is_none() {
            return Ok(());
        }
        if id > 20_000 {
            let p = self.cx.fns[self.cx.insts[id].fid].pos;
            bail!(p, "esta función genérica se especializa sin fin", "this generic function is specialized endlessly");
        }
        let depth = self.stack.len();
        self.slots[id] = Some(Slot::Busy(depth));
        self.stack.push(Frame { id, low: depth, cyclic: false, members: vec![] });
        let body = match self.bodies.get(&id) {
            Some(b) => b.clone(),
            None => {
                let b = Rc::new(check_inst(&mut self.cx, id)?);
                self.bodies.insert(id, b.clone());
                b
            }
        };
        loop {
            let before = self.grown;
            let (s, moved) = self.flow(id, &body)?;
            let mut s = s;
            if let Some(g) = self.guess.get(&id) {
                s.join(g);
            }
            s.sort();
            if self.guess.get(&id).is_none_or(|g| **g != s) {
                self.grown += 1;
                self.guess.insert(id, Rc::new(s));
            }
            let f = self.stack.last_mut().unwrap();
            if f.low < depth {
                let f = self.stack.pop().unwrap();
                self.slots[id] = Some(Slot::Round(f.low));
                let up = self.stack.last_mut().unwrap();
                up.low = up.low.min(f.low);
                up.members.extend(f.members);
                up.members.push((id, moved));
                return Ok(());
            }
            if f.cyclic && self.grown != before {
                f.cyclic = false;
                for (m, _) in std::mem::take(&mut f.members) {
                    self.slots[m] = None;
                }
                continue;
            }
            let mut f = self.stack.pop().unwrap();
            f.members.push((f.id, moved));
            for (m, moved_ever) in f.members {
                let c = Checked { body: self.bodies.remove(&m).unwrap(), moved_ever };
                self.slots[m] = Some(Slot::Done(Rc::new(c), self.guess.remove(&m).unwrap()));
            }
            return Ok(());
        }
    }

    /// Una pasada por el cuerpo con los resúmenes que haya hasta ahora.
    fn flow(&mut self, id: usize, body: &Body) -> R<(Summary, Vec<bool>)> {
        let f = &self.cx.fns[self.cx.insts[id].fid];
        let (trusted, fpos) = (f.is_std, f.pos);
        let n = body.locals.len();
        let mut o = Own {
            p: self, b: body, holds: vec![vec![]; n], st: State::default(), scopes: vec![vec![]], pending: vec![],
            loops: vec![], moved_ever: vec![false; n], temps: vec![], trusted, exits: vec![], ret: vec![], first: vec![], base: vec![], log: vec![],
        };
        for (i, (m, l)) in body.params.iter().enumerate() {
            let t = body.locals[*l as usize].ty;
            let base = PARAM + 2 * i as u32;
            o.holds[*l as usize] = match o.p.cx.k(t).clone() {
                K::Ref(_) => vec![org(base)],
                // Un trozo de cosas que miran: una etiqueta para el trozo y otra para lo que miran ellas.
                K::Slice(u) if *m != Mode::Mut && o.p.cx.has_view(u) => vec![org(base)],
                _ if o.p.cx.has_view(t) => vec![org(base + 1)],
                _ => vec![],
            };
            o.scopes[0].push(*l);
        }
        for r in &body.requires {
            o.val(r)?;
        }
        for x in &body.olds {
            o.scoped(x, x.ord)?;
        }
        let r = o.val(&body.root)?;
        if !o.st.dead {
            o.escape(&r, fpos)?;
        }
        // Lo prometido se calcula al final, sea cual sea el sitio por el que se salga.
        for st in std::mem::take(&mut o.exits) {
            o.st = State::join(std::mem::take(&mut o.st), &st);
        }
        for e in &body.ensures {
            o.val(e)?;
        }
        // Resumen: lo devuelto y lo guardado, en función de los parámetros.
        let param_of = |r: u32| body.params.iter().position(|(_, l)| *l == r).map(|i| PARAM + 2 * i as u32);
        let to_params = |v: &Orgs| -> Vec<u32> { v.iter().filter_map(|x| if x.root >= PARAM { Some(x.root) } else { param_of(x.root) }).collect() };
        let mut s = Summary { ret: to_params(&o.ret), adds: vec![] };
        for (i, (m, l)) in body.params.iter().enumerate() {
            if *m == Mode::Mut {
                let own = PARAM + 2 * i as u32 + 1;
                let v: Vec<u32> = to_params(&o.holds[*l as usize]).into_iter().filter(|r| *r != own).collect();
                if !v.is_empty() {
                    s.adds.push((i, v));
                }
            }
        }
        Ok((s, o.moved_ever))
    }

    /// Instancia de una llamada hecha desde `b`.
    pub fn callee(&mut self, b: &Body, fid: usize, targs: &[Ty]) -> usize {
        let targs = targs.iter().map(|t| b.t(&mut self.cx, *t)).collect();
        self.cx.inst(fid, targs)
    }
}

struct Own<'a> {
    p: &'a mut Program,
    b: &'a Body,
    holds: Vec<Orgs>,
    st: State,
    scopes: Vec<Vec<u32>>,
    /// Vistas ya evaluadas que se usarán al completar la expresión en curso.
    pending: Vec<Orgs>,
    loops: Vec<LoopCx>,
    moved_ever: Vec<bool>,
    temps: Vec<Orgs>,
    trusted: bool,
    /// Qué se había movido en cada `return`.
    exits: Vec<State>,
    ret: Orgs,
    /// Primera variable de cada cierre abierto.
    first: Vec<u32>,
    /// Bloques abiertos al empezar cada uno de esos cierres.
    base: Vec<usize>,
    log: Vec<(Orgs, Orgs)>,
}

impl<'a> Own<'a> {
    fn t(&mut self, x: &X) -> Ty {
        self.b.t(&mut self.p.cx, x.ty)
    }
    fn lt(&self, l: u32) -> Ty {
        self.b.locals[l as usize].ty
    }
    fn name(&self, r: u32) -> &'static str {
        if r < TEMP { self.b.locals[r as usize].name } else { "" }
    }
    fn mutref(&self, l: u32) -> bool {
        self.b.locals[l as usize].wview || matches!(self.p.cx.k(self.lt(l)), K::RefMut(_))
    }
    fn content(&self, o: &Orgs) -> Orgs {
        let mut r = vec![];
        for x in o {
            if x.root >= PARAM {
                add(&mut r, &[org(x.root | 1)]);
            } else if x.root >= TEMP {
                add(&mut r, &self.temps[(x.root - TEMP) as usize]);
            } else {
                add(&mut r, &self.holds[x.root as usize]);
            }
        }
        r
    }
    fn live(&self, h: u32, now: u32) -> bool {
        let l = &self.b.locals[h as usize];
        l.last_use > now || (l.is_param && self.mutref(h) && self.first.last().is_none_or(|f| h < *f))
    }

    /// Comprueba un acceso a esa memoria en el instante `now`.
    fn access(&mut self, o: &Orgs, write: bool, now: u32, pos: Pos) -> R<()> {
        if let Some((r, w)) = self.log.last_mut() {
            add(if write { w } else { r }, o);
        }
        if self.trusted || self.st.dead {
            return Ok(());
        }
        for h in 0..self.holds.len() as u32 {
            if self.holds[h as usize].is_empty() || !(write || self.mutref(h)) || o.iter().any(|x| x.root == h) || !self.live(h, now) {
                continue;
            }
            if let Some(r) = overlap(o, &self.holds[h as usize]) {
                let (r, h, l) = (self.name(r), self.name(h), self.b.locals[h as usize].pos.line);
                if r.is_empty() {
                    continue;
                }
                if h.starts_with('$') {
                    bail!(pos, "no se puede tocar «{r}» mientras el bucle lo está recorriendo", "cannot touch `{r}` while the loop is iterating over it");
                }
                bail!(pos, "no se puede tocar «{r}» aquí: «{h}» (línea {l}) lo está mirando y se usa más abajo",
                    "cannot touch `{r}` here: `{h}` (line {l}) is viewing it and is used later");
            }
        }
        if write {
            if let Some(r) = self.pending.iter().find_map(|p| overlap(o, p)) {
                let r = self.name(r);
                bail!(pos, "no se puede cambiar «{r}» en mitad de una expresión que ya lo está usando", "cannot change `{r}` in the middle of an expression already using it");
            }
        }
        Ok(())
    }

    fn escape(&mut self, o: &Orgs, pos: Pos) -> R<()> {
        for x in o {
            let r = x.root;
            let outer = self.first.last().is_some_and(|f| r < *f);
            let ok = r >= PARAM || outer || (r < TEMP && self.b.locals[r as usize].is_param && self.mutref(r));
            if ok || self.trusted {
                continue;
            }
            if r >= TEMP {
                bail!(pos, "esto devuelve una vista de un valor temporal que desaparece: devuelve el valor entero o usa .to_string()/.clone()",
                    "this returns a view of a temporary that is gone: return the whole value or use .to_string()/.clone()");
            }
            let n = self.name(r);
            bail!(pos, "esto devuelve una vista de «{n}», que desaparece al acabar la función: devuelve el valor entero o usa .to_string()/.clone()",
                "this returns a view of `{n}`, which is gone when the function ends: return the whole value or use .to_string()/.clone()");
        }
        if self.first.is_empty() {
            let o = o.clone();
            add(&mut self.ret, &o);
        }
        Ok(())
    }

    fn end_scope(&mut self, res: &Orgs, now: u32, pos: Pos) -> R<()> {
        self.leave(self.scopes.len() - 1, res, now, pos)?;
        // Las variables del bloque ya no existen ni miran nada: si está dentro de un bucle, a la
        // vuelta se puede tocar lo que miraban.
        for l in self.scopes.pop().unwrap() {
            if let Some(h) = self.holds.get_mut(l as usize) {
                h.clear();
            }
        }
        Ok(())
    }

    /// Se sale de los bloques abiertos desde `from`, por su final o con return, break o
    /// continue: nada de lo que siga vivo puede mirar lo que se destruye.
    fn leave(&mut self, from: usize, res: &Orgs, now: u32, pos: Pos) -> R<()> {
        if self.trusted || self.st.dead {
            return Ok(());
        }
        let gone = self.scopes[from..].concat();
        for (i, &r) in gone.iter().enumerate() {
            let mut bad = if res.iter().any(|o| o.root == r) { Some("") } else { None };
            for h in 0..self.holds.len() as u32 {
                if h == r || !self.holds[h as usize].iter().any(|o| o.root == r) {
                    continue;
                }
                let at = gone.iter().position(|g| *g == h);
                if at.is_none() && self.live(h, now) {
                    bad = Some(self.name(h));
                } else if at.is_none_or(|a| a < i) {
                    // Se destruye después que `r`, y su drop podría mirarlo.
                    let t = self.lt(h);
                    if self.p.cx.drop_looks(t) {
                        let (h, r) = (self.name(h), if r >= TEMP { "" } else { self.name(r) });
                        if r.is_empty() {
                            bail!(pos, "el drop de «{h}» podría mirar un valor temporal que ya no existe: guárdalo antes en una variable",
                                "the drop of `{h}` could look at a temporary that is already gone: store it in a variable first");
                        }
                        bail!(pos, "«{r}» se destruye antes que «{h}», y el drop de «{h}» podría mirarlo: declara «{r}» primero",
                            "`{r}` is destroyed before `{h}`, whose drop could look at it: declare `{r}` first");
                    }
                }
            }
            if let Some(h) = bad {
                let h = if h.is_empty() || h.starts_with('$') { String::new() } else { format!(" («{h}»)") };
                if r >= TEMP {
                    bail!(pos, "aquí se guarda una vista{h} de un valor temporal que desaparece al acabar la línea: guárdalo antes en una variable",
                        "this keeps a view{h} of a temporary that is gone at the end of the line: store it in a variable first");
                }
                let n = self.name(r);
                if h.is_empty() {
                    bail!(pos, "esto es una vista de «{n}», que desaparece aquí: usa .to_string() o .clone() para quedarte con una copia",
                        "this is a view of `{n}`, which is gone after this point: use .to_string() or .clone() to keep a copy");
                }
                bail!(pos, "una vista{h} de «{n}» se usa después de que «{n}» desaparezca", "a view{h} of `{n}` is used after `{n}` is gone");
            }
        }
        Ok(())
    }

    /// Repite un cuerpo que puede ejecutarse muchas veces hasta que las vistas que guarda
    /// cada variable dejen de crecer (y al menos dos: la segunda ve lo que movió la primera).
    fn settle(&mut self, mut f: impl FnMut(&mut Self) -> R<()>) -> R<()> {
        let mut before: Option<Vec<Vec<(u32, Vec<u32>)>>> = None;
        loop {
            f(self)?;
            let real = |o: &Orgs| -> Vec<(u32, Vec<u32>)> {
                let mut v: Vec<_> = o.iter().filter(|x| x.root < TEMP || x.root >= PARAM).map(|x| (x.root, x.path.clone())).collect();
                v.sort();
                v
            };
            let now: Vec<_> = self.holds.iter().map(real).collect();
            if before.as_ref() == Some(&now) {
                return Ok(());
            }
            before = Some(now);
        }
    }

    fn temp(&mut self, content: Orgs) -> Org {
        let id = TEMP + self.temps.len() as u32;
        self.temps.push(content);
        self.scopes.last_mut().unwrap().push(id);
        Org { root: id, path: vec![], exact: true }
    }

    fn hold(&mut self, root: u32, o: &Orgs) {
        if root >= TEMP {
            if root < PARAM {
                let o = o.clone();
                add(&mut self.temps[(root - TEMP) as usize], &o);
            }
            return;
        }
        let old = self.holds[root as usize].clone();
        let o: Orgs = o.iter().filter(|x| x.root != root).cloned().collect();
        if add(&mut self.holds[root as usize], &o) && self.mutref(root) {
            for r in old {
                if r.root != root {
                    self.hold(r.root, &o);
                }
            }
        }
    }

    fn with<T>(&mut self, o: Orgs, f: impl FnOnce(&mut Self) -> R<T>) -> R<T> {
        self.pending.push(o);
        let r = f(self);
        self.pending.pop();
        r
    }

    /// Localiza un sitio sin leerlo todavía.
    fn place(&mut self, x: &X) -> R<Place> {
        match &x.k {
            XK::Local(l) => {
                self.alive(*l, x.pos)?;
                Ok(Place { orgs: vec![Org { root: *l, path: vec![], exact: true }], content: self.holds[*l as usize].clone() })
            }
            XK::Field(b, i) => {
                let mut p = self.place(b)?;
                for o in p.orgs.iter_mut().filter(|o| o.exact) {
                    o.path.push(*i);
                }
                Ok(p)
            }
            XK::Index(b, i) => {
                let t = self.t(b);
                let mut p = match self.p.cx.k(t) {
                    K::Slice(_) | K::Str => {
                        let o = self.val(b)?;
                        let mut content = self.content(&o);
                        add(&mut content, &o);
                        Place { orgs: o, content }
                    }
                    _ => self.place(b)?,
                };
                self.with(p.orgs.clone(), |s| s.val(i))?;
                for o in &mut p.orgs {
                    o.exact = false;
                }
                Ok(p)
            }
            XK::Deref(e) => {
                if let XK::AddrOf(p) = &e.k {
                    return self.place(p);
                }
                if let XK::Local(l) = &e.k {
                    if self.mutref(*l) {
                        self.alive(*l, x.pos)?;
                        return Ok(Place { orgs: vec![Org { root: *l, path: vec![], exact: true }], content: self.holds[*l as usize].clone() });
                    }
                }
                let o = self.val(e)?;
                let content = self.content(&o);
                Ok(Place { orgs: o, content })
            }
            _ => {
                let o = self.val(x)?;
                let t = self.temp(o.clone());
                Ok(Place { orgs: vec![t], content: o })
            }
        }
    }

    fn alive(&mut self, l: u32, pos: Pos) -> R<()> {
        if let (Some(p), false) = (self.st.moved.get(&l), self.st.dead) {
            let (n, line) = (self.name(l), p.line);
            if (p.line, p.col) >= (pos.line, pos.col) {
                bail!(pos, "«{n}» ya se había movido en la vuelta anterior del bucle: usa {n}.clone()", "`{n}` was already moved in the previous loop iteration: use {n}.clone()");
            }
            bail!(pos, "«{n}» ya no está: se movió en la línea {line}. Si necesitas las dos, usa {n}.clone() allí", "`{n}` is gone: it was moved on line {line}. If you need both, use {n}.clone() there");
        }
        Ok(())
    }

    fn is_place(x: &X) -> bool {
        matches!(x.k, XK::Local(_) | XK::Field(..) | XK::Index(..) | XK::Deref(_))
    }

    /// Mira un valor sin quedárselo.
    fn look(&mut self, x: &X) -> R<Place> {
        let p = self.place(x)?;
        self.access(&p.orgs, false, x.ord, x.pos)?;
        Ok(p)
    }

    /// Calcula un valor y se lo queda. Devuelve de dónde salen sus vistas.
    fn val(&mut self, x: &X) -> R<Orgs> {
        let ord = x.ord;
        Ok(match &x.k {
            XK::Int(_) | XK::Float(_) | XK::Bool(_) | XK::Char(_) | XK::Str(_) | XK::Unit | XK::Foreign(_) => vec![],
            XK::Local(l) if self.b.locals[*l as usize].wview => {
                let mut o = vec![org(*l)];
                add(&mut o, &self.holds[*l as usize].clone());
                o
            }
            _ if Self::is_place(x) => {
                let t = self.t(x);
                if self.p.cx.is_copy(t) {
                    let p = self.look(x)?;
                    if matches!(self.p.cx.k(t), K::Ptr(_)) {
                        let mut o = p.orgs;
                        add(&mut o, &p.content);
                        return Ok(o);
                    }
                    return Ok(if self.p.cx.has_view(t) { p.content } else { vec![] });
                }
                let XK::Local(l) = x.k else {
                    let p = self.look(x)?;
                    if self.trusted {
                        return Ok(p.content);
                    }
                    let n = p.orgs.first().map_or("", |o| if o.root < TEMP { self.name(o.root) } else { "" });
                    let of = if n.is_empty() { (String::new(), String::new()) } else { (format!(" de «{n}»"), format!(" out of `{n}`")) };
                    let (a, b) = of;
                    bail!(x.pos, "no se puede sacar este valor{a}, porque dejaría un hueco: usa .clone()", "cannot move this value{b}: it would leave a hole; use .clone()")
                };
                let p = self.place(x)?;
                if self.first.last().is_some_and(|f| l < *f) {
                    let n = self.name(l);
                    bail!(x.pos, "la función anónima no puede quedarse con «{n}»: usa {n}.clone()", "the closure cannot take `{n}`: use {n}.clone()");
                }
                self.access(&p.orgs, true, ord, x.pos)?;
                if !self.st.dead {
                    self.st.moved.insert(l, x.pos);
                }
                self.moved_ever[l as usize] = true;
                p.content
            }
            // Un trozo de `[]` no mira la memoria de nadie.
            XK::ToView(p) if matches!(&p.k, XK::List(v) if v.is_empty()) => {
                self.val(p)?;
                vec![]
            }
            XK::AddrOf(p) | XK::ToView(p) => {
                let write = matches!(self.p.cx.k(x.ty), K::RefMut(_));
                let (o, pos) = (p.ord, p.pos);
                let p = self.place(p)?;
                self.access(&p.orgs, write, o, pos)?;
                let mut o = p.orgs;
                add(&mut o, &p.content);
                o
            }
            XK::SliceRange(b, lo, hi, _) => {
                let o = self.val(b)?;
                self.with(o.clone(), |s| {
                    for e in lo.iter().chain(hi) {
                        s.val(e)?;
                    }
                    Ok(())
                })?;
                o
            }
            XK::Bin(_, a, b) => {
                self.val(a)?;
                self.val(b)?;
                vec![]
            }
            XK::Cmp(_, a, b) => {
                let p = self.look(a)?;
                self.with(p.orgs, |s| s.look(b))?;
                vec![]
            }
            XK::And(a, b) | XK::Or(a, b) => {
                self.val(a)?;
                let s = self.st.clone();
                self.scoped(b, b.ord)?;
                self.st = State::join(self.st.clone(), &s);
                vec![]
            }
            XK::Neg(a) | XK::Not(a) | XK::Cast(a, _) => {
                self.val(a)?;
                vec![]
            }
            XK::Quant(_, a) => {
                self.val(a)?;
                vec![]
            }
            XK::Discard(a) => {
                if Self::is_place(a) {
                    self.look(a)?;
                } else {
                    self.val(a)?;
                }
                vec![]
            }
            XK::Clone(a) => {
                let t = self.t(a);
                let p = self.look(a)?;
                if self.p.cx.has_view(t) { p.content } else { vec![] }
            }
            XK::Call { fid, targs, args } => {
                let id = self.p.callee(self.b, *fid, targs);
                self.p.ensure(id)?;
                let sum = self.p.summary(id);
                let par: Vec<Par> = self.p.cx.fns[*fid].params.iter().map(|p| if let TypeE::Fn(_, _, k) = p.ty { k } else { Par::No }).collect();
                self.call(args, sum, x, vec![], &par)?
            }
            XK::CallLocal(l, args) => {
                let c = self.holds[*l as usize].clone();
                self.call(args, None, x, c, &[])?
            }
            XK::Closure(_) => vec![],
            XK::Intrin(n, _, args) => {
                let mut os = vec![];
                for (i, a) in args.iter().enumerate() {
                    let t = self.t(a);
                    let own = *n == "__forget" || (*n == "__init" && i == 1) || self.p.cx.is_copy(t);
                    if *n == "__init" && i == 0 {
                        let p = self.place(a)?;
                        os.push(p.orgs);
                        continue;
                    }
                    os.push(if own { self.val(a)? } else { self.place(a)?.content });
                }
                match *n {
                    "__init" => {
                        let o = os.pop().unwrap();
                        for r in &os[0] {
                            self.hold(r.root, &o);
                        }
                        vec![]
                    }
                    _ => {
                        let t = self.t(x);
                        if self.p.cx.has_view(t) || matches!(self.p.cx.k(t), K::Ptr(_)) { os.concat() } else { vec![] }
                    }
                }
            }
            XK::Make(_, fs) => self.many(fs.iter().map(|f| &f.1))?,
            XK::List(v) => self.many(v.iter())?,
            XK::Fmt(p) | XK::Panic(p) | XK::Print { parts: p, .. } => {
                for q in p {
                    if let FP::Val(x, _) = q {
                        self.look(x)?;
                    }
                }
                if matches!(x.k, XK::Panic(_)) {
                    self.st.dead = true;
                }
                vec![]
            }
            XK::If(c, a, b) => {
                self.scoped(c, c.ord)?;
                let s = self.st.clone();
                let mut o = self.scoped(a, a.ord)?;
                let s1 = std::mem::replace(&mut self.st, s);
                if let Some(b) = b {
                    let p = self.scoped(b, b.ord)?;
                    add(&mut o, &p);
                }
                self.st = State::join(s1, &self.st);
                o
            }
            XK::Match { scrut, mode, arms } => self.match_(scrut, *mode, arms, ord)?,
            XK::LetPat { pat, init, els } => {
                let o = self.val(init)?;
                if let Some(e) = els {
                    let s = self.st.clone();
                    self.scoped(e, e.ord)?;
                    self.st = s;
                }
                let n = self.scopes.len();
                self.bind(pat, &o, &o, n - 2)?;
                vec![]
            }
            XK::Let(l, init) => {
                let o = self.val(init)?;
                let n = self.scopes.len();
                self.scopes[n - 2].push(*l);
                self.declare(*l, o);
                vec![]
            }
            XK::Block(st, tail) => {
                self.scopes.push(vec![]);
                for s in st {
                    self.scoped(s, s.ord)?;
                }
                let o = match tail {
                    Some(t) => self.scoped(t, t.ord)?,
                    None => vec![],
                };
                self.end_scope(&o, ord, tail.as_ref().map_or(x.pos, |t| t.pos))?;
                o
            }
            XK::While(c, b) => {
                self.looped(|s| {
                    s.scoped(c, c.ord)?;
                    let st = s.st.clone();
                    s.loops.last_mut().unwrap().breaks.push(st);
                    s.scoped(b, b.ord).map(|_| ())
                })?;
                vec![]
            }
            XK::Loop(b) => {
                self.looped(|s| s.scoped(b, b.ord).map(|_| ()))?;
                vec![]
            }
            XK::ForRange { lo, hi, body, var, .. } => {
                self.val(lo)?;
                self.val(hi)?;
                self.looped(|s| {
                    let st = s.st.clone();
                    s.loops.last_mut().unwrap().breaks.push(st);
                    s.scopes.push(vec![*var]);
                    s.scoped(body, body.ord)?;
                    s.end_scope(&vec![], ord, x.pos)
                })?;
                vec![]
            }
            XK::ForEach { seq, init, elem, body } => {
                let o = self.val(init)?;
                if self.b.locals[*seq as usize].wview {
                    self.access(&o, true, init.ord, init.pos)?;
                }
                self.holds[*seq as usize] = o.clone();
                let t = self.lt(*elem);
                let mut eo = if self.p.cx.has_view(t) { o.clone() } else { vec![] };
                // Si se recorre por valor, el elemento mira lo que miraban ellos, no la lista.
                let st = self.t(init);
                let el = match self.p.cx.k(st).clone() {
                    K::Slice(u) => Some(u),
                    K::Adt(d, a) if d == self.p.cx.list => Some(a[0]),
                    _ => None,
                };
                let by_value = !matches!(self.p.cx.k(t), K::Ref(_)) || el == Some(t);
                if self.p.cx.is_copy(t) && by_value && !eo.is_empty() {
                    let c = self.content(&o);
                    eo = if c.is_empty() { o.clone() } else { c };
                }
                self.looped(|s| {
                    let st = s.st.clone();
                    s.loops.last_mut().unwrap().breaks.push(st);
                    s.scopes.push(vec![*elem]);
                    s.declare(*elem, eo.clone());
                    s.scoped(body, body.ord)?;
                    s.end_scope(&vec![], ord, x.pos)
                })?;
                // Ya no la recorre nadie.
                self.holds[*seq as usize].clear();
                vec![]
            }
            XK::Assign(l, r) => {
                let o = self.val(r)?;
                self.pending.push(o.clone());
                let p = if let XK::Local(v) = &l.k {
                    self.st.moved.remove(v);
                    self.place(l)?
                } else {
                    self.place(l)?
                };
                self.pending.pop();
                self.access(&p.orgs, true, ord, x.pos)?;
                for q in &p.orgs {
                    self.hold(q.root, &o);
                }
                vec![]
            }
            XK::OpAssign(_, l, r) => {
                self.val(r)?;
                let p = self.place(l)?;
                self.access(&p.orgs, true, ord, x.pos)?;
                vec![]
            }
            XK::Return(v) => {
                if let Some(v) = v {
                    let o = self.val(v)?;
                    if !self.st.dead {
                        self.escape(&o, v.pos)?;
                    }
                }
                // Al salir de la función solo quedan vivos los parámetros `mut`.
                let (from, now) = self.base.last().map_or((0, u32::MAX), |b| (*b, ord));
                self.leave(from, &vec![], now, x.pos)?;
                if self.first.is_empty() && !self.st.dead {
                    self.exits.push(self.st.clone());
                }
                self.st.dead = true;
                vec![]
            }
            XK::Break | XK::Continue => {
                self.leave(self.loops.last().unwrap().depth, &vec![], ord, x.pos)?;
                let st = std::mem::take(&mut self.st);
                let l = self.loops.last_mut().unwrap();
                if matches!(x.k, XK::Break) { l.breaks.push(st) } else { l.conts.push(st) }
                self.st.dead = true;
                vec![]
            }
            XK::Local(_) | XK::Field(..) | XK::Index(..) | XK::Deref(_) => unreachable!(),
        })
    }

    fn declare(&mut self, l: u32, o: Orgs) {
        self.st.moved.remove(&l);
        let t = self.lt(l);
        let keep = self.p.cx.has_view(t) || matches!(self.p.cx.k(t), K::Ptr(_));
        self.holds[l as usize] = if keep { o.into_iter().map(|o| Org { exact: false, ..o }).collect() } else { vec![] };
    }

    /// Valor con su propio ámbito de temporales.
    fn scoped(&mut self, x: &X, now: u32) -> R<Orgs> {
        self.scopes.push(vec![]);
        let o = self.val(x)?;
        self.end_scope(&o, now, x.pos)?;
        Ok(o)
    }

    fn many<'x>(&mut self, xs: impl Iterator<Item = &'x X>) -> R<Orgs> {
        let n = self.pending.len();
        let mut o = vec![];
        for x in xs {
            let p = self.val(x)?;
            add(&mut o, &p);
            self.pending.push(p);
        }
        self.pending.truncate(n);
        Ok(o)
    }

    /// Recorre el cuerpo dos veces: la segunda ve lo que dejó la primera.
    fn looped(&mut self, f: impl Fn(&mut Self) -> R<()>) -> R<()> {
        self.loops.push(LoopCx { depth: self.scopes.len(), ..LoopCx::default() });
        let entry = self.st.clone();
        self.settle(|o| {
            f(o)?;
            let conts = std::mem::take(&mut o.loops.last_mut().unwrap().conts);
            let mut s = std::mem::take(&mut o.st);
            for c in &conts {
                s = State::join(s, c);
            }
            o.st = State::join(s, &entry);
            Ok(())
        })?;
        let l = self.loops.pop().unwrap();
        let mut s = State { dead: true, ..State::default() };
        for b in &l.breaks {
            s = State::join(s, b);
        }
        self.st = s;
        Ok(())
    }

    /// Una variable del patrón que se queda con una parte (no una copia ni una vista).
    fn takes(&mut self, p: &TP) -> Option<u32> {
        match &p.k {
            TPK::Bind(l) => {
                let t = self.lt(*l);
                let looks = matches!(self.p.cx.k(t), K::Ref(_) | K::RefMut(_));
                (!looks && !self.p.cx.is_copy(t)).then_some(*l)
            }
            TPK::Variant(_, v) => v.iter().find_map(|p| self.takes(p)),
            _ => None,
        }
    }

    fn bind(&mut self, p: &TP, orgs: &Orgs, content: &Orgs, scope: usize) -> R<()> {
        match &p.k {
            TPK::Bind(l) => {
                let t = self.lt(*l);
                let mut o = content.clone();
                if matches!(self.p.cx.k(t), K::Ref(_) | K::RefMut(_)) {
                    add(&mut o, orgs);
                }
                self.scopes[scope].push(*l);
                self.declare(*l, o);
            }
            TPK::Variant(_, v) => {
                let t = self.b.t(&mut self.p.cx, p.ty);
                if !self.trusted && self.p.cx.user_method(t, "drop").is_some() {
                    if let Some(l) = self.takes(p) {
                        let (n, t) = (self.name(l), self.p.cx.show(t));
                        bail!(self.b.locals[l as usize].pos, "no se puede sacar «{n}» de {t}, porque tiene su propio drop: guárdalo en una variable y míralo con match, o usa .clone()",
                            "cannot take `{n}` out of {t}, which has its own drop: store it in a variable and look at it with match, or use .clone()");
                    }
                }
                for p in v {
                    self.bind(p, orgs, content, scope)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn match_(&mut self, scrut: &X, mode: Mode, arms: &[TArm], ord: u32) -> R<Orgs> {
        let p = if mode == Mode::Move {
            let o = self.val(scrut)?;
            Place { orgs: vec![], content: o }
        } else {
            let p = self.place(scrut)?;
            self.access(&p.orgs, mode == Mode::Mut, scrut.ord, scrut.pos)?;
            p
        };
        let entry = self.st.clone();
        let mut out = State { dead: true, ..State::default() };
        let mut o = vec![];
        for a in arms {
            self.st = entry.clone();
            self.scopes.push(vec![]);
            let n = self.scopes.len();
            self.bind(&a.pat, &p.orgs, &p.content, n - 1)?;
            if let Some(g) = &a.guard {
                let before = self.st.moved.clone();
                self.with(p.orgs.clone(), |s| s.scoped(g, g.ord))?;
                // Lo propio de la condición (por ejemplo de un «?») sí puede moverse.
                if self.st.moved.keys().any(|k| !before.contains_key(k) && self.scopes.iter().flatten().any(|l| l == k)) {
                    bail!(g.pos, "la condición de una rama no puede mover valores", "a guard cannot move values");
                }
            }
            let r = self.scoped(&a.body, a.body.ord)?;
            self.end_scope(&r, a.body.ord.max(ord - 1), a.body.pos)?;
            add(&mut o, &r);
            out = State::join(out, &self.st);
        }
        self.st = out;
        Ok(o)
    }

    fn closure(&mut self, i: usize) -> R<ArgInfo> {
        let c = &self.b.closures[i];
        self.log.push((vec![], vec![]));
        self.first.push(c.first);
        self.base.push(self.scopes.len());
        let saved_loops = std::mem::take(&mut self.loops);
        let mut result = vec![];
        self.scopes.push(vec![]);
        let entry = self.st.clone();
        self.settle(|s| {
            for (_, l) in &c.params {
                let t = s.lt(*l);
                let o = if s.p.cx.has_view(t) { vec![s.temp(vec![])] } else { vec![] };
                let top = s.scopes.last_mut().unwrap();
                if !top.contains(l) {
                    top.push(*l);
                }
                s.declare(*l, o);
            }
            result = s.scoped(&c.body, c.body.ord)?;
            s.st = entry.clone();
            Ok(())
        })?;
        // Lo que devuelve puede mirar sus parámetros o variables de fuera, no las suyas.
        let ps: Vec<u32> = c.params.iter().flat_map(|(_, l)| self.holds[*l as usize].iter().map(|o| o.root)).collect();
        let r: Orgs = result.into_iter().filter(|o| !ps.contains(&o.root)).collect();
        self.escape(&r, c.body.pos)?;
        self.end_scope(&vec![], c.body.ord, c.body.pos)?;
        self.loops = saved_loops;
        self.first.pop();
        self.base.pop();
        let (reads, writes) = self.log.pop().unwrap();
        let outer = |v: Orgs| -> Orgs { v.into_iter().filter(|o| o.root < c.first || o.root >= PARAM).collect() };
        let (mut acc, writes) = (outer(reads), outer(writes));
        let mut content = vec![];
        for l in &c.captures {
            add(&mut content, &self.holds[*l as usize].clone());
            add(&mut content, &[org(*l)]);
        }
        for l in &c.captures {
            add(&mut acc, &self.holds[*l as usize].clone());
        }
        if let Some((r, w)) = self.log.last_mut() {
            add(r, &acc);
            add(w, &writes);
        }
        Ok(ArgInfo { mode: Mode::Read, acc, content, writes, pos: c.body.pos })
    }

    /// Lo que va a otro hilo no puede cambiar nada que otro hilo esté usando. Como toda
    /// escritura pasa por `access`, basta con mirar qué escribe la función anónima.
    fn threads(&mut self, a: &X, info: &ArgInfo, par: Par) -> R<()> {
        let fns: Vec<u32> = match a.k {
            XK::Closure(i) => self.b.closures[i].captures.clone(),
            XK::Local(l) => vec![l],
            _ => vec![],
        };
        for l in fns {
            let v = &self.b.locals[l as usize];
            if matches!(self.p.cx.k(v.ty), K::Closure(_)) && v.par != Par::Many {
                let n = v.name;
                bail!(a.pos, "«{n}» se ejecutaría en varios hilos y podría cambiar variables de fuera: declárala como «{n}: par fn(...)»",
                    "`{n}` would run on several threads and could change outer variables: declare it as `{n}: par fn(...)`");
            }
        }
        if let (Par::Many, Some(w)) = (par, info.writes.first()) {
            let n = self.name(w.root);
            bail!(a.pos, "esta función se ejecuta en varios hilos a la vez y todos cambiarían «{n}»: haz que devuelva su parte y júntalas después (par_map, par_fold)",
                "this function runs on several threads at once and all of them would change `{n}`: return each part and join them afterwards (par_map, par_fold)");
        }
        Ok(())
    }

    fn call(&mut self, args: &[(Mode, X)], sum: Option<Rc<Summary>>, x: &X, extra: Orgs, par: &[Par]) -> R<Orgs> {
        let n = self.pending.len();
        let mut infos: Vec<ArgInfo> = vec![];
        for (m, a) in args {
            let t = self.t(a);
            let info = if let XK::Closure(i) = a.k {
                self.closure(i)?
            } else if *m == Mode::Mut {
                let p = match &a.k {
                    XK::ToView(b) => self.place(b)?,
                    XK::SliceRange(b, ..) if matches!(b.k, XK::ToView(_)) => {
                        let XK::ToView(i) = &b.k else { unreachable!() };
                        self.val(a)?;
                        self.place(i)?
                    }
                    XK::SliceRange(..) => Place { orgs: self.val(a)?, content: vec![] },
                    XK::Local(l) if self.b.locals[*l as usize].wview => Place { orgs: vec![org(*l)], content: self.holds[*l as usize].clone() },
                    _ => self.place(a)?,
                };
                self.access(&p.orgs, true, a.ord, a.pos)?;
                ArgInfo { mode: *m, writes: p.orgs.clone(), acc: p.orgs, content: p.content, pos: a.pos }
            } else if *m == Mode::Move || self.p.cx.is_copy(t) {
                let o = self.val(a)?;
                let content = match self.p.cx.k(t).clone() {
                    K::Slice(u) if self.p.cx.has_view(u) => self.content(&o),
                    _ => o.clone(),
                };
                ArgInfo { mode: *m, acc: o, content, writes: vec![], pos: a.pos }
            } else {
                let p = self.look(a)?;
                let mut acc = p.orgs;
                let c = p.content.clone();
                add(&mut acc, &c);
                ArgInfo { mode: *m, acc, content: p.content, writes: vec![], pos: a.pos }
            };
            if let (false, Some(k @ (Par::Once | Par::Many))) = (self.trusted, par.get(infos.len())) {
                self.threads(a, &info, *k)?;
            }
            self.pending.push(info.acc.clone());
            infos.push(info);
        }
        self.pending.truncate(n);
        if !self.trusted && !self.st.dead {
            for (i, a) in infos.iter().enumerate() {
                for (j, b) in infos.iter().enumerate() {
                    if i != j {
                        if let Some(r) = overlap(&a.writes, &b.acc) {
                            let r = self.name(r);
                            bail!(if b.mode == Mode::Mut { a.pos } else { b.pos }, "«{r}» se pasa para cambiarlo y a la vez se usa en otro argumento",
                                "`{r}` is passed to be changed while another argument also uses it");
                        }
                    }
                }
                // Lo que se cambia no puede estar siendo mirado por algo que se use después.
                if a.mode == Mode::Mut {
                    let w = a.writes.clone();
                    self.access(&w, true, x.ord, a.pos)?;
                }
            }
        }
        let pick = |rs: &[u32]| -> Orgs {
            let mut o = vec![];
            for r in rs {
                let i = &infos[((r - PARAM) / 2) as usize];
                add(&mut o, if r % 2 == 0 { &i.acc } else { &i.content });
            }
            o
        };
        let all: Vec<u32> = (0..2 * infos.len() as u32).map(|i| PARAM + i).collect();
        match &sum {
            Some(s) => {
                for (i, src) in &s.adds {
                    let o = pick(src);
                    for r in &infos[*i].acc {
                        self.hold(r.root, &o);
                    }
                }
            }
            None => {
                for (i, a) in infos.iter().enumerate() {
                    let t = self.t(&args[i].1);
                    if a.mode == Mode::Mut && self.p.cx.has_view(t) {
                        let rest: Vec<u32> = all.iter().copied().filter(|r| (r - PARAM) / 2 != i as u32).collect();
                        let mut o = pick(&rest);
                        add(&mut o, &extra);
                        for r in &a.acc {
                            self.hold(r.root, &o);
                        }
                    }
                }
            }
        }
        if self.t(x) == NEVER {
            self.st.dead = true;
        }
        let t = self.t(x);
        if !self.p.cx.has_view(t) && !matches!(self.p.cx.k(t), K::Ptr(_)) {
            return Ok(vec![]);
        }
        let mut o = match &sum {
            Some(s) => pick(&s.ret),
            None => pick(&all),
        };
        add(&mut o, &extra);
        Ok(o)
    }
}
