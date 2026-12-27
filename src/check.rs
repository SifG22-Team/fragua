//! Comprueba los tipos de una función ya especializada y produce el árbol tipado.
//!
//! Invariante: ninguna expresión devuelta por `expr` tiene tipo referencia; las
//! vistas se siguen solas (`Deref`) y se vuelven a tomar (`AddrOf`) donde haga falta.
use crate::bail;
use crate::lexer::*;
use crate::parser::*;
use crate::types::*;
use std::collections::HashMap;
use std::rc::Rc;

pub struct X {
    pub k: XK,
    pub ty: Ty,
    pub pos: Pos,
    pub ord: u32,
}
pub type BX = Box<X>;

pub enum FP {
    Lit(Rc<str>),
    Val(X, String),
}

pub enum XK {
    Int(i128),
    Float(f64),
    Bool(bool),
    Char(u32),
    Str(Rc<str>),
    Unit,
    Local(u32),
    Field(BX, u32),
    Index(BX, BX),
    Deref(BX),
    AddrOf(BX),
    ToView(BX),
    SliceRange(BX, Option<BX>, Option<BX>, bool),
    Bin(&'static str, BX, BX),
    Cmp(&'static str, BX, BX),
    And(BX, BX),
    Or(BX, BX),
    Neg(BX),
    Not(BX),
    Cast(BX, bool),
    Call { fid: usize, targs: Vec<Ty>, args: Vec<(Mode, X)> },
    CallLocal(u32, Vec<(Mode, X)>),
    Closure(usize),
    Intrin(Name, Ty, Vec<X>),
    Clone(BX),
    Make(u32, Vec<(u32, X)>),
    List(Vec<X>),
    Fmt(Vec<FP>),
    Print { parts: Vec<FP>, err: bool, nl: bool },
    Panic(Vec<FP>),
    If(BX, BX, Option<BX>),
    Match { scrut: BX, mode: Mode, arms: Vec<TArm> },
    LetPat { pat: TP, init: BX, els: Option<BX> },
    Block(Vec<X>, Option<BX>),
    While(BX, BX),
    Loop(BX),
    ForRange { var: u32, lo: BX, hi: BX, incl: bool, body: BX },
    ForEach { seq: u32, init: BX, elem: u32, body: BX },
    /// `all` o, con `true`, `any`. Dentro va el bucle que lo calcula (ver `quant`).
    Quant(bool, Rc<X>),
    Let(u32, BX),
    Assign(BX, BX),
    OpAssign(&'static str, BX, BX),
    Return(Option<BX>),
    Break,
    Continue,
    Discard(BX),
    /// La función de C con ese nombre, con los parámetros de la función donde está.
    Foreign(Name),
}

pub struct TArm {
    pub pat: TP,
    pub guard: Option<X>,
    pub body: X,
}
pub struct TP {
    pub k: TPK,
    pub ty: Ty,
}
pub enum TPK {
    Wild,
    Bind(u32),
    Int(i128),
    Range(i128, i128),
    Str(Rc<str>),
    Variant(u32, Vec<TP>),
    Or(Vec<TP>),
}

pub struct Local {
    pub name: Name,
    pub ty: Ty,
    pub mutable: bool,
    /// Trozo de lista recibido con `mut`: se puede escribir a través de él.
    pub wview: bool,
    pub pos: Pos,
    pub last_use: u32,
    pub is_param: bool,
    /// Si es una función recibida: cómo se puede ejecutar.
    pub par: Par,
}

#[derive(Clone, Copy, PartialEq)]
enum VK {
    Any,
    /// Número entero escrito tal cual: también puede acabar siendo decimal.
    Lit,
    Int,
    Float,
    CharLit,
}
struct Var {
    to: Option<Ty>,
    k: VK,
    pos: Pos,
}

pub struct ClosureBody {
    pub gid: u32,
    pub params: Vec<(Mode, u32)>,
    pub body: X,
    pub captures: Vec<u32>,
    pub first: u32,
    pub ret: Ty,
}

pub struct Body {
    pub locals: Vec<Local>,
    pub params: Vec<(Mode, u32)>,
    pub ret: Ty,
    pub root: X,
    pub requires: Vec<X>,
    pub ensures: Vec<X>,
    pub result: Option<u32>,
    /// Lo que valía algo al entrar: cada `old(…)` de lo prometido, como un `let`.
    pub olds: Vec<X>,
    pub closures: Vec<ClosureBody>,
    /// Campos que se leen entre dos cambios seguidos de un struct, cuando lo que cumple siempre
    /// puede no cumplirse todavía (ver `together`).
    pub loose: std::collections::HashSet<u32>,
    vars: Vec<Var>,
}

impl Body {
    /// Tipo definitivo, sin incógnitas.
    pub fn t(&self, cx: &mut Cx, t: Ty) -> Ty {
        full(cx, &self.vars, t)
    }
}

fn shallow(cx: &Cx, vars: &[Var], mut t: Ty) -> Ty {
    while let K::Var(v) = cx.k(t) {
        match vars[*v as usize].to {
            Some(u) => t = u,
            None => break,
        }
    }
    t
}
fn full(cx: &mut Cx, vars: &[Var], t: Ty) -> Ty {
    let t = shallow(cx, vars, t);
    let k = match cx.k(t).clone() {
        K::Slice(a) => K::Slice(full(cx, vars, a)),
        K::Ptr(a) => K::Ptr(full(cx, vars, a)),
        K::Ref(a) => K::Ref(full(cx, vars, a)),
        K::RefMut(a) => K::RefMut(full(cx, vars, a)),
        K::Adt(d, v) if !v.is_empty() => K::Adt(d, v.into_iter().map(|a| full(cx, vars, a)).collect()),
        K::Tuple(v) if !v.is_empty() => K::Tuple(v.into_iter().map(|a| full(cx, vars, a)).collect()),
        _ => return t,
    };
    cx.mk(k)
}

struct Ck<'a> {
    cx: &'a mut Cx,
    env: Vec<(Name, Ty)>,
    is_std: bool,
    locals: Vec<Local>,
    scopes: Vec<Vec<(Name, u32)>>,
    vars: Vec<Var>,
    ret: Ty,
    loops: Vec<bool>,
    ord: u32,
    uses: Vec<(u32, u32)>,
    closures: Vec<ClosureBody>,
    /// Cierres abiertos: primera variable propia y lo que capturan de fuera.
    open: Vec<(u32, Vec<u32>)>,
    fnsigs: HashMap<u32, (Vec<(Mode, Ty)>, Ty)>,
    const_depth: u32,
    /// Para los editores: nombres vistos, y dónde está escrito el de la próxima llamada.
    seen: Vec<(Pos, Seen)>,
    /// Los números de los patrones: tienen que caber en el tipo de lo que se mira.
    nums: Vec<(Pos, i128, Ty)>,
    at: Option<Pos>,
    targs: Vec<Ty>,
    /// Dentro de un `ensures`: los `old(…)` encontrados.
    olds: Option<Vec<X>>,
    /// Comprobaciones de un struct que está en una variable: cuál, y de qué tipo.
    promises: HashMap<u32, (u32, Ty)>,
    loose: std::collections::HashSet<u32>,
}
enum Seen {
    Local(u32),
    Fn(usize),
    Field(Name, Ty, Pos),
}

pub fn check_inst(cx: &mut Cx, id: usize) -> R<Body> {
    let (fid, targs) = (cx.insts[id].fid, cx.insts[id].targs.clone());
    let d = cx.fns[fid].clone();
    let env: Vec<_> = d.generics.iter().copied().zip(targs.iter().copied()).collect();
    let mut c = Ck {
        cx, env, is_std: d.is_std, locals: vec![], scopes: vec![vec![]], vars: vec![], ret: UNIT, loops: vec![],
        ord: 0, uses: vec![], closures: vec![], open: vec![], fnsigs: HashMap::new(), const_depth: 0,
        seen: vec![], nums: vec![], at: None, targs, olds: None, promises: HashMap::new(), loose: Default::default(),
    };
    let r = check_body(&mut c, &d);
    if r.is_err() {
        c.annotate();
    }
    r
}
/// La variable, si `x` es una variable o lo que hay detrás de una referencia.
fn of(x: &X) -> Option<u32> {
    match &x.k {
        XK::Local(l) => Some(*l),
        XK::Deref(b) => of(b),
        _ => None,
    }
}
fn check_body(c: &mut Ck, d: &FnDecl) -> R<Body> {
    let targs = c.targs.clone();
    c.ret = c.lower(&d.ret, d.pos)?;
    let mut params = vec![];
    let mut extra = d.generics.len();
    for p in &d.params {
        let l = if let TypeE::Fn(ps, r, par) = &p.ty {
            let ps = ps.iter().map(|(m, t)| Ok((*m, c.lower(t, p.pos)?))).collect::<R<Vec<_>>>()?;
            let r = c.lower(r, p.pos)?;
            let l = c.local_new(p.name, targs[extra], false, p.pos);
            extra += 1;
            c.fnsigs.insert(l, (ps, r));
            c.locals[l as usize].par = *par;
            l
        } else {
            let t = c.lower(&p.ty, p.pos)?;
            c.param(p.name, p.mode, t, p.pos)
        };
        c.locals[l as usize].is_param = true;
        params.push((p.mode, l));
    }
    let mut requires = vec![];
    for e in &d.requires {
        let x = c.expr(e, Some(BOOL))?;
        requires.push(c.coerce(x, BOOL, true)?);
    }
    let ret = c.ret;
    c.scopes.push(vec![]);
    let x = c.expr(d.body.as_ref().unwrap(), Some(ret))?;
    if c.r(x.ty) == UNIT && c.r(ret) != UNIT {
        let r = c.show(ret);
        bail!(d.pos, "esta función tiene que devolver {r} y termina sin devolver nada", "this function must return {r} but its body ends without a value");
    }
    let root = c.coerce(x, ret, true)?;
    c.scopes.pop();
    let (mut ensures, mut result) = (vec![], None);
    if !d.ensures.is_empty() {
        let rt = if c.cx.is_copy(ret) { ret } else { c.cx.mk(K::Ref(ret)) };
        result = Some(c.local_new("result", rt, false, d.pos));
        c.olds = Some(vec![]);
        for e in &d.ensures {
            let x = c.expr(e, Some(BOOL))?;
            ensures.push(c.coerce(x, BOOL, true)?);
        }
    }
    let olds = c.olds.take().unwrap_or_default();
    for i in 0..c.vars.len() {
        if c.vars[i].to.is_none() {
            c.vars[i].to = Some(match c.vars[i].k {
                VK::Int | VK::Lit => INT,
                VK::Float => F64,
                VK::CharLit => CHAR,
                VK::Any => bail!(c.vars[i].pos, "no puedo saber de qué tipo es esto: escríbelo, por ejemplo «let x: List<int> = []»",
                    "cannot infer the type here: write it, e.g. `let x: List<int> = []`"),
            });
        }
    }
    // Cada número tiene que caber en su tipo, que hasta aquí no se sabía.
    let mut nums = std::mem::take(&mut c.nums);
    let mut left: Vec<&X> = requires.iter().chain(&ensures).chain(&olds).chain([&root]).chain(c.closures.iter().map(|c| &c.body)).collect();
    while let Some(x) = left.pop() {
        if let XK::Int(v) = x.k {
            nums.push((x.pos, v, x.ty));
        }
        crate::prove::kids(x, &mut |x| left.push(x));
    }
    nums.sort_by_key(|n| (n.0.file, n.0.line, n.0.col));
    for (pos, v, t) in nums {
        if let K::Int(b, s) = c.k(t) {
            let (lo, hi) = crate::cg::range(b, s);
            if v < lo || v > hi {
                let t = c.show(t);
                bail!(pos, "{v} no cabe en {t}", "{v} does not fit in {t}");
            }
        }
    }
    c.annotate();
    let vars = std::mem::take(&mut c.vars);
    let mut closures = std::mem::take(&mut c.closures);
    for l in &mut c.locals {
        l.ty = full(c.cx, &vars, l.ty);
    }
    for cl in &mut closures {
        cl.ret = full(c.cx, &vars, cl.ret);
    }
    Ok(Body { locals: std::mem::take(&mut c.locals), params, ret, root, requires, ensures, result, olds, closures, loose: std::mem::take(&mut c.loose), vars })
}

/// Cómo se llama aquí lo que en otros lenguajes tiene otro nombre: gana el primero que haya.
const ELSEWHERE: &[(&str, &str)] = &[
    ("println puts echo printf log", "print"),
    ("input readline read_line gets", "read_line"),
    ("file_exists path_exists is_file", "exists"),
    ("read_to_string open load_file readFile", "read_file"),
    ("save_file writeFile", "write_file"),
    ("mkdir create_dir create_dir_all", "make_dir"),
    ("read_dir listdir", "list_dir"),
    ("collect to_vec toList list to_array", "to_list"),
    ("size length count", "len"),
    ("append push_back add put", "push insert"),
    ("append push_str concat add", "push_str"),
    ("unwrap_or unwrap_or_default or_else get_or getOrElse", "or"),
    ("substring substr slice sub", "cut"),
    ("upper to_uppercase toUpperCase uppercase", "to_upper"),
    ("lower to_lowercase toLowerCase lowercase", "to_lower"),
    ("parse to_float parse_float float as_f64", "to_f64"),
    ("parse_int toInt atoi int", "to_int"),
    ("to_owned str toString into_string", "to_string"),
    ("includes has contains_key has_key exists", "contains"),
    ("strip", "trim"),
    ("indexOf index position", "index_of find"),
    ("startsWith startswith", "starts_with"),
    ("endsWith endswith", "ends_with"),
    ("split_whitespace fields", "words"),
    ("for_each forEach", "each"),
    ("reduce", "fold"),
    ("every", "all"),
    ("some", "any"),
    ("is_alphabetic is_alpha", "is_letter"),
    ("is_numeric is_number is_ascii_digit", "is_digit"),
    ("is_whitespace", "is_space"),
    ("is_alphanumeric", "is_alnum"),
    ("powi powf", "pow"),
    ("extend_from_slice add_all", "extend"),
    ("delete erase pop", "remove"),
];

fn similar<'n>(want: &str, all: impl Iterator<Item = &'n str>) -> Option<&'n str> {
    let all: Vec<&str> = all.collect();
    let known = ELSEWHERE.iter().filter(|e| e.0.split(' ').any(|w| w == want)).flat_map(|e| e.1.split(' '));
    if let Some(n) = known.filter_map(|w| all.iter().find(|n| **n == w)).next() {
        return Some(n);
    }
    let dist = |a: &str, b: &str| {
        let b: Vec<char> = b.chars().collect();
        let mut row: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.chars().enumerate() {
            let mut prev = row[0];
            row[0] = i + 1;
            for j in 0..b.len() {
                let cur = row[j + 1];
                row[j + 1] = (prev + (ca != b[j]) as usize).min(row[j] + 1).min(cur + 1);
                prev = cur;
            }
        }
        row[b.len()]
    };
    all.into_iter()
        .filter(|n| !n.starts_with("__"))
        .map(|n| (dist(want, n), n))
        .filter(|(d, _)| *d <= 1 + want.len() / 4)
        .min()
        .map(|x| x.1)
}

impl<'a> Ck<'a> {
    // ---- incógnitas y unificación ----
    fn fresh(&mut self, k: VK, pos: Pos) -> Ty {
        self.vars.push(Var { to: None, k, pos });
        self.cx.mk(K::Var(self.vars.len() as u32 - 1))
    }
    fn r(&self, t: Ty) -> Ty {
        shallow(self.cx, &self.vars, t)
    }
    fn k(&self, t: Ty) -> K {
        self.cx.k(self.r(t)).clone()
    }
    fn show(&mut self, t: Ty) -> String {
        let t = full(self.cx, &self.vars, t);
        if let K::Var(v) = self.cx.k(t) {
            return match self.vars[*v as usize].k {
                VK::Int | VK::Lit => "int".into(),
                VK::Float => "f64".into(),
                _ => "?".into(),
            };
        }
        self.cx.show(t)
    }
    fn lower(&mut self, t: &TypeE, pos: Pos) -> R<Ty> {
        let env = std::mem::take(&mut self.env);
        let r = self.lower_in(t, &env, pos);
        self.env = env;
        r
    }
    fn lower_in(&mut self, t: &TypeE, env: &[(Name, Ty)], pos: Pos) -> R<Ty> {
        self.cx.lower(t, env, self.is_std).map_err(|mut e| {
            if e.pos == Pos::default() {
                e.pos = pos
            }
            e
        })
    }

    fn unify(&mut self, a: Ty, b: Ty) -> bool {
        let (a, b) = (self.r(a), self.r(b));
        if a == b {
            return true;
        }
        match (self.cx.k(a).clone(), self.cx.k(b).clone()) {
            (K::Var(x), K::Var(y)) => {
                let (kx, ky) = (self.vars[x as usize].k, self.vars[y as usize].k);
                let (from, to) = match (kx, ky) {
                    (VK::Any, _) => (x, b),
                    (_, VK::Any) => (y, a),
                    (VK::Lit, VK::Float | VK::Int) => (x, b),
                    (VK::Float | VK::Int, VK::Lit) => (y, a),
                    _ if kx == ky => (x, b),
                    _ => return false,
                };
                self.vars[from as usize].to = Some(to);
                true
            }
            (K::Var(v), k) | (k, K::Var(v)) => {
                let t = if self.cx.k(a) == &K::Var(v) { b } else { a };
                let ok = match self.vars[v as usize].k {
                    VK::Any => !self.occurs(v, t),
                    VK::Lit => matches!(k, K::Int(..) | K::F64 | K::F32),
                    VK::Int => matches!(k, K::Int(..)),
                    VK::Float => matches!(k, K::F64 | K::F32),
                    VK::CharLit => matches!(k, K::Char | K::Int(8, false)),
                };
                if ok {
                    self.vars[v as usize].to = Some(t);
                }
                ok
            }
            (K::Slice(x), K::Slice(y)) | (K::Ptr(x), K::Ptr(y)) | (K::Ref(x), K::Ref(y)) | (K::RefMut(x), K::RefMut(y)) => self.unify(x, y),
            (K::Adt(d, x), K::Adt(e, y)) if d == e => x.into_iter().zip(y).all(|(x, y)| self.unify(x, y)),
            (K::Tuple(x), K::Tuple(y)) if x.len() == y.len() => x.into_iter().zip(y).all(|(x, y)| self.unify(x, y)),
            _ => false,
        }
    }
    fn occurs(&self, v: u32, t: Ty) -> bool {
        match self.k(t) {
            K::Var(w) => v == w,
            K::Slice(t) | K::Ptr(t) | K::Ref(t) | K::RefMut(t) => self.occurs(v, t),
            K::Adt(_, a) | K::Tuple(a) => a.iter().any(|t| self.occurs(v, *t)),
            _ => false,
        }
    }
    /// Unifica solo si encaja entero; si no, no toca nada.
    fn try_unify(&mut self, a: Ty, b: Ty) -> bool {
        let save: Vec<Option<Ty>> = self.vars.iter().map(|v| v.to).collect();
        let ok = self.unify(a, b);
        if !ok {
            for (v, s) in self.vars.iter_mut().zip(save) {
                v.to = s;
            }
        }
        ok
    }
    fn is_copy(&mut self, t: Ty) -> bool {
        let t = full(self.cx, &self.vars, t);
        match self.cx.k(t) {
            K::Var(v) => self.vars[*v as usize].k != VK::Any,
            _ => self.cx.is_copy(t),
        }
    }

    // ---- construcción ----
    fn x(&mut self, k: XK, ty: Ty, pos: Pos) -> X {
        self.ord += 1;
        X { k, ty, pos, ord: self.ord }
    }
    fn local_new(&mut self, name: Name, ty: Ty, mutable: bool, pos: Pos) -> u32 {
        // Al guardarse en una variable, un entero ya es entero.
        if let K::Var(v) = *self.cx.k(self.r(ty)) {
            let v = &mut self.vars[v as usize];
            if v.k == VK::Lit {
                v.k = VK::Int;
            }
        }
        let id = self.locals.len() as u32;
        self.locals.push(Local { name, ty, mutable, wview: false, pos, last_use: 0, is_param: false, par: Par::No });
        self.scopes.last_mut().unwrap().push((name, id));
        id
    }
    fn param(&mut self, name: Name, mode: Mode, t: Ty, pos: Pos) -> u32 {
        let slice = matches!(self.k(t), K::Slice(_));
        let ty = match mode {
            Mode::Mut if !slice => self.cx.mk(K::RefMut(t)),
            Mode::Read if !self.is_copy(t) => self.cx.mk(K::Ref(t)),
            _ => t,
        };
        let l = self.local_new(name, ty, mode == Mode::Move, pos);
        self.locals[l as usize].wview = slice && mode == Mode::Mut;
        l
    }
    // ---- para los editores ----
    fn see(&mut self, pos: Pos, s: Seen) {
        if self.cx.notes.is_some() && !self.is_std {
            self.seen.push((pos, s));
        }
    }
    /// Un tipo para enseñarlo: los números aún sin decidir, como quedarían.
    fn known(&mut self, t: Ty) -> Ty {
        for i in 0..self.vars.len() {
            let d = match self.vars[i].k {
                VK::Int | VK::Lit => INT,
                VK::Float => F64,
                VK::CharLit => CHAR,
                VK::Any => continue,
            };
            self.vars[i].to.get_or_insert(d);
        }
        full(self.cx, &self.vars, t)
    }
    /// Pasa lo visto a texto, ahora que se conocen los tipos (o los que haya, si hay un error).
    fn annotate(&mut self) {
        if self.cx.notes.is_none() || self.is_std {
            return;
        }
        let mut out = vec![];
        let show = |s: &mut Self, t: Ty| {
            let t = s.known(t);
            s.show(t)
        };
        for i in 0..self.locals.len() {
            let l = &self.locals[i];
            let (name, pos, ty, is_mut) = (l.name, l.pos, l.ty, l.mutable);
            if name.starts_with('$') || name == "_" || name == "result" {
                continue;
            }
            let word = if l.is_param { "" } else if is_mut { "var " } else { "let " };
            let text = format!("{word}{name}: {}", show(self, ty));
            out.push(Note { pos, name, text, def: Some(pos), kind: Kind::New });
        }
        for (pos, s) in std::mem::take(&mut self.seen) {
            match s {
                Seen::Local(l) => {
                    let l = &self.locals[l as usize];
                    let (name, def, ty) = (l.name, l.pos, l.ty);
                    if !name.starts_with('$') {
                        let text = format!("{name}: {}", show(self, ty));
                        out.push(Note { pos, name, text, def: Some(def), kind: Kind::Use });
                    }
                }
                Seen::Fn(f) => {
                    let d = self.cx.fns[f].clone();
                    out.push(Note { pos, name: d.name, text: d.signature(), def: Some(d.pos), kind: Kind::Fn(f) });
                }
                Seen::Field(name, ty, def) => {
                    let text = format!("{name}: {}", show(self, ty));
                    out.push(Note { pos, name, text, def: Some(def), kind: Kind::Use });
                }
            }
        }
        self.cx.notes.as_mut().unwrap().extend(out);
    }
    /// Lo que se puede escribir tras el punto de un valor de tipo `t`.
    fn ask_members(&mut self, t: Ty) {
        let mut t = self.known(t);
        let mut out: Vec<Item> = vec![];
        let own = |s: &Self, d: u32| !s.cx.adts[d as usize].is_enum && (d as usize) >= s.cx.std_adts;
        loop {
            let k = self.k(t);
            if let K::Tuple(v) = &k {
                out.extend(v.iter().enumerate().map(|(i, t)| Item { name: intern(&i.to_string()), text: self.show(*t), fid: None }));
            }
            if let K::Adt(d, _) = k {
                if own(self, d) {
                    let ts = self.cx.fields(t)[0].clone();
                    let names: Vec<Name> = self.cx.adts[d as usize].variants[0].1.iter().map(|f| f.0).collect();
                    out.extend(names.into_iter().zip(ts).map(|(name, t)| Item { name, text: self.show(t), fid: None }));
                }
            }
            let head = self.cx.head(t).unwrap_or("");
            let mut m: Vec<(Name, usize)> = self.cx.methods.iter().filter(|(k, _)| k.0 == head).map(|(k, f)| (k.1, *f)).collect();
            m.sort_unstable();
            for (name, f) in m {
                let d = &self.cx.fns[f];
                let method = d.params.first().is_some_and(|p| p.name == "self");
                if method && name != "drop" && !name.starts_with("__") && !name.ends_with("_raw") && !out.iter().any(|i| i.name == name) {
                    out.push(Item { name, text: d.signature(), fid: Some(f) });
                }
            }
            t = match k {
                K::Ref(a) | K::RefMut(a) => a,
                K::Adt(d, a) if d == self.cx.boxed => a[0],
                K::Adt(d, a) if d == self.cx.list => self.cx.mk(K::Slice(a[0])),
                K::Adt(d, _) if d == self.cx.string => STR,
                _ => break,
            };
        }
        self.cx.asked = out;
    }
    /// Las variables que se ven desde aquí.
    fn ask_names(&mut self) {
        let mut out: Vec<Item> = vec![];
        for (name, l) in self.scopes.clone().into_iter().flatten().rev() {
            if !name.starts_with('$') && name != "_" && !out.iter().any(|i| i.name == name) {
                let t = self.known(self.locals[l as usize].ty);
                out.push(Item { name, text: self.show(t), fid: None });
            }
        }
        self.cx.asked = out;
    }
    fn lookup(&self, n: Name) -> Option<u32> {
        self.scopes.iter().rev().flat_map(|s| s.iter().rev()).find(|x| x.0 == n).map(|x| x.1)
    }
    fn local(&mut self, l: u32, pos: Pos) -> X {
        self.see(pos, Seen::Local(l));
        let x = self.raw(l, pos);
        self.auto(x)
    }
    // ---- lo que un struct cumple siempre ----
    /// Si un struct lleva `requires`: la función que lo calcula, sus tipos y los campos que mira.
    fn law(&mut self, t: Ty) -> Option<(usize, Vec<Ty>, Vec<u32>)> {
        let K::Adt(d, targs) = self.k(t) else { return None };
        let d = &self.cx.adts[d as usize];
        let fields = d.law.clone()?;
        Some((self.cx.methods[&(d.name, LAW)], targs, fields))
    }
    /// Los struct con `requires` que cambian al cambiar `x` por dentro, de dentro afuera y cada uno
    /// listo para volver a mirarlo. Los índices del camino se guardan antes, en `first`.
    fn held(&mut self, x: &mut X, first: &mut Vec<X>) -> R<Vec<X>> {
        Ok(match &mut x.k {
            XK::Field(b, i) => {
                let mut v = vec![];
                if self.law(b.ty).is_some_and(|l| l.2.contains(i)) {
                    self.settle(b, first);
                    v.push(self.again(b));
                }
                v.extend(self.held(b, first)?);
                v
            }
            XK::Index(b, _) | XK::Deref(b) | XK::SliceRange(b, ..) | XK::ToView(b) | XK::AddrOf(b) => self.held(b, first)?,
            // Un hueco prestado, como el de `m.entry(k, v)`.
            XK::Call { args, .. } => {
                for (m, a) in args {
                    if *m == Mode::Mut {
                        self.lent(a)?;
                    }
                }
                vec![]
            }
            _ => vec![],
        })
    }
    /// Lo que se presta para cambiarlo después no puede ser parte de lo que un struct cumple siempre.
    fn lent(&mut self, x: &mut X) -> R<()> {
        let pos = x.pos;
        for s in self.held(x, &mut vec![])? {
            if let K::Adt(d, _) = self.k(s.ty) {
                let d = &self.cx.adts[d as usize];
                if d.guessed {
                    let n = d.name;
                    self.cx.lent.push(n);
                    continue;
                }
            }
            let s = self.show(s.ty);
            bail!(pos, "esto entra en lo que {s} cumple siempre (su requires): no se puede prestar con mut. Cámbialo en su sitio, por ejemplo recorriéndolo por posiciones",
                "this is part of what {s} always satisfies (its `requires`): it cannot be lent with `mut`. Change it in place, for example by going through its positions");
        }
        Ok(())
    }
    /// Deja en variables los índices del camino, para que volver a pasar por él dé en el mismo sitio.
    fn settle(&mut self, x: &mut X, first: &mut Vec<X>) {
        match &mut x.k {
            XK::Index(b, i) => {
                self.settle(b, first);
                if !matches!(i.k, XK::Int(_)) && !matches!(i.k, XK::Local(l) if self.locals[l as usize].name == "$i") {
                    let (t, pos) = (i.ty, i.pos);
                    let l = self.local_new("$i", t, false, pos);
                    let again = self.raw(l, pos);
                    let i = std::mem::replace(i, Box::new(again));
                    let set = self.x(XK::Let(l, i), UNIT, pos);
                    first.push(set);
                }
            }
            XK::Field(b, _) | XK::Deref(b) | XK::ToView(b) | XK::AddrOf(b) => self.settle(b, first),
            _ => {}
        }
    }
    /// En una asignación el valor se calcula antes que los índices del sitio, también si se guardan.
    fn ahead(&mut self, r: BX, first: &mut Vec<X>) -> BX {
        if first.is_empty() || r.ty == NEVER || matches!(r.k, XK::Int(_)) {
            return r;
        }
        let (t, pos) = (r.ty, r.pos);
        let l = self.local_new("$v", t, false, pos);
        let again = self.raw(l, pos);
        let set = self.x(XK::Let(l, r), UNIT, pos);
        first.insert(0, set);
        Box::new(again)
    }
    /// Otra vez el mismo sitio.
    fn again(&mut self, x: &X) -> X {
        let k = match &x.k {
            XK::Local(l) => return self.raw(*l, x.pos),
            XK::Int(v) => XK::Int(*v),
            XK::Field(b, i) => XK::Field(Box::new(self.again(b)), *i),
            XK::Deref(b) => XK::Deref(Box::new(self.again(b))),
            XK::Index(b, i) => XK::Index(Box::new(self.again(b)), Box::new(self.again(i))),
            XK::ToView(b) => XK::ToView(Box::new(self.again(b))),
            XK::AddrOf(b) => XK::AddrOf(Box::new(self.again(b))),
            _ => unreachable!("un camino solo tiene campos e índices"),
        };
        self.x(k, x.ty, x.pos)
    }
    /// Comprueba que ese struct sigue cumpliendo lo suyo.
    fn lawful(&mut self, s: &X, pos: Pos) -> R<X> {
        let (fid, targs, law) = self.law(s.ty).unwrap();
        let K::Adt(d, _) = self.k(s.ty) else { unreachable!() };
        let d = self.cx.adts[d as usize].clone();
        let env: Vec<_> = d.generics.iter().copied().zip(targs.iter().copied()).collect();
        let mut args = vec![];
        for i in law {
            let t = self.cx.lower(&d.variants[0].1[i as usize].1, &env, true)?;
            let b = self.again(s);
            let x = self.x(XK::Field(Box::new(b), i), t, pos);
            let x = self.auto(x);
            args.push((Mode::Read, self.coerce(x, t, false)?));
        }
        let ok = self.x(XK::Call { fid, targs, args }, BOOL, pos);
        Ok(self.x(XK::Intrin("__law", s.ty, vec![ok]), UNIT, pos))
    }
    /// `x`, que cambia algo por dentro, y detrás las comprobaciones de los struct afectados.
    fn upheld(&mut self, x: X, mut first: Vec<X>, held: Vec<X>) -> R<X> {
        if held.is_empty() || x.ty == NEVER {
            return Ok(x);
        }
        let (pos, ty) = (x.pos, x.ty);
        self.scopes.push(vec![]);
        let last = if self.r(ty) == UNIT {
            first.push(x);
            None
        } else {
            let l = self.local_new("$r", ty, false, pos);
            first.push(self.x(XK::Let(l, Box::new(x)), UNIT, pos));
            Some(l)
        };
        for s in &held {
            let c = self.lawful(s, pos)?;
            if let ([s], Some(l)) = (held.as_slice(), of(s)) {
                self.promises.insert(c.ord, (l, s.ty));
            }
            first.push(c);
        }
        let last = last.map(|l| Box::new(self.raw(l, pos)));
        self.scopes.pop();
        Ok(self.x(XK::Block(first, last), ty, pos))
    }
    /// Dos líneas seguidas que cambian campos del mismo struct se comprueban juntas, tras la segunda:
    /// así `self.keys.push(k)` y `self.vals.push(v)` pueden mantener dos listas igual de largas. En
    /// medio nadie más puede ver el struct: la segunda solo toca sus campos, y no sale de la función.
    fn together(&mut self, st: &mut [X], tail: Option<&X>) {
        fn promise(x: &X) -> Option<u32> {
            match &x.k {
                XK::Discard(x) => promise(x),
                XK::Block(v, _) => {
                    let mut l = v.iter().filter(|x| matches!(x.k, XK::Intrin("__law", ..)));
                    let x = l.next()?;
                    l.next().is_none().then_some(x.ord)
                }
                _ => None,
            }
        }
        fn forget(x: &mut X, ord: u32) {
            match &mut x.k {
                XK::Discard(x) => forget(x, ord),
                XK::Block(v, _) => v.retain(|x| x.ord != ord),
                _ => {}
            }
        }
        for i in 0..st.len() {
            let (a, b) = st.split_at_mut(i + 1);
            let (a, Some(b)) = (&mut a[i], b.first().or(tail)) else { return };
            let (Some(p), Some(q)) = (promise(a), promise(b)) else { continue };
            let (Some(s), true) = (self.promises.get(&p), self.promises.get(&p) == self.promises.get(&q)) else { continue };
            let mut fields = vec![];
            if self.only_fields(b, s.0, &mut fields) {
                self.loose.extend(fields);
                forget(a, p);
            }
        }
    }
    /// De la variable `l`, ¿usa `x` solo campos? Y sin saltos que se lo dejen a medias.
    fn only_fields(&self, x: &X, l: u32, out: &mut Vec<u32>) -> bool {
        match &x.k {
            XK::Field(b, _) if of(b) == Some(l) => {
                out.push(x.ord);
                true
            }
            XK::Local(v) => *v != l,
            XK::Return(_) | XK::Break | XK::Continue => false,
            XK::Closure(i) => !self.closures[*i].captures.contains(&l),
            _ => {
                let mut ok = true;
                crate::prove::kids(x, &mut |k| ok = ok && self.only_fields(k, l, out));
                ok
            }
        }
    }
    /// Una llamada, con lo que haya que comprobar después si cambia algo con `mut`.
    fn called(&mut self, mut x: X) -> R<X> {
        let ret = x.ty;
        let (XK::Call { args, .. } | XK::CallLocal(_, args)) = &mut x.k else { return Ok(x) };
        let mut args = std::mem::take(args);
        let (mut first, mut held) = (vec![], vec![]);
        for (m, a) in &mut args {
            if *m == Mode::Mut {
                if matches!(self.k(ret), K::RefMut(_)) {
                    self.lent(a)?;
                }
                held.extend(self.held(a, &mut first)?);
            }
        }
        if let XK::Call { args: a, .. } | XK::CallLocal(_, a) = &mut x.k {
            *a = args;
        }
        self.upheld(x, first, held)
    }
    fn raw(&mut self, l: u32, pos: Pos) -> X {
        for (first, caps) in &mut self.open {
            if l < *first && !caps.contains(&l) {
                caps.push(l);
            }
        }
        let ty = self.locals[l as usize].ty;
        let x = self.x(XK::Local(l), ty, pos);
        self.uses.push((l, x.ord));
        self.locals[l as usize].last_use = x.ord;
        x
    }
    /// El valor de verdad, por muchas referencias que haya delante.
    fn auto(&mut self, mut x: X) -> X {
        while let K::Ref(t) | K::RefMut(t) = self.k(x.ty) {
            let p = x.pos;
            x = self.x(XK::Deref(Box::new(x)), t, p);
        }
        x
    }
    fn enter_loop(&self) -> (u32, usize) {
        (self.locals.len() as u32, self.uses.len())
    }
    /// Lo de fuera que se usa dentro de un bucle sigue en uso hasta que acaba el bucle.
    fn exit_loop(&mut self, m: (u32, usize)) {
        self.ord += 1;
        for i in m.1..self.uses.len() {
            let l = self.uses[i].0;
            if l < m.0 {
                self.locals[l as usize].last_use = self.ord;
                self.uses.push((l, self.ord));
            }
        }
    }

    fn is_place(x: &X) -> bool {
        matches!(x.k, XK::Local(_) | XK::Field(..) | XK::Index(..) | XK::Deref(_))
    }
    fn explicit_ref(x: &X) -> bool {
        matches!(&x.k, XK::Deref(i) if matches!(i.k, XK::AddrOf(_)))
    }
    fn addr(&mut self, x: X) -> X {
        if let XK::Deref(i) = x.k {
            if matches!(self.k(i.ty), K::Ref(_)) {
                return *i;
            }
            let t = self.cx.mk(K::Ref(x.ty));
            let inner = X { k: XK::Deref(i), ..x };
            let p = inner.pos;
            return self.x(XK::AddrOf(Box::new(inner)), t, p);
        }
        let t = self.cx.mk(K::Ref(x.ty));
        let p = x.pos;
        self.x(XK::AddrOf(Box::new(x)), t, p)
    }
    fn to_view(&mut self, x: X, t: Ty) -> X {
        let p = x.pos;
        self.x(XK::ToView(Box::new(x)), t, p)
    }
    /// Prepara un valor para guardarlo: lo que no se puede mover ni copiar se mira.
    fn valueize(&mut self, x: X) -> X {
        let look = Self::is_place(&x) && !matches!(x.k, XK::Local(_)) && !self.is_copy(x.ty);
        if look || Self::explicit_ref(&x) { self.addr(x) } else { x }
    }

    fn coerce(&mut self, x: X, want: Ty, value: bool) -> R<X> {
        let (a, w) = (self.r(x.ty), self.r(want));
        if a == NEVER || (a == w && !Self::explicit_ref(&x)) {
            return Ok(x);
        }
        let (ka, kw) = (self.k(a), self.k(w));
        // `Option<&int>` vale donde se pide `Option<int>`: lo que se copia no hace falta mirarlo.
        if let (K::Adt(d, va), K::Adt(e, vw)) = (&ka, &kw) {
            let copied = if *d == self.cx.option { "__copied" } else { "__copied_ok" };
            if let (true, K::Ref(u)) = (d == e && (*d == self.cx.option || *d == self.cx.result), self.k(va[0])) {
                let inner = self.r(vw[0]);
                if !matches!(self.k(inner), K::Ref(_) | K::Var(_)) && self.is_copy(u) && self.unify(u, inner) {
                    let (fid, pos) = (self.cx.free_fn(copied, true).unwrap(), x.pos);
                    let x = self.call_fn(fid, None, Some(x), &[], vec![], Some(w), pos)?;
                    return self.coerce(x, want, value);
                }
            }
        }
        match (&ka, &kw) {
            (_, K::Ref(u)) => {
                let u = *u;
                if self.unify(a, u) {
                    if self.is_std && value {
                        return self.keep_ref(x);
                    }
                    return Ok(self.addr(x));
                }
                // Mirar un hueco que ya guarda una referencia: `first()` de una `List<&int>`.
                if let Some(t) = self.slot(&x).map(|s| s.ty) {
                    if self.unify(t, u) {
                        let pos = x.pos;
                        let s = Self::into_slot(x);
                        return Ok(self.x(XK::AddrOf(Box::new(s)), w, pos));
                    }
                }
            }
            (_, K::RefMut(u)) => {
                let u = *u;
                // Cambiar el hueco que guarda una referencia, no lo que ella señala.
                if let (true, Some(t)) = (self.is_std, self.slot(&x).map(|s| s.ty)) {
                    if self.unify(t, u) {
                        let pos = x.pos;
                        let s = Self::into_slot(x);
                        self.check_mut(&s)?;
                        return Ok(self.x(XK::AddrOf(Box::new(s)), w, pos));
                    }
                }
                if self.unify(a, u) {
                    self.check_mut(&x)?;
                    let p = x.pos;
                    return Ok(self.x(XK::AddrOf(Box::new(x)), w, p));
                }
            }
            (K::Adt(d, _), K::Str) if *d == self.cx.string => return Ok(self.to_view(x, STR)),
            (K::Adt(d, v), K::Slice(u)) if *d == self.cx.list => {
                if self.unify(v[0], *u) {
                    return Ok(self.to_view(x, w));
                }
            }
            (_, K::Var(v)) if value && self.vars[*v as usize].k == VK::Any => {
                let x = self.valueize(x);
                self.unify(w, x.ty);
                return Ok(x);
            }
            _ => {
                if self.unify(a, w) {
                    return Ok(x);
                }
            }
        }
        // Al prestar, una caja vale por lo que lleva dentro.
        let borrow = !value || matches!(kw, K::Ref(_) | K::RefMut(_));
        if borrow && matches!(&ka, K::Adt(d, _) if *d == self.cx.boxed) {
            let x = self.unbox(x).unwrap();
            return self.coerce(x, want, value);
        }
        self.mismatch(x, a, w)
    }

    /// ¿Está en memoria que sigue ahí al salir de la función? Una variable suya, no.
    fn outlives(&mut self, x: &X) -> bool {
        match &x.k {
            XK::Deref(i) => if let XK::AddrOf(p) = &i.k { self.outlives(p) } else { true },
            XK::Field(b, _) => self.outlives(b),
            XK::Index(b, _) => matches!(self.k(b.ty), K::Ptr(_) | K::Slice(_) | K::Str) || self.outlives(b),
            _ => false,
        }
    }

    /// El hueco (variable, campo o elemento) que guarda la referencia que se está leyendo, si lo hay.
    fn slot<'x>(&mut self, x: &'x X) -> Option<&'x X> {
        let XK::Deref(i) = &x.k else { return None };
        if let XK::AddrOf(p) = &i.k {
            return self.slot(p);
        }
        (Self::is_place(i) && matches!(self.k(i.ty), K::Ref(_))).then_some(&**i)
    }
    /// Lo mismo, quedándoselo. Solo si `slot` ha dicho que lo hay.
    fn into_slot(x: X) -> X {
        let XK::Deref(i) = x.k else { unreachable!() };
        match i.k {
            XK::AddrOf(p) => Self::into_slot(*p),
            k => X { k, ..*i },
        }
    }

    /// En la biblioteca, un elemento que ya es una referencia se copia como referencia: `v.clone()`
    /// daría un valor temporal y se guardaría su dirección.
    fn keep_ref(&mut self, x: X) -> R<X> {
        let x = match x.k {
            XK::Clone(p) => *p,
            XK::Call { fid, mut args, .. } if self.cx.fns[fid].name == "clone" && args.len() == 1 => args.pop().unwrap().1,
            k => X { k, ..x },
        };
        if matches!(self.k(x.ty), K::Ref(_)) {
            return Ok(x);
        }
        if !self.outlives(&x) {
            bail!(x.pos, "la biblioteca no sabe hacer esto con una lista de referencias: usa .clone() en los elementos", "the library cannot do this with references: use .clone() on the elements");
        }
        Ok(self.addr(x))
    }

    fn mismatch(&mut self, x: X, a: Ty, w: Ty) -> R<X> {
        let (ka, kw) = (self.k(a), self.k(w));
        let (sa, sw) = (self.show(a), self.show(w));
        let (hes, hen) = match (&ka, &kw) {
            (K::Str, K::Adt(d, _)) if *d == self.cx.string => (": añade .to_string()", ": add .to_string()"),
            (K::Int(..) | K::F32 | K::F64, K::Int(..) | K::F32 | K::F64) => (": conviértelo con «as»", ": convert it with `as`"),
            (_, K::Adt(d, _)) if *d == self.cx.option => (": envuélvelo en Some(...)", ": wrap it in Some(...)"),
            (K::Adt(d, _), _) if *d == self.cx.option => (": puede no haber valor; usa match, if let o .or(...)", ": it may be None; use match, if let or .or(...)"),
            _ => ("", ""),
        };
        // `Int(5)` donde se pide un Json: si solo un caso guarda esto, se dice cuál.
        if let (true, K::Adt(d, _)) = (hes.is_empty(), &kw) {
            let (decl, tys) = (self.cx.adts[*d as usize].clone(), self.cx.fields(w));
            let string = self.cx.string_ty();
            let text = matches!(ka, K::Str);
            // Un número escrito tal cual (`5`) todavía no tiene tipo: cuenta como int.
            let a = if matches!(ka, K::Var(v) if matches!(self.vars[v as usize].k, VK::Lit | VK::Int)) { INT } else { a };
            let mut fit = decl.variants.iter().zip(tys.iter()).filter(|(_, t)| t.len() == 1 && (t[0] == a || text && t[0] == string));
            if let (true, Some((v, _)), None) = (decl.is_enum, fit.next(), fit.next()) {
                let (v, end) = (v.0, if text { ".to_string()" } else { "" });
                bail!(x.pos, "esperaba {sw} y esto es {sa}: envuélvelo en {v}(x{end})", "expected {sw}, found {sa}: wrap it in {v}(x{end})");
            }
        }
        bail!(x.pos, "esperaba {sw} y esto es {sa}{hes}", "expected {sw}, found {sa}{hen}")
    }

    /// ¿Se puede escribir en este sitio?
    fn check_mut(&mut self, x: &X) -> R<()> {
        match &x.k {
            XK::Local(l) => {
                let l = &self.locals[*l as usize];
                if !l.mutable && !l.wview {
                    let n = l.name;
                    if l.is_param {
                        bail!(x.pos, "«{n}» es de solo lectura: ponle mut al parámetro", "`{n}` is read-only: mark the parameter `mut`");
                    }
                    bail!(x.pos, "«{n}» no se puede cambiar: decláralo con var en vez de let", "cannot change `{n}`: declare it with `var` instead of `let`");
                }
                Ok(())
            }
            XK::Field(b, _) => self.check_mut(b),
            XK::Index(b, _) => match self.k(b.ty) {
                // Dentro de una caja se puede escribir si la caja se puede cambiar.
                K::Ptr(_) => match &b.k {
                    XK::Field(b, 0) if matches!(self.k(b.ty), K::Adt(d, _) if d == self.cx.boxed) => self.check_mut(b),
                    _ => Ok(()),
                },
                K::Str => bail!(x.pos, "los bytes de un str no se pueden cambiar", "the bytes of a str cannot be changed"),
                K::Slice(_) if !matches!(&b.k, XK::Local(l) if self.locals[*l as usize].wview) => {
                    bail!(x.pos, "este trozo de lista es de solo lectura", "this slice is read-only")
                }
                _ => self.check_mut(b),
            },
            XK::Deref(i) => {
                if matches!(self.k(i.ty), K::RefMut(_)) {
                    return Ok(());
                }
                if let XK::Local(l) = &i.k {
                    let l = &self.locals[*l as usize];
                    let n = l.name;
                    if l.is_param {
                        bail!(x.pos, "«{n}» es de solo lectura: ponle mut al parámetro", "`{n}` is read-only: mark the parameter `mut`");
                    }
                    bail!(x.pos, "«{n}» solo mira un valor que es de otro y no puede cambiarlo", "`{n}` only views a value owned by something else and cannot change it");
                }
                bail!(x.pos, "esto es una vista de solo lectura", "this is a read-only view")
            }
            XK::ToView(b) | XK::SliceRange(b, ..) => self.check_mut(b),
            _ => Ok(()),
        }
    }

    // ---- expresiones ----
    pub fn expr(&mut self, e: &Expr, exp: Option<Ty>) -> R<X> {
        let x = self.expr0(e, exp)?;
        Ok(self.auto(x))
    }

    fn stmt(&mut self, e: &Expr) -> R<X> {
        let x = match e.k {
            E::If(..) | E::Match(..) | E::Block(_) => self.expr(e, Some(UNIT))?,
            _ => self.expr(e, None)?,
        };
        let t = self.r(x.ty);
        if t == UNIT || t == NEVER {
            return Ok(x);
        }
        if let K::Adt(d, _) = self.k(t) {
            if d == self.cx.result {
                bail!(e.pos, "aquí puede haber un error y nadie lo mira: usa ?, match, o «_ = ...» para ignorarlo",
                    "this may be an error and nobody checks it: use ?, match, or `_ = ...` to ignore it");
            }
        }
        if Self::is_place(&x) && !matches!(&x.k, XK::Deref(i) if matches!(i.k, XK::Call{..})) || matches!(x.k, XK::Bin(..) | XK::Cmp(..) | XK::Int(_) | XK::Str(_)) {
            bail!(e.pos, "esta línea calcula algo pero no lo usa", "this line computes a value but never uses it");
        }
        Ok(self.x(XK::Discard(Box::new(x)), UNIT, e.pos))
    }

    fn bx(&mut self, e: &Expr, want: Ty) -> R<BX> {
        let x = self.expr(e, Some(want))?;
        Ok(Box::new(self.coerce(x, want, true)?))
    }

    fn expr0(&mut self, e: &Expr, exp: Option<Ty>) -> R<X> {
        let pos = e.pos;
        match &e.k {
            E::Foreign(sym) => {
                let (r, text) = (self.ret, self.cx.string_ty());
                let maybe = matches!(self.k(r), K::Adt(d, _) if d == self.cx.option);
                if r != text && !maybe {
                    return Ok(self.x(XK::Foreign(sym), r, pos));
                }
                // C devuelve dónde está el texto: se copia, y así ya es de Fragua.
                let u8_ = self.cx.mk(K::Int(8, false));
                let p = self.cx.mk(K::Ptr(u8_));
                let fid = self.cx.free_fn(if maybe { "__c_maybe" } else { "__c_text" }, true).unwrap();
                let x = self.x(XK::Foreign(sym), p, pos);
                Ok(self.x(XK::Call { fid, targs: vec![], args: vec![(Mode::Read, x)] }, r, pos))
            }
            E::Int(v) => {
                let t = self.fresh(VK::Lit, pos);
                Ok(self.x(XK::Int(*v as i128), t, pos))
            }
            E::Float(v) => {
                let t = self.fresh(VK::Float, pos);
                Ok(self.x(XK::Float(*v), t, pos))
            }
            E::Bool(b) => Ok(self.x(XK::Bool(*b), BOOL, pos)),
            E::Char(c) => {
                let t = if *c < 128 { self.fresh(VK::CharLit, pos) } else { CHAR };
                Ok(self.x(XK::Char(*c), t, pos))
            }
            E::Str(s) => {
                if let Some(K::Adt(d, _)) = exp.map(|t| self.k(t)) {
                    if d == self.cx.string {
                        let t = self.cx.string_ty();
                        return Ok(self.x(XK::Fmt(vec![FP::Lit(s.clone())]), t, pos));
                    }
                }
                Ok(self.x(XK::Str(s.clone()), STR, pos))
            }
            E::Fmt(parts) => {
                let p = self.parts(parts)?;
                let t = self.cx.string_ty();
                Ok(self.x(XK::Fmt(p), t, pos))
            }
            E::Name(n, _) => {
                if *n == MARK {
                    self.ask_names();
                }
                if let Some(l) = self.lookup(n) {
                    return Ok(self.local(l, pos));
                }
                if let Some((t, e)) = self.cx.constant(n, self.is_std).cloned() {
                    if self.const_depth > 50 {
                        bail!(pos, "la constante «{n}» se define a partir de sí misma", "constant `{n}` is defined in terms of itself");
                    }
                    self.const_depth += 1;
                    let t = t.map(|t| self.lower(&t, pos)).transpose()?;
                    let x = self.expr(&e, t)?;
                    self.const_depth -= 1;
                    return match t {
                        Some(t) => self.coerce(x, t, true),
                        None => Ok(x),
                    };
                }
                if let Some((a, v)) = self.variant(None, n, exp, pos)? {
                    return self.make_variant(a, v, &[], exp, pos);
                }
                if self.cx.free_fn(n, self.is_std).is_some() {
                    bail!(pos, "«{n}» es una función: llámala con ()", "`{n}` is a function: call it with ()");
                }
                let names: Vec<Name> = self.scopes.iter().flatten().map(|x| x.0).chain(self.cx.globals()).collect();
                match similar(n, names.into_iter()) {
                    Some(s) => bail!(pos, "no existe «{n}»; ¿querías decir «{s}»?", "`{n}` not found; did you mean `{s}`?"),
                    None => bail!(pos, "no existe «{n}»", "`{n}` not found"),
                }
            }
            E::Field(b, n, _) => {
                if let E::Name(t, _) = &b.k {
                    if self.lookup(t).is_none() && self.cx.adt_by_name.contains_key(t) {
                        if let Some((a, v)) = self.variant(Some(t), n, exp, pos)? {
                            return self.make_variant(a, v, &[], exp, pos);
                        }
                        bail!(pos, "«{t}» no tiene ninguna variante «{n}»", "`{t}` has no variant `{n}`");
                    }
                }
                let x = self.expr(b, None)?;
                self.field(x, n, pos)
            }
            E::Index(b, i) => self.index(b, i, pos),
            E::Range(..) => bail!(pos, "un rango solo vale en un for o entre corchetes", "a range is only allowed in `for` or inside brackets"),
            E::Call(f, args) => self.call(f, args, exp, pos),
            E::Neg(a) => {
                let x = self.expr(a, exp)?;
                if let XK::Int(v) = x.k {
                    return Ok(X { k: XK::Int(-v), ..x });
                }
                match self.k(x.ty) {
                    K::Int(_, true) | K::F32 | K::F64 | K::Var(_) => {}
                    K::Adt(..) => return self.method(x, "neg", &[], &[], exp, pos),
                    _ => {
                        let t = self.show(x.ty);
                        bail!(pos, "no se puede cambiar de signo un {t}", "cannot negate a {t}")
                    }
                }
                let t = x.ty;
                Ok(self.x(XK::Neg(Box::new(x)), t, pos))
            }
            E::Not(a) => {
                let x = self.expr(a, exp)?;
                let t = x.ty;
                if !matches!(self.k(t), K::Bool | K::Int(..)) {
                    let t = self.show(t);
                    bail!(pos, "«!» necesita un bool o un entero, y esto es {t}", "`!` needs a bool or an integer, found {t}");
                }
                Ok(self.x(XK::Not(Box::new(x)), t, pos))
            }
            E::Bin(op, l, r) => self.binary(op, l, r, exp, pos),
            E::Cast(a, t, wrap) => {
                let t = self.lower(t, pos)?;
                let x = self.expr(a, None)?;
                if let K::Var(_) = self.k(x.ty) {
                    if !*wrap && matches!(x.k, XK::Int(_) | XK::Char(_)) && self.try_unify(x.ty, t) {
                        return Ok(x);
                    }
                }
                let num = |k: &K| matches!(k, K::Int(..) | K::F32 | K::F64 | K::Char | K::Bool | K::Var(_));
                let (a, b) = (self.k(x.ty), self.k(t));
                let bad = !num(&a) || !num(&b) || b == K::Bool || (b == K::Char && !matches!(a, K::Int(8, false) | K::Int(32, false)));
                if bad {
                    let (a, b) = (self.show(x.ty), self.show(t));
                    bail!(pos, "no se puede convertir {a} en {b} con «as»", "cannot convert {a} to {b} with `as`");
                }
                Ok(self.x(XK::Cast(Box::new(x), *wrap), t, pos))
            }
            E::AddrOf(a) => {
                let x = self.expr(a, None)?;
                let t = self.cx.mk(K::Ref(x.ty));
                Ok(self.x(XK::AddrOf(Box::new(x)), t, pos))
            }
            E::Try(a) => self.try_op(a, pos),
            E::Struct(n, targs, fields) => self.struct_lit(n, targs, fields, exp, pos),
            E::Tuple(v) => {
                if v.is_empty() {
                    return Ok(self.x(XK::Unit, UNIT, pos));
                }
                let hints = match exp.map(|t| self.k(t)) {
                    Some(K::Tuple(h)) if h.len() == v.len() => h.into_iter().map(Some).collect(),
                    _ => vec![None; v.len()],
                };
                let (mut xs, mut ts) = (vec![], vec![]);
                for (i, (e, h)) in v.iter().zip(hints).enumerate() {
                    let x = self.expr(e, h)?;
                    let x = match h {
                        Some(h) => self.coerce(x, h, true)?,
                        None => self.valueize(x),
                    };
                    ts.push(x.ty);
                    xs.push((i as u32, x));
                }
                let t = self.cx.mk(K::Tuple(ts));
                Ok(self.x(XK::Make(0, xs), t, pos))
            }
            E::List(v) => {
                let el = match exp.map(|t| self.k(t)) {
                    Some(K::Adt(d, a)) if d == self.cx.list => a[0],
                    Some(K::Slice(a)) => a,
                    _ => self.fresh(VK::Any, pos),
                };
                let mut xs = vec![];
                for e in v {
                    xs.push(*self.bx(e, el)?);
                }
                let t = self.cx.mk(K::Adt(self.cx.list, vec![el]));
                Ok(self.x(XK::List(xs), t, pos))
            }
            E::Fill(v, n) => {
                let el = match exp.map(|t| self.k(t)) {
                    Some(K::Adt(d, a)) if d == self.cx.list => a[0],
                    _ => self.fresh(VK::Any, pos),
                };
                let v = *self.bx(v, el)?;
                let n = *self.bx(n, INT)?;
                let fid = self.cx.free["__filled"];
                let t = self.cx.mk(K::Adt(self.cx.list, vec![el]));
                Ok(self.x(XK::Call { fid, targs: vec![el], args: vec![(Mode::Move, v), (Mode::Read, n)] }, t, pos))
            }
            E::If(c, t, f) => {
                let c = self.bx(c, BOOL)?;
                let Some(f) = f else {
                    let t = Box::new(self.expr(t, Some(UNIT))?);
                    return Ok(self.x(XK::If(c, t, None), UNIT, pos));
                };
                let res = exp.unwrap_or_else(|| self.fresh(VK::Any, pos));
                let t = self.expr(t, exp)?;
                let t = self.branch(t, res)?;
                let f = self.expr(f, Some(res))?;
                let f = self.branch(f, res)?;
                let ty = self.join_ty(res, t.ty == NEVER && f.ty == NEVER);
                Ok(self.x(XK::If(c, Box::new(t), Some(Box::new(f))), ty, pos))
            }
            E::Match(mode, s, arms) => self.match_expr(*mode, s, arms, exp, pos),
            E::Block(v) => {
                self.scopes.push(vec![]);
                let (mut st, mut tail, mut never) = (vec![], None, false);
                let unit = exp.is_some_and(|t| self.r(t) == UNIT);
                for (i, e) in v.iter().enumerate() {
                    if never {
                        bail!(e.pos, "a esta línea no se llega nunca", "this line is unreachable");
                    }
                    let tail_like = !matches!(e.k, E::Let { .. } | E::Assign(..) | E::OpAssign(..) | E::While(..) | E::For(..));
                    if i + 1 == v.len() && !unit && tail_like {
                        let x = self.expr(e, exp)?;
                        let x = match exp {
                            Some(t) if self.r(x.ty) != UNIT => self.coerce(x, t, true)?,
                            _ => self.valueize(x),
                        };
                        never = x.ty == NEVER;
                        tail = Some(Box::new(x));
                    } else {
                        let x = self.stmt(e)?;
                        never = x.ty == NEVER;
                        st.push(x);
                    }
                }
                self.scopes.pop();
                self.together(&mut st, tail.as_deref());
                let ty = if never { NEVER } else { tail.as_ref().map_or(UNIT, |t| t.ty) };
                Ok(self.x(XK::Block(st, tail), ty, pos))
            }
            E::While(c, b) => {
                let m = self.enter_loop();
                let c = self.bx(c, BOOL)?;
                self.loops.push(false);
                let b = Box::new(self.expr(b, Some(UNIT))?);
                self.loops.pop();
                self.exit_loop(m);
                Ok(self.x(XK::While(c, b), UNIT, pos))
            }
            E::Loop(b) => {
                let m = self.enter_loop();
                self.loops.push(false);
                let b = Box::new(self.expr(b, Some(UNIT))?);
                let brk = self.loops.pop().unwrap();
                self.exit_loop(m);
                Ok(self.x(XK::Loop(b), if brk { UNIT } else { NEVER }, pos))
            }
            E::For(m, p, s, b) => self.for_loop(*m, p, s, b, pos),
            E::Quant(any, p, s, b) => self.quant(*any, p, s, b, pos),
            E::Closure(..) => bail!(pos, "una función anónima solo se puede pasar directamente como argumento", "a closure can only be passed directly as an argument"),
            E::Return(v) => {
                let ret = self.ret;
                let v = match v {
                    Some(v) => Some(self.bx(v, ret)?),
                    None => {
                        if self.r(ret) != UNIT {
                            let t = self.show(ret);
                            bail!(pos, "falta el valor: hay que devolver {t}", "missing value: must return {t}");
                        }
                        None
                    }
                };
                Ok(self.x(XK::Return(v), NEVER, pos))
            }
            E::Break | E::Continue => {
                let brk = matches!(e.k, E::Break);
                match self.loops.last_mut() {
                    Some(l) => *l |= brk,
                    None => bail!(pos, "break y continue solo valen dentro de un bucle", "break and continue are only allowed inside a loop"),
                }
                Ok(self.x(if brk { XK::Break } else { XK::Continue }, NEVER, pos))
            }
            E::Assign(l, r) => {
                // m[k] = v en un mapa es una inserción.
                if let E::Index(b, i) = &l.k {
                    if !matches!(i.k, E::Range(..)) {
                        let bx = self.expr(b, None)?;
                        if let K::Adt(d, _) = self.k(bx.ty) {
                            if d != self.cx.list && self.cx.user_method(self.r(bx.ty), "insert").is_some() {
                                let c = self.method_x(bx, "insert", &[], vec![(Mode::Read, i), (Mode::Read, r)], None, pos)?;
                                return Ok(self.x(XK::Discard(Box::new(c)), UNIT, pos));
                            }
                        }
                    }
                }
                let mut l = self.expr(l, None)?;
                if let XK::Deref(i) = &l.k {
                    // `var` que mira algo, o un hueco de una lista de referencias: pasa a mirar otra cosa.
                    let slot = match (&i.k, self.k(i.ty)) {
                        (XK::Local(v), K::Ref(_)) => self.locals[*v as usize].mutable,
                        (_, K::Ref(_)) if Self::is_place(i) => {
                            self.check_mut(i)?;
                            true
                        }
                        _ => false,
                    };
                    if slot {
                        let XK::Deref(mut i) = l.k else { unreachable!() };
                        let mut first = vec![];
                        let held = self.held(&mut i, &mut first)?;
                        let r = self.bx(r, i.ty)?;
                        let r = self.ahead(r, &mut first);
                        let x = self.x(XK::Assign(i, r), UNIT, pos);
                        return self.upheld(x, first, held);
                    }
                }
                if !Self::is_place(&l) {
                    bail!(pos, "a la izquierda de «=» va una variable, un campo o un elemento", "the left side of `=` must be a variable, field or element");
                }
                self.check_mut(&l)?;
                let mut first = vec![];
                let held = self.held(&mut l, &mut first)?;
                let r = self.bx(r, l.ty)?;
                let r = self.ahead(r, &mut first);
                let x = self.x(XK::Assign(Box::new(l), r), UNIT, pos);
                self.upheld(x, first, held)
            }
            E::OpAssign(op, l, r) => {
                let mut l = self.expr(l, None)?;
                if !Self::is_place(&l) {
                    bail!(pos, "a la izquierda va una variable, un campo o un elemento", "the left side must be a variable, field or element");
                }
                self.check_mut(&l)?;
                self.numeric(op, l.ty, pos)?;
                let mut first = vec![];
                let held = self.held(&mut l, &mut first)?;
                let r = self.bx(r, l.ty)?;
                let r = self.ahead(r, &mut first);
                let x = self.x(XK::OpAssign(op, Box::new(l), r), UNIT, pos);
                self.upheld(x, first, held)
            }
            E::Let { pat, mutable, ty, init, els } => {
                let want = ty.as_ref().map(|t| self.lower(t, pos)).transpose()?;
                let x = self.expr(init, want)?;
                // `var t = m.entry(k, v)` sería una copia y lo que se le hiciera a `t` se perdería.
                if let (true, false, XK::Deref(i)) = (*mutable, self.is_std, &x.k) {
                    if matches!(i.k, XK::Call { .. }) && matches!(self.k(i.ty), K::RefMut(_)) && self.is_copy(x.ty) {
                        bail!(x.pos, "esto guardaría una copia y sus cambios se perderían: cambia el valor en su sitio, como en m.entry(k, v).campo += 1, o usa let si solo quieres leerlo",
                            "this would keep a copy and its changes would be lost: change the value in place, as in m.entry(k, v).field += 1, or use `let` to just read it");
                    }
                }
                let x = match (want, x.k) {
                    // Lo que se saca de un hueco se guarda tal cual, también si es una referencia.
                    (None, XK::Deref(i)) if matches!(i.k, XK::Intrin("__take", ..)) => *i,
                    (Some(w), k) => self.coerce(X { k, ..x }, w, true)?,
                    (None, k) => self.valueize(X { k, ..x }),
                };
                if x.ty == NEVER {
                    return Ok(x);
                }
                if let (P::Bind(n), None) = (&pat.k, els) {
                    let l = self.local_new(n, x.ty, *mutable, pat.pos);
                    return Ok(self.x(XK::Let(l, Box::new(x)), UNIT, pos));
                }
                let els = match els {
                    Some(b) => {
                        let b = self.expr(b, Some(UNIT))?;
                        if b.ty != NEVER {
                            bail!(pos, "el else de un let tiene que salir con return, break, continue o panic",
                                "the else of a let must exit with return, break, continue or panic");
                        }
                        Some(Box::new(b))
                    }
                    None => None,
                };
                let first = self.locals.len();
                let ty = x.ty;
                let pat = self.pat(pat, ty, Mode::Move)?;
                for l in &mut self.locals[first..] {
                    l.mutable = *mutable;
                }
                if els.is_none() {
                    if let Some(w) = self.missing(&[vec![&pat]], &[ty]) {
                        let w = &w[0];
                        bail!(pos, "este patrón no cubre {w}: añade un else", "this pattern does not cover {w}: add an else");
                    }
                }
                Ok(self.x(XK::LetPat { pat, init: Box::new(x), els }, UNIT, pos))
            }
        }
    }

    fn branch(&mut self, x: X, res: Ty) -> R<X> {
        if x.ty == NEVER { Ok(x) } else { self.coerce(x, res, true) }
    }
    fn join_ty(&mut self, res: Ty, never: bool) -> Ty {
        if never {
            self.unify(res, UNIT);
            return NEVER;
        }
        self.r(res)
    }

    fn parts(&mut self, parts: &[FPart]) -> R<Vec<FP>> {
        let mut v = vec![];
        for p in parts {
            v.push(match p {
                FPart::Lit(s) => FP::Lit(s.clone()),
                FPart::Expr(e, spec) => {
                    let x = self.expr(e, None)?;
                    if x.ty == NEVER || matches!(self.k(x.ty), K::Ptr(_) | K::Closure(_)) {
                        bail!(e.pos, "esto no se puede escribir como texto", "this cannot be shown as text");
                    }
                    let ok = spec.is_empty() || {
                        let s = spec.trim_start_matches(['<', '>', '0']);
                        s.split('.').count() <= 2 && s.split('.').all(|p| p.is_empty() || p.parse::<u32>().is_ok())
                    };
                    if !ok {
                        bail!(e.pos, "formato «{spec}» desconocido: usa {{x:.2}}, {{x:8}}, {{x:<8}} o {{x:08}}", "unknown format `{spec}`: use {{x:.2}}, {{x:8}}, {{x:<8}} or {{x:08}}");
                    }
                    FP::Val(x, spec.clone())
                }
            })
        }
        Ok(v)
    }

    fn unbox(&mut self, x: X) -> Option<X> {
        let K::Adt(d, a) = self.k(x.ty) else { return None };
        if d != self.cx.boxed {
            return None;
        }
        let p = x.pos;
        let pt = self.cx.mk(K::Ptr(a[0]));
        let f = self.x(XK::Field(Box::new(x), 0), pt, p);
        let z = self.x(XK::Int(0), INT, p);
        Some(self.x(XK::Index(Box::new(f), Box::new(z)), a[0], p))
    }

    fn field(&mut self, x: X, n: Name, pos: Pos) -> R<X> {
        if n == MARK {
            self.ask_members(x.ty);
        }
        let r = self.field_of(x, n, pos)?;
        if self.cx.notes.is_some() {
            if let XK::Field(o, _) = &r.k {
                let def = if let K::Adt(d, _) = self.k(o.ty) { self.cx.adts[d as usize].pos } else { pos };
                self.see(pos.after(), Seen::Field(n, r.ty, def));
            }
        }
        Ok(r)
    }
    fn field_of(&mut self, mut x: X, n: Name, pos: Pos) -> R<X> {
        loop {
            match self.k(x.ty) {
                K::Tuple(v) => {
                    if let Some(i) = n.parse::<usize>().ok().filter(|i| *i < v.len()) {
                        return Ok(self.x(XK::Field(Box::new(x), i as u32), v[i], pos));
                    }
                }
                K::Adt(d, args) => {
                    let decl = self.cx.adts[d as usize].clone();
                    let private = !self.is_std && (d as usize) < self.cx.std_adts;
                    if !decl.is_enum && !private {
                        if let Some(i) = decl.variants[0].1.iter().position(|f| f.0 == n) {
                            let env: Vec<_> = decl.generics.iter().copied().zip(args).collect();
                            let t = self.cx.lower(&decl.variants[0].1[i].1, &env, true)?;
                            return Ok(self.x(XK::Field(Box::new(x), i as u32), t, pos));
                        }
                    }
                    if d == self.cx.boxed {
                        x = self.unbox(x).unwrap();
                        continue;
                    }
                    let t = self.show(x.ty);
                    if self.cx.methods.contains_key(&(decl.name, n)) {
                        bail!(pos, "«{n}» es un método de {t}: llámalo con ()", "`{n}` is a method of {t}: call it with ()");
                    }
                    if let Some(s) = similar(n, decl.variants[0].1.iter().map(|f| f.0).filter(|_| !decl.is_enum && !private)) {
                        bail!(pos.after(), "{t} no tiene el campo «{n}»; ¿querías decir «{s}»?", "{t} has no field `{n}`; did you mean `{s}`?");
                    }
                }
                K::Var(_) => bail!(pos, "todavía no sé de qué tipo es esto: escribe el tipo al declararlo", "the type is not known yet: write it in the declaration"),
                _ => {}
            }
            let t = self.show(x.ty);
            if self.cx.head(self.r(x.ty)).is_some_and(|h| self.cx.methods.contains_key(&(h, n))) {
                bail!(pos, "«{n}» es un método de {t}: llámalo con ()", "`{n}` is a method of {t}: call it with ()");
            }
            bail!(pos.after(), "{t} no tiene el campo «{n}»", "{t} has no field `{n}`")
        }
    }

    fn index(&mut self, b: &Expr, i: &Expr, pos: Pos) -> R<X> {
        let mut x = self.expr(b, None)?;
        while let K::Adt(d, _) = self.k(x.ty) {
            if d != self.cx.boxed {
                break;
            }
            x = self.unbox(x).unwrap();
        }
        let k = self.k(x.ty);
        if let E::Range(lo, hi, incl) = &i.k {
            let is_str = k == K::Str || matches!(k, K::Adt(d, _) if d == self.cx.string);
            let el = match &k {
                K::Slice(t) => *t,
                K::Adt(d, a) if *d == self.cx.list => a[0],
                _ if is_str => U8,
                _ => {
                    let t = self.show(x.ty);
                    bail!(pos, "de un {t} no se puede sacar un trozo", "cannot slice a {t}")
                }
            };
            let lo = lo.as_ref().map(|e| self.idx(e)).transpose()?;
            let hi = hi.as_ref().map(|e| self.idx(e)).transpose()?;
            let t = if is_str { STR } else { self.cx.mk(K::Slice(el)) };
            let v = self.coerce(x, t, false)?;
            return Ok(self.x(XK::SliceRange(Box::new(v), lo, hi, *incl), t, pos));
        }
        let el = match &k {
            K::Slice(t) | K::Ptr(t) => *t,
            K::Str => U8,
            K::Adt(d, a) if *d == self.cx.list => a[0],
            K::Adt(d, _) if *d == self.cx.string => {
                x = self.to_view(x, STR);
                U8
            }
            K::Adt(..) if self.cx.user_method(self.r(x.ty), "at").is_some() => {
                return self.method_x(x, "at", &[], vec![(Mode::Read, i)], None, pos);
            }
            _ => {
                let t = self.show(x.ty);
                bail!(pos, "{t} no se puede usar con corchetes", "{t} cannot be indexed")
            }
        };
        let i = self.idx(i)?;
        Ok(self.x(XK::Index(Box::new(x), i), el, pos))
    }
    fn idx(&mut self, e: &Expr) -> R<BX> {
        let x = self.expr(e, Some(INT))?;
        if matches!(self.k(x.ty), K::Int(b, s) if (b, s) != (64, true)) {
            let p = x.pos;
            return Ok(Box::new(self.x(XK::Cast(Box::new(x), false), INT, p)));
        }
        Ok(Box::new(self.coerce(x, INT, true)?))
    }

    fn numeric(&mut self, op: &str, t: Ty, pos: Pos) -> R<()> {
        let k = self.k(t);
        let vk = if let K::Var(v) = k { Some(self.vars[v as usize].k) } else { None };
        let int = matches!(k, K::Int(..)) || matches!(vk, Some(VK::Int | VK::Lit));
        let ok = match op {
            "+" | "-" | "*" | "/" | "%" => int || matches!(k, K::F32 | K::F64) || vk == Some(VK::Float),
            "&" | "|" | "^" => int || k == K::Bool,
            _ => int,
        };
        if !ok {
            let s = self.show(t);
            let text = k == K::Str || matches!(k, K::Adt(d, _) if d == self.cx.string);
            if text && op == "+" {
                bail!(pos, "para unir textos usa \"{{a}}{{b}}\" o .push_str()", "to join strings use \"{{a}}{{b}}\" or .push_str()");
            }
            bail!(pos, "«{op}» no funciona con {s}", "`{op}` does not work on {s}");
        }
        Ok(())
    }

    fn binary(&mut self, op: &'static str, l: &Expr, r: &Expr, exp: Option<Ty>, pos: Pos) -> R<X> {
        if op == "&&" || op == "||" {
            let l = self.bx(l, BOOL)?;
            let r = self.bx(r, BOOL)?;
            return Ok(self.x(if op == "&&" { XK::And(l, r) } else { XK::Or(l, r) }, BOOL, pos));
        }
        let cmp = matches!(op, "==" | "!=" | "<" | ">" | "<=" | ">=");
        let mut lx = self.expr(l, if cmp { None } else { exp })?;
        if cmp {
            lx = self.auto(lx);
        }
        if !cmp {
            if let K::Adt(..) = self.k(lx.ty) {
                let m = match op {
                    "+" => "add",
                    "-" => "sub",
                    "*" => "mul",
                    "/" => "div",
                    _ => "rem",
                };
                if self.cx.user_method(self.r(lx.ty), m).is_some() {
                    return self.method_x(lx, m, &[], vec![(Mode::Read, r)], exp, pos);
                }
            }
            self.numeric(op, lx.ty, pos)?;
            let rx = self.expr(r, Some(lx.ty))?;
            let rx = self.coerce(rx, lx.ty, true)?;
            let t = lx.ty;
            return Ok(self.x(XK::Bin(op, Box::new(lx), Box::new(rx)), t, pos));
        }
        let rx = self.expr(r, Some(lx.ty))?;
        let rx = self.auto(rx);
        let text = |s: &Self, t: Ty| s.r(t) == STR || matches!(s.k(t), K::Adt(d, _) if d == s.cx.string);
        let (lx, rx) = if text(self, lx.ty) && text(self, rx.ty) {
            (self.coerce(lx, STR, false)?, self.coerce(rx, STR, false)?)
        } else {
            let slice = matches!(self.k(rx.ty), K::Slice(_));
            let lx = if slice { let t = rx.ty; self.coerce(lx, t, false)? } else { lx };
            let t = lx.ty;
            let rx = self.coerce(rx, t, false)?;
            (lx, rx)
        };
        if matches!(self.k(lx.ty), K::Closure(_)) || (self.r(lx.ty) == BOOL && op != "==" && op != "!=") {
            let t = self.show(lx.ty);
            bail!(pos, "«{op}» no funciona con {t}", "`{op}` does not work on {t}");
        }
        Ok(self.x(XK::Cmp(op, Box::new(lx), Box::new(rx)), BOOL, pos))
    }

    fn try_op(&mut self, a: &Expr, pos: Pos) -> R<X> {
        let mut x = self.expr(a, None)?;
        // `ok_or("falta el nombre")?`: el texto fijo se guarda como String si es lo que se devuelve.
        if let (K::Adt(d, a), K::Adt(e, b)) = (self.k(x.ty), self.k(self.ret)) {
            let string = self.cx.string_ty();
            if d == e && d == self.cx.result && self.r(a[1]) == STR && self.r(b[1]) == string {
                let fid = self.cx.free_fn("__owned_err", true).unwrap();
                x = self.call_fn(fid, None, Some(x), &[], vec![], None, pos)?;
            }
        }
        let (kx, kr) = (self.k(x.ty), self.k(self.ret));
        let (opt, res) = (self.cx.option, self.cx.result);
        let mode = Mode::Move;
        self.scopes.push(vec![]);
        let (val, arms_err) = match (&kx, &kr) {
            (K::Adt(d, a), K::Adt(e, _)) if *d == opt && *e == opt => (a[0], None),
            (K::Adt(d, a), K::Adt(e, b)) if *d == res && *e == res => {
                if !self.unify(a[1], b[1]) {
                    let (a, b) = (self.show(a[1]), self.show(b[1]));
                    bail!(pos, "este error es {a} y la función devuelve errores {b}: conviértelo con .map_err(...)",
                        "this error is {a} but the function returns {b} errors: convert it with .map_err(...)");
                }
                (a[0], Some(a[1]))
            }
            _ => {
                let (a, b) = (self.show(x.ty), self.show(self.ret));
                bail!(pos, "«?» necesita un Option o un Result en una función que devuelva lo mismo; esto es {a} y la función devuelve {b}",
                    "`?` needs an Option or Result in a function returning the same kind; this is {a} and the function returns {b}")
            }
        };
        let v = self.local_new("$v", val, false, pos);
        let ok = {
            let t = self.locals[v as usize].ty;
            let body = self.x(XK::Local(v), t, pos);
            self.locals[v as usize].last_use = body.ord;
            TArm { pat: TP { k: TPK::Variant(0, vec![TP { k: TPK::Bind(v), ty: val }]), ty: x.ty }, guard: None, body }
        };
        let ret = self.ret;
        let (args, pats) = match arms_err {
            None => (vec![], vec![]),
            Some(et) => {
                let e = self.local_new("$e", et, false, pos);
                let ex = self.x(XK::Local(e), et, pos);
                self.locals[e as usize].last_use = ex.ord;
                (vec![(0, ex)], vec![TP { k: TPK::Bind(e), ty: et }])
            }
        };
        let mk = self.x(XK::Make(1, args), ret, pos);
        let body = self.x(XK::Return(Some(Box::new(mk))), NEVER, pos);
        let bad = TArm { pat: TP { k: TPK::Variant(1, pats), ty: x.ty }, guard: None, body };
        self.scopes.pop();
        Ok(self.x(XK::Match { scrut: Box::new(x), mode, arms: vec![ok, bad] }, val, pos))
    }

    fn fresh_env(&mut self, g: &[Name], pos: Pos) -> Vec<(Name, Ty)> {
        g.iter().map(|g| (*g, self.fresh(VK::Any, pos))).collect()
    }

    fn struct_lit(&mut self, n: Name, targs: &[TypeE], fields: &[(Name, Expr)], exp: Option<Ty>, pos: Pos) -> R<X> {
        let Some(id) = self.cx.adt_by_name.get(n).copied() else {
            bail!(pos, "no existe el tipo «{n}»", "unknown type `{n}`");
        };
        let d = self.cx.adts[id as usize].clone();
        if d.is_enum {
            bail!(pos, "«{n}» es un enum: crea una variante con {n}.Variante(...)", "`{n}` is an enum: build a variant with {n}.Variant(...)");
        }
        let env = self.fresh_env(&d.generics, pos);
        let t = self.cx.mk(K::Adt(id, env.iter().map(|e| e.1).collect()));
        for (e, a) in env.iter().zip(targs) {
            let a = self.lower(a, pos)?;
            self.unify(e.1, a);
        }
        if let Some(e) = exp {
            self.try_unify(t, e);
        }
        let mut xs: Vec<(u32, X)> = vec![];
        for (f, e) in fields {
            let Some(i) = d.variants[0].1.iter().position(|x| x.0 == *f) else {
                match similar(f, d.variants[0].1.iter().map(|x| x.0)) {
                    Some(s) => bail!(e.pos, "{n} no tiene el campo «{f}»; ¿querías decir «{s}»?", "{n} has no field `{f}`; did you mean `{s}`?"),
                    None => bail!(e.pos, "{n} no tiene el campo «{f}»", "{n} has no field `{f}`"),
                }
            };
            if xs.iter().any(|x| x.0 == i as u32) {
                bail!(e.pos, "el campo «{f}» está repetido", "field `{f}` is repeated");
            }
            let ft = self.cx.lower(&d.variants[0].1[i].1, &env, true)?;
            xs.push((i as u32, *self.bx(e, ft)?));
        }
        let miss: Vec<_> = d.variants[0].1.iter().enumerate().filter(|(i, _)| !xs.iter().any(|x| x.0 == *i as u32)).map(|(_, f)| f.0).collect();
        if !miss.is_empty() {
            let m = miss.join(", ");
            bail!(pos, "a {n} le faltan campos: {m}", "{n} is missing fields: {m}");
        }
        let x = self.x(XK::Make(0, xs), t, pos);
        // Los valores inventados se filtran aparte.
        if self.law(t).is_none() || self.is_std {
            return Ok(x);
        }
        self.scopes.push(vec![]);
        let l = self.local_new("$s", t, false, pos);
        let set = self.x(XK::Let(l, Box::new(x)), UNIT, pos);
        let s = self.raw(l, pos);
        let ok = self.lawful(&s, pos)?;
        let s = self.raw(l, pos);
        self.scopes.pop();
        Ok(self.x(XK::Block(vec![set, ok], Some(Box::new(s))), t, pos))
    }

    fn variant(&mut self, en: Option<Name>, n: Name, exp: Option<Ty>, pos: Pos) -> R<Option<(u32, u32)>> {
        let Some(c) = self.cx.variants.get(n) else { return Ok(None) };
        let hint = exp.and_then(|t| if let K::Adt(d, _) = self.k(t) { Some(d) } else { None });
        let c: Vec<_> = c.iter().copied().filter(|(a, _)| en.is_none_or(|e| self.cx.adts[*a as usize].name == e)).collect();
        if let Some(x) = c.iter().find(|x| Some(x.0) == hint) {
            return Ok(Some(*x));
        }
        if c.len() > 1 {
            let (a, b) = (self.cx.adts[c[0].0 as usize].name, self.cx.adts[c[1].0 as usize].name);
            bail!(pos, "«{n}» existe en varios enum: escribe {a}.{n} o {b}.{n}", "`{n}` exists in several enums: write {a}.{n} or {b}.{n}");
        }
        Ok(c.first().copied())
    }

    fn make_variant(&mut self, a: u32, v: u32, args: &[Arg], exp: Option<Ty>, pos: Pos) -> R<X> {
        let d = self.cx.adts[a as usize].clone();
        let env = self.fresh_env(&d.generics, pos);
        let t = self.cx.mk(K::Adt(a, env.iter().map(|e| e.1).collect()));
        if let Some(e) = exp {
            self.try_unify(t, e);
        }
        let (n, fs) = &d.variants[v as usize];
        if fs.len() != args.len() {
            let (w, g) = (fs.len(), args.len());
            bail!(pos, "«{n}» lleva {w} valores y le has dado {g}", "`{n}` takes {w} values but got {g}");
        }
        let mut xs = vec![];
        for (i, (f, a)) in fs.iter().zip(args).enumerate() {
            let ft = self.cx.lower(&f.1, &env, true)?;
            xs.push((i as u32, *self.bx(&a.e, ft)?));
        }
        Ok(self.x(XK::Make(v, xs), t, pos))
    }

    // ---- patrones ----
    fn pat(&mut self, p: &Pat, ty: Ty, mode: Mode) -> R<TP> {
        let pos = p.pos;
        // A través de una vista solo se mira.
        let (inner, imode) = match self.k(ty) {
            K::Ref(t) => (t, Mode::Read),
            K::RefMut(t) => (t, Mode::Mut),
            _ => (ty, mode),
        };
        let k = match &p.k {
            P::Wild => TPK::Wild,
            P::Bind(n) => {
                if self.scopes.last().unwrap().iter().any(|x| x.0 == *n && self.locals[x.1 as usize].pos.line == pos.line && self.locals[x.1 as usize].pos != pos) && *n != "_" {
                    bail!(pos, "«{n}» aparece dos veces en el patrón", "`{n}` appears twice in the pattern");
                }
                let is_ref = matches!(self.k(ty), K::Ref(_));
                let t = match mode {
                    Mode::Mut if !is_ref => self.cx.mk(K::RefMut(ty)),
                    Mode::Read if !self.is_copy(ty) => self.cx.mk(K::Ref(ty)),
                    _ => ty,
                };
                TPK::Bind(self.local_new(n, t, false, pos))
            }
            P::Int(v) => {
                let v = *v;
                let t = self.fresh(VK::Int, pos);
                if !self.unify(inner, t) || matches!(self.k(inner), K::F64 | K::F32) {
                    let t = self.show(inner);
                    bail!(pos, "esperaba un patrón de tipo {t}", "expected a pattern of type {t}");
                }
                self.nums.push((pos, v as i128, inner));
                TPK::Int(v as i128)
            }
            P::Char(v) => {
                let t = if *v < 128 { self.fresh(VK::CharLit, pos) } else { CHAR };
                if !self.unify(inner, t) {
                    let t = self.show(inner);
                    bail!(pos, "esperaba un patrón de tipo {t}", "expected a pattern of type {t}");
                }
                TPK::Int(*v as i128)
            }
            P::Range(a, b, ch) => {
                let t = self.fresh(if *ch { VK::CharLit } else { VK::Int }, pos);
                if !self.unify(inner, t) || matches!(self.k(inner), K::F64 | K::F32) {
                    let t = self.show(inner);
                    bail!(pos, "esperaba un patrón de tipo {t}", "expected a pattern of type {t}");
                }
                self.nums.extend([(pos, *a as i128, inner), (pos, *b as i128, inner)]);
                TPK::Range(*a, *b)
            }
            P::Bool(b) => {
                if !self.unify(inner, BOOL) {
                    let t = self.show(inner);
                    bail!(pos, "esperaba un patrón de tipo {t}", "expected a pattern of type {t}");
                }
                TPK::Int(*b as i128)
            }
            P::Str(s) => {
                if self.r(inner) != STR && !matches!(self.k(inner), K::Adt(d, _) if d == self.cx.string) {
                    let t = self.show(inner);
                    bail!(pos, "esperaba un patrón de tipo {t}", "expected a pattern of type {t}");
                }
                TPK::Str(s.as_str().into())
            }
            P::Tuple(v) => {
                let K::Tuple(ts) = self.k(inner) else {
                    let t = self.show(inner);
                    bail!(pos, "esto es {t}, no una tupla", "this is {t}, not a tuple")
                };
                if ts.len() != v.len() {
                    let (a, b) = (ts.len(), v.len());
                    bail!(pos, "la tupla tiene {a} valores y el patrón {b}", "the tuple has {a} values but the pattern has {b}");
                }
                let ps = v.iter().zip(ts).map(|(p, t)| self.pat(p, t, imode)).collect::<R<Vec<_>>>()?;
                TPK::Variant(0, ps)
            }
            P::Variant(en, n, args) => {
                let Some((a, v)) = self.variant(*en, n, Some(inner), pos)? else {
                    bail!(pos, "no existe la variante «{n}»", "unknown variant `{n}`");
                };
                let d = self.cx.adts[a as usize].clone();
                let env = self.fresh_env(&d.generics, pos);
                let t = self.cx.mk(K::Adt(a, env.iter().map(|e| e.1).collect()));
                if !self.unify(t, inner) {
                    let (a, b) = (d.name, self.show(inner));
                    bail!(pos, "«{n}» es de {a}, pero el valor es {b}", "`{n}` belongs to {a}, but the value is {b}");
                }
                let fs = &d.variants[v as usize].1;
                if fs.len() != args.len() {
                    let (w, g) = (fs.len(), args.len());
                    bail!(pos, "«{n}» lleva {w} valores y el patrón tiene {g}", "`{n}` has {w} values but the pattern has {g}");
                }
                let mut ps = vec![];
                for (f, p) in fs.iter().zip(args) {
                    let ft = self.cx.lower(&f.1, &env, true)?;
                    ps.push(self.pat(p, ft, imode)?);
                }
                TPK::Variant(v, ps)
            }
            P::Or(v) => {
                let n = self.locals.len();
                let ps = v.iter().map(|p| self.pat(p, ty, mode)).collect::<R<Vec<_>>>()?;
                if self.locals.len() != n {
                    bail!(pos, "las alternativas con | no pueden guardar valores en variables", "alternatives with | cannot bind variables");
                }
                TPK::Or(ps)
            }
        };
        Ok(TP { k, ty })
    }

    /// Busca un caso que ninguna rama cubra. `None` si están todos.
    fn missing(&mut self, rows: &[Vec<&TP>], tys: &[Ty]) -> Option<Vec<String>> {
        let Some(&t0) = tys.first() else {
            return if rows.is_empty() { Some(vec![]) } else { None };
        };
        // Las alternativas se abren en varias filas.
        let mut flat: Vec<Vec<&TP>> = vec![];
        for r in rows {
            let mut st = vec![r[0]];
            while let Some(p) = st.pop() {
                if let TPK::Or(v) = &p.k {
                    st.extend(v.iter())
                } else {
                    let mut n = r.clone();
                    n[0] = p;
                    flat.push(n);
                }
            }
        }
        let mut t = t0;
        while let K::Ref(u) | K::RefMut(u) = self.k(t) {
            t = u;
        }
        let k = self.k(t);
        let wild = |p: &TP| matches!(p.k, TPK::Wild | TPK::Bind(_));
        if k == K::Bool {
            for b in [0, 1] {
                let sub: Vec<Vec<&TP>> = flat.iter().filter(|r| wild(r[0]) || matches!(r[0].k, TPK::Int(v) if v == b)).map(|r| r[1..].to_vec()).collect();
                if let Some(mut w) = self.missing(&sub, &tys[1..]) {
                    w.insert(0, if b == 1 { "true" } else { "false" }.into());
                    return Some(w);
                }
            }
            return None;
        }
        let shapes: Vec<(String, Vec<Ty>)> = match &k {
            K::Tuple(v) => vec![(String::new(), v.clone())],
            K::Adt(d, args) if self.cx.adts[*d as usize].is_enum => {
                let d = self.cx.adts[*d as usize].clone();
                let env: Vec<_> = d.generics.iter().copied().zip(args.iter().copied()).collect();
                d.variants.iter().map(|v| (v.0.to_string(), v.1.iter().map(|f| self.cx.lower(&f.1, &env, true).unwrap()).collect())).collect()
            }
            _ => {
                let sub: Vec<Vec<&TP>> = flat.iter().filter(|r| wild(r[0])).map(|r| r[1..].to_vec()).collect();
                let mut w = self.missing(&sub, &tys[1..])?;
                w.insert(0, "_".into());
                return Some(w);
            }
        };
        let any = TP { k: TPK::Wild, ty: UNIT };
        for (i, (name, fs)) in shapes.iter().enumerate() {
            let mut sub: Vec<Vec<&TP>> = vec![];
            for r in &flat {
                let mut n: Vec<&TP> = match &r[0].k {
                    TPK::Variant(v, ps) if *v as usize == i => ps.iter().collect(),
                    TPK::Variant(..) => continue,
                    _ => vec![&any; fs.len()],
                };
                n.extend(&r[1..]);
                sub.push(n);
            }
            let mut ts = fs.clone();
            ts.extend(&tys[1..]);
            if let Some(w) = self.missing(&sub, &ts) {
                let (a, rest) = w.split_at(fs.len());
                let s = if fs.is_empty() { name.clone() } else { format!("{name}({})", a.join(", ")) };
                let mut out = vec![s];
                out.extend(rest.iter().cloned());
                return Some(out);
            }
        }
        None
    }

    fn match_expr(&mut self, mode: Mode, s: &Expr, arms: &[Arm], exp: Option<Ty>, pos: Pos) -> R<X> {
        let mut x = self.expr(s, None)?;
        let mode = match mode {
            Mode::Read if !Self::is_place(&x) => Mode::Move,
            Mode::Mut => {
                self.check_mut(&x)?;
                self.lent(&mut x)?;
                Mode::Mut
            }
            m => m,
        };
        let sty = x.ty;
        let unit = exp.is_some_and(|t| self.r(t) == UNIT);
        let res = exp.unwrap_or_else(|| self.fresh(VK::Any, pos));
        let mut out: Vec<TArm> = vec![];
        let mut never = true;
        for a in arms {
            self.scopes.push(vec![]);
            let pat = self.pat(&a.pat, sty, mode)?;
            let guard = match &a.guard {
                Some(g) => Some(*self.bx(g, BOOL)?),
                None => None,
            };
            let body = if unit {
                self.stmt(&a.body)?
            } else {
                let b = self.expr(&a.body, Some(res))?;
                self.branch(b, res)?
            };
            never &= body.ty == NEVER;
            self.scopes.pop();
            out.push(TArm { pat, guard, body });
        }
        let rows: Vec<Vec<&TP>> = out.iter().filter(|a| a.guard.is_none()).map(|a| vec![&a.pat]).collect();
        if let Some(w) = self.missing(&rows, &[sty]) {
            let w = &w[0];
            bail!(pos, "a este match le falta el caso {w}", "this match does not cover {w}");
        }
        let ty = self.join_ty(res, never);
        Ok(self.x(XK::Match { scrut: Box::new(x), mode, arms: out }, ty, pos))
    }

    fn for_loop(&mut self, m: bool, p: &Pat, s: &Expr, b: &Expr, pos: Pos) -> R<X> {
        self.scopes.push(vec![]);
        if let E::Range(lo, hi, incl) = &s.k {
            let zero = Expr { pos, k: E::Int(0) };
            let Some(hi) = hi else {
                bail!(pos, "falta el final del rango", "missing end of range");
            };
            let lo = self.expr(lo.as_deref().unwrap_or(&zero), None)?;
            let hi = self.bx(hi, lo.ty)?;
            let t = lo.ty;
            self.numeric("<<", t, pos)?;
            let mk = self.enter_loop();
            let n = match p.k {
                P::Bind(n) => n,
                P::Wild => "_",
                _ => bail!(p.pos, "aquí va un nombre", "expected a name here"),
            };
            let var = self.local_new(n, t, false, p.pos);
            self.loops.push(false);
            let body = Box::new(self.expr(b, Some(UNIT))?);
            self.loops.pop();
            self.exit_loop(mk);
            self.scopes.pop();
            return Ok(self.x(XK::ForRange { var, lo: Box::new(lo), hi, incl: *incl, body }, UNIT, pos));
        }
        let mut x = self.expr(s, None)?;
        if m {
            self.check_mut(&x)?;
            self.lent(&mut x)?;
        }
        while matches!(self.k(x.ty), K::Adt(d, _) if d == self.cx.boxed) {
            x = self.unbox(x).unwrap();
        }
        let el = match self.k(x.ty) {
            K::Adt(d, a) if d == self.cx.list => Some(a[0]),
            K::Slice(t) => Some(t),
            _ => None,
        };
        if let Some(el) = el {
            let st = self.cx.mk(K::Slice(el));
            let x = self.coerce(x, st, false)?;
            let seq = self.local_new("$seq", st, m, pos);
            self.locals[seq as usize].wview = m;
            let mk = self.enter_loop();
            let et = if m { self.cx.mk(K::RefMut(el)) } else if self.is_copy(el) { el } else { self.cx.mk(K::Ref(el)) };
            let (n, simple) = match p.k {
                P::Bind(n) => (n, true),
                P::Wild => ("_", true),
                _ => ("$el", false),
            };
            let elem = self.local_new(n, et, false, p.pos);
            self.loops.push(false);
            let body = if simple {
                self.expr(b, Some(UNIT))?
            } else {
                let ex = self.local(elem, pos);
                self.irrefutable(p, ex, if m { Mode::Mut } else { Mode::Read }, b)?
            };
            self.loops.pop();
            self.exit_loop(mk);
            self.locals[seq as usize].last_use = self.ord;
            self.scopes.pop();
            return Ok(self.x(XK::ForEach { seq, init: Box::new(x), elem, body: Box::new(body) }, UNIT, pos));
        }
        let t = self.r(x.ty);
        if self.cx.user_method(t, "iter").is_some() {
            x = self.method_x(x, "iter", &[], vec![], None, pos)?;
        }
        if m || self.cx.user_method(self.r(x.ty), "next").is_none() {
            let t = self.show(x.ty);
            bail!(s.pos, "no se puede recorrer un {t} con for", "cannot loop over a {t}");
        }
        let x = self.valueize(x);
        let it = self.local_new("$it", x.ty, true, pos);
        let let_ = self.x(XK::Let(it, Box::new(x)), UNIT, pos);
        let mk = self.enter_loop();
        let itx = self.local(it, pos);
        let next = self.method_x(itx, "next", &[], vec![], None, pos)?;
        let K::Adt(_, a) = self.k(next.ty) else { unreachable!() };
        self.scopes.push(vec![]);
        let pat = self.pat(p, a[0], Mode::Move)?;
        if let Some(w) = self.missing(&[vec![&pat]], &[a[0]]) {
            let w = &w[0];
            bail!(p.pos, "este patrón no cubre {w}", "this pattern does not cover {w}");
        }
        self.loops.push(true);
        let body = self.expr(b, Some(UNIT))?;
        self.loops.pop();
        self.scopes.pop();
        let brk = self.x(XK::Break, NEVER, pos);
        let nt = next.ty;
        let arms = vec![
            TArm { pat: TP { k: TPK::Variant(0, vec![pat]), ty: nt }, guard: None, body },
            TArm { pat: TP { k: TPK::Wild, ty: nt }, guard: None, body: brk },
        ];
        let mx = self.x(XK::Match { scrut: Box::new(next), mode: Mode::Move, arms }, UNIT, pos);
        self.exit_loop(mk);
        let lp = self.x(XK::Loop(Box::new(mx)), UNIT, pos);
        self.scopes.pop();
        Ok(self.x(XK::Block(vec![let_, lp], None), UNIT, pos))
    }

    /// Se calcula con un bucle que para en cuanto lo sabe:
    /// { var $ok = true; for i in s { if !c { $ok = false; break } }; $ok }
    fn quant(&mut self, any: bool, p: &Pat, s: &Expr, b: &Expr, pos: Pos) -> R<X> {
        let mk = |k| Expr { pos, k };
        let ok = || mk(E::Name("$ok", vec![]));
        // `all (a, b) in l { … }`: el patrón, en un `match` sobre cada elemento.
        let (p, b) = match p.k {
            P::Bind(_) | P::Wild => (p.clone(), b.clone()),
            _ => {
                let arm = Arm { pat: p.clone(), guard: None, body: b.clone() };
                (Pat { pos: p.pos, k: P::Bind("$e") }, Expr { pos: b.pos, k: E::Match(Mode::Read, Box::new(Expr { pos: p.pos, k: E::Name("$e", vec![]) }), vec![arm]) })
            }
        };
        let c = if any { b.clone() } else { Expr { pos: b.pos, k: E::Not(Box::new(b.clone())) } };
        let stop = mk(E::Block(vec![mk(E::Assign(Box::new(ok()), Box::new(mk(E::Bool(any))))), mk(E::Break)]));
        let test = mk(E::Block(vec![mk(E::If(Box::new(c), Box::new(stop), None))]));
        let first = mk(E::Let { pat: Pat { pos, k: P::Bind("$ok") }, mutable: true, ty: None, init: Box::new(mk(E::Bool(!any))), els: None });
        let run = mk(E::Block(vec![first, mk(E::For(false, p, Box::new(s.clone()), Box::new(test))), ok()]));
        let x = self.expr(&run, Some(BOOL))?;
        if !matches!(&x.k, XK::Block(v, _) if matches!(v[1].k, XK::ForRange { .. } | XK::ForEach { .. })) {
            bail!(s.pos, "«all» y «any» van con un rango (0..n) o con una lista", "`all` and `any` take a range (0..n) or a list");
        }
        Ok(self.x(XK::Quant(any, Rc::new(x)), BOOL, pos))
    }
    /// `old(e)`: lo que valía `e` al entrar en la función. Se copia entonces.
    fn old(&mut self, e: &Expr, pos: Pos) -> R<X> {
        let Some(olds) = self.olds.take() else {
            bail!(pos, "«old» solo vale en un ensures: es lo que valía algo al entrar en la función", "`old` is only allowed in `ensures`: it is the value something had when the function started");
        };
        // Al entrar solo existen los parámetros.
        let mut params = self.scopes[0].clone();
        params.retain(|(n, _)| *n != "result" && !n.starts_with('$'));
        let was = std::mem::replace(&mut self.scopes, vec![params]);
        let x = self.expr(e, None);
        let x = x.and_then(|x| {
            let (t, p) = (self.r(x.ty), x.pos);
            Ok(match self.k(t) {
                K::Slice(_) => self.method_x(x, "to_list", &[], vec![], None, p)?,
                K::Str => self.method_x(x, "to_string", &[], vec![], None, p)?,
                _ if self.is_copy(t) => x,
                _ if Self::is_place(&x) => self.method_x(x, "clone", &[], vec![], None, p)?,
                _ => x,
            })
        });
        self.scopes = was;
        self.olds = Some(olds);
        let x = x?;
        let t = self.r(x.ty);
        if self.cx.has_view(t) {
            bail!(pos, "«old» necesita una copia, y esto lleva dentro vistas de otros datos", "`old` needs a copy, and this holds views of other data");
        }
        let l = self.local_new("$old", t, false, pos);
        // No tiene nombre: solo se llega a ella por este `old`.
        self.scopes.last_mut().unwrap().pop();
        let init = self.x(XK::Let(l, Box::new(x)), UNIT, pos);
        self.olds.as_mut().unwrap().push(init);
        Ok(self.local(l, pos))
    }

    fn irrefutable(&mut self, p: &Pat, x: X, mode: Mode, b: &Expr) -> R<X> {
        self.scopes.push(vec![]);
        let t = x.ty;
        let pat = self.pat(p, t, mode)?;
        if let Some(w) = self.missing(&[vec![&pat]], &[t]) {
            let w = &w[0];
            bail!(p.pos, "este patrón no cubre {w}", "this pattern does not cover {w}");
        }
        let body = self.expr(b, Some(UNIT))?;
        self.scopes.pop();
        let pos = p.pos;
        Ok(self.x(XK::Match { scrut: Box::new(x), mode, arms: vec![TArm { pat, guard: None, body }] }, UNIT, pos))
    }

    // ---- llamadas ----
    fn call(&mut self, f: &Expr, args: &[Arg], exp: Option<Ty>, pos: Pos) -> R<X> {
        match &f.k {
            E::Name(n, targs) => {
                if *n == MARK {
                    self.ask_names();
                }
                if let Some(l) = self.lookup(n) {
                    let Some((ps, ret)) = self.fnsigs.get(&l).cloned() else {
                        bail!(pos, "«{n}» no es una función", "`{n}` is not a function");
                    };
                    if ps.len() != args.len() {
                        let (w, g) = (ps.len(), args.len());
                        bail!(pos, "«{n}» necesita {w} argumentos y le has dado {g}", "`{n}` takes {w} arguments but got {g}");
                    }
                    self.local(l, pos);
                    let mut xs = vec![];
                    for ((m, t), a) in ps.into_iter().zip(args) {
                        xs.push((m, self.arg(m, a.mode, &a.e, t, n)?));
                    }
                    let x = self.x(XK::CallLocal(l, xs), ret, pos);
                    return self.called(x);
                }
                match *n {
                    "print" | "eprint" | "write" | "panic" => {
                        let mut parts = vec![];
                        for (i, a) in args.iter().enumerate() {
                            if i > 0 {
                                parts.push(FP::Lit(" ".into()));
                            }
                            match &a.e.k {
                                E::Str(s) => parts.push(FP::Lit(s.clone())),
                                E::Fmt(p) => parts.extend(self.parts(p)?),
                                _ => {
                                    let x = self.expr(&a.e, None)?;
                                    parts.push(FP::Val(x, String::new()))
                                }
                            }
                        }
                        if *n == "panic" {
                            return Ok(self.x(XK::Panic(parts), NEVER, pos));
                        }
                        return Ok(self.x(XK::Print { parts, err: *n == "eprint", nl: *n != "write" }, UNIT, pos));
                    }
                    "assert" if !args.is_empty() => {
                        let c = self.bx(&args[0].e, BOOL)?;
                        let c = Box::new(self.x(XK::Not(c), BOOL, pos));
                        let parts = match args.get(1).map(|a| &a.e.k) {
                            Some(E::Str(s)) => vec![FP::Lit(s.clone())],
                            Some(E::Fmt(p)) => self.parts(p)?,
                            _ => vec![FP::Lit("assert: la condición es falsa / condition is false".into())],
                        };
                        let p = Box::new(self.x(XK::Panic(parts), NEVER, pos));
                        return Ok(self.x(XK::If(c, p, None), UNIT, pos));
                    }
                    "old" if args.len() == 1 && self.cx.free_fn(n, self.is_std).is_none() => return self.old(&args[0].e, pos),
                    _ => {}
                }
                if self.is_std && n.starts_with("__") && self.cx.free_fn(n, true).is_none() {
                    return self.intrinsic(n, targs, args, pos);
                }
                if let Some(fid) = self.cx.free_fn(n, self.is_std) {
                    if n.starts_with("__") && !self.is_std {
                        bail!(pos, "«{n}» es interna de la biblioteca", "`{n}` is internal to the library");
                    }
                    let args = args.iter().map(|a| (a.mode, &a.e)).collect();
                    self.at = Some(f.pos);
                    return self.call_fn(fid, None, None, targs, args, exp, pos);
                }
                if let Some((a, v)) = self.variant(None, n, exp, pos)? {
                    return self.make_variant(a, v, args, exp, pos);
                }
                match similar(n, self.cx.globals().into_iter().chain(["print", "panic", "assert", "write"])) {
                    Some(s) => bail!(f.pos, "no existe la función «{n}»; ¿querías decir «{s}»?", "function `{n}` not found; did you mean `{s}`?"),
                    None => bail!(f.pos, "no existe la función «{n}»", "function `{n}` not found"),
                }
            }
            E::Field(b, m, targs) => {
                if let E::Name(t, tt) = &b.k {
                    if self.lookup(t).is_none() && self.cx.constant(t, self.is_std).is_none() {
                        if let Some((a, v)) = self.variant(Some(t), m, exp, pos)? {
                            return self.make_variant(a, v, args, exp, pos);
                        }
                        // Función asociada: Tipo.nombre(...)
                        let st = if tt.is_empty() && self.cx.adt_by_name.contains_key(t) {
                            let id = self.cx.adt_by_name[t];
                            let g = self.cx.adts[id as usize].generics.clone();
                            let env = self.fresh_env(&g, pos);
                            self.cx.mk(K::Adt(id, env.iter().map(|e| e.1).collect()))
                        } else {
                            match self.lower(&TypeE::Name(b.pos, t, tt.clone()), b.pos) {
                                Ok(t) => t,
                                Err(e) if t.chars().next().unwrap().is_uppercase() => return Err(e),
                                Err(_) => bail!(b.pos, "no existe «{t}»", "`{t}` not found"),
                            }
                        };
                        let h = self.cx.head(st).unwrap_or("");
                        let Some(fid) = self.cx.methods.get(&(h, *m)).copied() else {
                            bail!(f.pos.after(), "«{t}» no tiene la función «{m}»", "`{t}` has no function `{m}`");
                        };
                        let args = args.iter().map(|a| (a.mode, &a.e)).collect();
                        self.at = Some(f.pos.after());
                        return self.call_fn(fid, Some(st), None, targs, args, exp, pos);
                    }
                }
                let x = self.expr(b, None)?;
                self.at = Some(f.pos.after());
                self.method(x, m, targs, args, exp, pos)
            }
            _ => bail!(pos, "esto no se puede llamar como función", "this cannot be called"),
        }
    }

    fn method(&mut self, x: X, m: Name, targs: &[TypeE], args: &[Arg], exp: Option<Ty>, pos: Pos) -> R<X> {
        self.method_x(x, m, targs, args.iter().map(|a| (a.mode, &a.e)).collect(), exp, pos)
    }

    fn method_x(&mut self, mut x: X, m: Name, targs: &[TypeE], args: Vec<(Mode, &Expr)>, exp: Option<Ty>, pos: Pos) -> R<X> {
        let first = x.ty;
        let at = self.at.take();
        if m == MARK {
            self.ask_members(first);
        }
        loop {
            let t = self.r(x.ty);
            if let K::Var(v) = self.k(t) {
                let d = match self.vars[v as usize].k {
                    VK::Int | VK::Lit => INT,
                    VK::Float => F64,
                    VK::CharLit => CHAR,
                    VK::Any => bail!(pos, "todavía no sé de qué tipo es esto: escribe el tipo al declararlo", "the type is not known yet: write it in the declaration"),
                };
                self.unify(t, d);
                continue;
            }
            if let Some(fid) = self.cx.head(t).and_then(|h| self.cx.methods.get(&(h, m)).copied()) {
                if !self.cx.fns[fid].params.first().is_some_and(|p| p.name == "self") {
                    let s = self.show(t);
                    bail!(pos, "«{m}» no recibe self: llámala como {s}.{m}(...)", "`{m}` does not take self: call it as {s}.{m}(...)");
                }
                self.at = at;
                return self.call_fn(fid, None, Some(x), targs, args, exp, pos);
            }
            if m == "clone" && args.is_empty() {
                return Ok(self.x(XK::Clone(Box::new(x)), t, pos));
            }
            match self.k(t) {
                K::Adt(d, _) if d == self.cx.boxed => x = self.unbox(x).unwrap(),
                K::Adt(d, a) if d == self.cx.list => {
                    let s = self.cx.mk(K::Slice(a[0]));
                    x = self.to_view(x, s)
                }
                K::Adt(d, _) if d == self.cx.string => x = self.to_view(x, STR),
                _ if m == "to_string" && args.is_empty() => {
                    let s = self.cx.string_ty();
                    return Ok(self.x(XK::Fmt(vec![FP::Val(x, String::new())]), s, pos));
                }
                _ => {
                    let s = self.show(first);
                    let mut heads = vec![self.cx.head(self.r(first)).unwrap_or("")];
                    heads.push(self.cx.head(t).unwrap_or(""));
                    let names: Vec<Name> = self.cx.methods.keys().filter(|k| heads.contains(&k.0)).map(|k| k.1).collect();
                    if matches!(m, "iter" | "into_iter" | "iter_mut") {
                        bail!(at.unwrap_or(pos), "aquí no hace falta «{m}»: usa la lista directamente, como en l.map(...) o for x in l", "no need for `{m}` here: use the list itself, as in l.map(...) or for x in l");
                    }
                    // Lo que se recorre pieza a pieza (`words`, `chars`…) pasa a lista para usar lo de las listas.
                    let slice = self.cx.mk(K::Slice(UNIT));
                    if let (true, Some(h)) = (names.contains(&"to_list") && names.contains(&"next"), self.cx.head(slice)) {
                        if self.cx.methods.contains_key(&(h, m)) {
                            bail!(at.unwrap_or(pos), "{s} no tiene el método «{m}», pero una lista sí: .to_list().{m}(...)", "{s} has no method `{m}`, but a list does: .to_list().{m}(...)");
                        }
                    }
                    match similar(m, names.into_iter()) {
                        Some(w) => bail!(at.unwrap_or(pos), "{s} no tiene el método «{m}»; ¿querías decir «{w}»?", "{s} has no method `{m}`; did you mean `{w}`?"),
                        None => bail!(at.unwrap_or(pos), "{s} no tiene el método «{m}»", "{s} has no method `{m}`"),
                    }
                }
            }
        }
    }

    fn arg(&mut self, want: Mode, got: Mode, e: &Expr, t: Ty, f: &str) -> R<X> {
        match want {
            Mode::Mut => {
                if got != Mode::Mut {
                    bail!(e.pos, "«{f}» va a cambiar este valor: escribe mut delante", "`{f}` will change this value: write `mut` before it");
                }
                let x = self.expr(e, None)?;
                if !Self::is_place(&x) && !matches!(x.k, XK::SliceRange(..)) {
                    bail!(e.pos, "con mut hay que pasar una variable, un campo o un elemento", "`mut` needs a variable, field or element");
                }
                // En la biblioteca puede ser un hueco con una referencia: `coerce` decide cuál se cambia.
                if !(self.is_std && matches!(&x.k, XK::Deref(i) if matches!(self.k(i.ty), K::Ref(_)))) {
                    self.check_mut(&x)?;
                }
                self.coerce(x, t, false)
            }
            _ if got == Mode::Mut => bail!(e.pos, "«{f}» no cambia este valor: quita mut", "`{f}` does not change this value: remove `mut`"),
            _ => {
                let x = self.expr(e, Some(t))?;
                self.coerce(x, t, want == Mode::Move)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn call_fn(&mut self, fid: usize, st: Option<Ty>, recv: Option<X>, targs: &[TypeE], args: Vec<(Mode, &Expr)>, exp: Option<Ty>, pos: Pos) -> R<X> {
        let d = self.cx.fns[fid].clone();
        let n = d.name;
        if let Some(at) = self.at.take() {
            self.see(at, Seen::Fn(fid));
        }
        let env = self.fresh_env(&d.generics, pos);
        if targs.len() > env.len() {
            bail!(pos, "«{n}» no lleva tantos tipos entre < >", "too many type arguments for `{n}`");
        }
        for (e, t) in env[env.len() - targs.len()..].iter().zip(targs) {
            let t = self.lower(t, pos)?;
            self.unify(e.1, t);
        }
        if let (Some(st), Some(t)) = (st, &d.self_ty) {
            let t = self.cx.lower(t, &env, true)?;
            self.unify(t, st);
        }
        let has_recv = recv.is_some() as usize;
        if d.params.len() != args.len() + has_recv {
            let (w, g) = (d.params.len() - has_recv, args.len());
            bail!(pos, "«{n}» necesita {w} argumentos y le has dado {g}", "`{n}` takes {w} arguments but got {g}");
        }
        let mut out = vec![];
        if let Some(x) = recv {
            let p = &d.params[0];
            let t = self.lower_in(&p.ty, &env, pos)?;
            if p.mode == Mode::Mut {
                self.check_mut(&x)?;
            }
            out.push((p.mode, self.coerce(x, t, p.mode == Mode::Move)?));
        }
        let ret = {
            let s = std::mem::replace(&mut self.is_std, d.is_std);
            let r = self.lower_in(&d.ret, &env, pos);
            self.is_std = s;
            r?
        };
        if let Some(e) = exp {
            if !d.generics.is_empty() {
                self.try_unify(ret, e);
            }
        }
        let mut full_targs: Vec<Ty> = env.iter().map(|e| e.1).collect();
        for (p, (mode, e)) in d.params[has_recv..].iter().zip(args) {
            if let TypeE::Fn(ps, r, _) = &p.ty {
                let ps = ps.iter().map(|(m, t)| Ok((*m, self.lower_in(t, &env, pos)?))).collect::<R<Vec<_>>>()?;
                let r = self.lower_in(r, &env, pos)?;
                let x = self.closure_arg(e, ps, r)?;
                full_targs.push(x.ty);
                out.push((Mode::Read, x));
                continue;
            }
            let s = std::mem::replace(&mut self.is_std, d.is_std);
            let t = self.lower_in(&p.ty, &env, pos);
            self.is_std = s;
            out.push((p.mode, self.arg(p.mode, mode, e, t?, n)?));
        }
        let x = self.x(XK::Call { fid, targs: full_targs, args: out }, ret, pos);
        self.called(x)
    }

    fn closure_arg(&mut self, e: &Expr, ps: Vec<(Mode, Ty)>, ret: Ty) -> R<X> {
        let pos = e.pos;
        let (names, body) = match &e.k {
            E::Closure(n, b) => (n.clone(), b.clone()),
            E::Name(n, _) => {
                if let Some(l) = self.lookup(n) {
                    if self.fnsigs.contains_key(&l) {
                        return Ok(self.local(l, pos));
                    }
                }
                // Una función con nombre se envuelve: |a, b| f(a, b)
                const A: [Name; 6] = ["$0", "$1", "$2", "$3", "$4", "$5"];
                let args = ps.iter().zip(A).map(|((m, _), a)| Arg { mode: *m, e: Expr { pos, k: E::Name(a, vec![]) } }).collect();
                let f = Expr { pos, k: E::Name(n, vec![]) };
                (A[..ps.len()].to_vec(), Rc::new(Expr { pos, k: E::Call(Box::new(f), args) }))
            }
            _ => bail!(pos, "aquí va una función: |x| ...", "expected a function here: |x| ..."),
        };
        if names.len() != ps.len() {
            let (w, g) = (ps.len(), names.len());
            bail!(pos, "esta función recibe {w} valores, no {g}", "this function receives {w} values, not {g}");
        }
        let gid = self.cx.closures;
        self.cx.closures += 1;
        let first = self.locals.len() as u32;
        let mk = self.enter_loop();
        self.open.push((first, vec![]));
        self.scopes.push(vec![]);
        let mut params = vec![];
        for (n, (m, t)) in names.iter().zip(ps) {
            if matches!(self.k(t), K::Var(v) if self.vars[v as usize].k == VK::Any) {
                bail!(pos, "no puedo saber el tipo de «{n}»", "cannot infer the type of `{n}`");
            }
            let l = self.param(n, m, t, pos);
            self.locals[l as usize].is_param = true;
            params.push((m, l));
        }
        let old_ret = std::mem::replace(&mut self.ret, ret);
        let old_loops = std::mem::take(&mut self.loops);
        let body = if self.r(ret) == UNIT {
            self.stmt(&body)?
        } else {
            let x = self.expr(&body, Some(ret))?;
            self.coerce(x, ret, true)?
        };
        self.ret = old_ret;
        self.loops = old_loops;
        self.scopes.pop();
        let (_, captures) = self.open.pop().unwrap();
        self.exit_loop(mk);
        self.closures.push(ClosureBody { gid, params, body, captures, first, ret });
        let t = self.cx.mk(K::Closure(gid));
        Ok(self.x(XK::Closure(self.closures.len() - 1), t, pos))
    }

    /// Operaciones de bajo nivel que solo puede usar la biblioteca estándar.
    fn intrinsic(&mut self, n: Name, targs: &[TypeE], args: &[Arg], pos: Pos) -> R<X> {
        let t = match targs.first() {
            Some(t) => self.lower(t, pos)?,
            None => self.fresh(VK::Any, pos),
        };
        let pt = self.cx.mk(K::Ptr(t));
        let wants: Vec<Option<Ty>> = match n {
            "__alloc" => vec![Some(INT)],
            "__free" => vec![Some(pt), Some(INT)],
            "__realloc" => vec![Some(pt), Some(INT), Some(INT)],
            "__move" => vec![Some(pt), Some(pt), Some(INT)],
            "__slice" | "__str" | "__add" => vec![Some(pt), Some(INT)],
            "__fill" => vec![Some(pt), Some(INT), Some(INT)],
            "__isnull" => vec![Some(pt)],
            "__same" => vec![Some(pt), Some(pt)],
            "__par" => vec![Some(INT), Some(INT), None],
            "__hash" => vec![None, Some(U64)],
            "__init" => vec![None, Some(t)],
            _ => vec![None; args.len()],
        };
        let mut xs = vec![];
        for (a, w) in args.iter().zip(&wants) {
            if let ("__par", 2, E::Name(f, _)) = (n, xs.len(), &a.e.k) {
                let l = self.lookup(f).unwrap();
                xs.push(self.local(l, pos));
                continue;
            }
            let mut x = self.expr(&a.e, *w)?;
            // Se escribe, saca o suelta el hueco: si guarda una referencia (`List<&int>`), la
            // referencia, no lo que hay al otro lado.
            if xs.is_empty() && matches!(n, "__init" | "__take" | "__drop" | "__forget") {
                x = match x.k {
                    XK::Deref(i) if matches!(self.k(i.ty), K::Ref(_)) => *i,
                    k => X { k, ..x },
                };
            }
            if n == "__init" && xs.is_empty() {
                self.unify(t, x.ty);
            }
            xs.push(match w {
                Some(w) => self.coerce(x, *w, true)?,
                None => x,
            });
        }
        let ret = match n {
            "__alloc" | "__realloc" | "__add" | "__null" => pt,
            "__take" => xs[0].ty,
            "__slice" => self.cx.mk(K::Slice(t)),
            "__str" => STR,
            "__ptr" => {
                let e = match self.k(xs[0].ty) {
                    K::Slice(t) => t,
                    _ => U8,
                };
                self.cx.mk(K::Ptr(e))
            }
            "__len" | "__cmp" | "__size" | "__radix" | "__wide" => INT,
            "__key" => U64,
            "__isnull" | "__same" | "__needs_drop" => BOOL,
            "__hash" => U64,
            "__own" | "__llvm" => t,
            _ => UNIT,
        };
        if !matches!(n, "__own" | "__llvm" | "__needs_drop" | "__size" | "__radix" | "__alloc" | "__null" | "__init" | "__free" | "__realloc" | "__move" | "__slice" | "__str" | "__add" | "__fill" | "__isnull" | "__same") {
            self.unify(t, UNIT);
        }
        Ok(self.x(XK::Intrin(n, t, xs), ret, pos))
    }
}
