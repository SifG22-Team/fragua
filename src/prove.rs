//! `fragua prove`: recorre una función con letras en vez de números y demuestra lo que
//! promete para todos los valores a la vez.
//!
//! - Cada camino lleva las condiciones que se cumplen en él; `logic` decide si algo se sigue.
//! - Una llamada vale lo que promete la función llamada. En una recursión eso es
//!   exactamente demostrar por inducción.
//! - En los bucles se busca sola la fórmula de cada variable (sumando polinomios) y las
//!   relaciones que no cambian de una vuelta a otra.
//! - Lo que no se entiende se deja como desconocido, o se abandona: nunca se inventa.
//!
//! Lo demostrado vale «si la función termina»; los números de los contratos no tienen límite.
use crate::check::*;
use crate::lexer::*;
use crate::logic::exact as exact_;
use crate::logic::*;
use crate::own::{Program, Slot};
use crate::parser::{Mode, TypeE};
use crate::types::*;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

mod lists;
use lists::*;

/// Err: por qué se abandona.
type M<T> = Result<T, &'static str>;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum V {
    Int(Poly),
    Bool(F),
    /// Lista, trozo o texto: identidad del contenido y longitud.
    Seq(u32, Poly),
    /// Variante y campos.
    Make(u32, Vec<V>),
    Any(u32),
}
impl V {
    fn subst(&self, f: &dyn Fn(u32) -> Option<Poly>) -> V {
        match self {
            V::Int(p) => V::Int(p.subst(f)),
            V::Seq(id, n) => V::Seq(*id, n.subst(f)),
            V::Make(k, v) => V::Make(*k, v.iter().map(|v| v.subst(f)).collect()),
            v => v.clone(),
        }
    }
}
/// Lo que ya tiene letra: las mismas entradas dan siempre la misma.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Key {
    Elem(u32, Poly),
    Part(u32, u32, u32),
    Tag(u32),
    Quot(Poly, Poly),
    Rem(Poly, Poly),
    Op(&'static str, Poly, Poly, i128),
    App(usize, Vec<V>),
    Cut(u32, Poly, Poly),
    /// En esa posición del texto empieza una letra (o se acaba): 1 o 0.
    Edge(u32, Poly),
    /// Ese mapa o conjunto (con ese contenido) tiene esa clave: 1 o 0.
    Has(u32, V),
    /// Ese texto no lleva dentro ningún carácter 0: 1 o 0.
    NoZero(u32),
    Text(Rc<str>),
    Flag(F),
    /// Dos textos son iguales: 1 o 0.
    Text2(u32, u32),
    /// Qué elementos tiene una lista, sin contar el orden.
    Bag(u32),
    /// Todas las posiciones entre esas dos cumplen algo: 1 o 0.
    All(u8, Vec<V>, Poly, Poly),
}
#[derive(Clone, Default)]
struct St {
    vars: BTreeMap<u32, V>,
    facts: Vec<F>,
}
enum Fl {
    Val(V),
    Break,
    Continue,
    Return(V),
}
type Out = (St, Fl);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Why {
    Ensures,
    /// Lo que un struct cumple siempre.
    Law,
    Requires,
    Overflow,
    Cast,
    Zero,
    Bounds,
    Panic,
}
#[derive(Default, Clone)]
pub struct Verdict {
    /// Lo que no se ha podido demostrar.
    pub open: Vec<(Why, Pos)>,
    pub gave_up: Option<&'static str>,
    /// Fórmulas encontradas en los bucles.
    pub found: Vec<String>,
    /// Todo sitio donde el programa podría pararse y se ha mirado.
    pub asked: BTreeSet<(Why, Pos)>,
    /// Lo que ejecuta, también sin que se vea: `drop`, `==`, `show`…
    calls: BTreeSet<usize>,
    /// Algo de eso que podría pararse.
    pub blame: Option<String>,
    /// Lo que se suponía de un struct y no se demuestra en algún sitio: cuál, y qué parte.
    fallen: BTreeSet<(Name, usize)>,
    /// Funciones de C que ejecuta. Se da por bueno que hacen lo que dice su declaración.
    pub trust: BTreeSet<Name>,
}
impl Verdict {
    /// Cumple lo que promete (si termina).
    pub fn keeps(&self) -> bool {
        self.gave_up.is_none() && !self.open.iter().any(|o| matches!(o.0, Why::Ensures | Why::Law))
    }
    /// Además no hay nada que la pare: ni desbordamientos, ni índices malos, ni panic.
    pub fn never_stops(&self) -> bool {
        self.blame.is_none() && self.clean()
    }
    /// Lo mismo, sin contar lo que llama. Una promesa sin demostrar se comprueba al ejecutar, y
    /// también para el programa si no se cumple.
    fn clean(&self) -> bool {
        self.gave_up.is_none() && self.open.is_empty()
    }
}
#[derive(Default)]
pub struct Known {
    done: HashMap<usize, Rc<Verdict>>,
    whole: HashMap<usize, Rc<Verdict>>,
    /// Ni ellas ni nada de lo que llaman puede pararse.
    calm: BTreeSet<usize>,
    pure_: HashMap<usize, bool>,
    short: HashMap<usize, bool>,
    /// Preguntas ya contestadas, y con cuánto esfuerzo.
    asked: HashMap<Vec<F>, (bool, usize)>,
    /// Trabajo que lleva hecho en preguntas nuevas, y a partir de cuánto se deja (0, nunca). No es
    /// tiempo: lo que se demuestra no puede depender de lo ocupado que esté el ordenador.
    work: usize,
    limit: usize,
    /// Al descubrir: lo que lleva costado cada función.
    cost: HashMap<(Pos, usize), usize>,
    /// Funciones que crean o cambian un struct del que se supone algo, y siempre lo cumplen.
    pub held: BTreeSet<usize>,
}
impl Known {
    /// Para otro programa, o el mismo suponiendo otra cosa: solo valen las cuentas.
    pub fn again(&mut self) {
        *self = Known { asked: std::mem::take(&mut self.asked), work: self.work, cost: std::mem::take(&mut self.cost), ..Known::default() };
    }
}

/// Demuestra lo que pueda de la función `id`, ya comprobada.
///
/// Cada función se mira por separado, dando por bueno lo que piden sus `requires`. Si ninguna de
/// las que se pueden alcanzar desde `id` tiene un sitio sin demostrar, nada puede parar a `id`:
/// una parada ocurre siempre en un sitio concreto de una de ellas.
pub fn verify(p: &mut Program, known: &mut Known, id: usize) -> Rc<Verdict> {
    if let Some(v) = known.whole.get(&id) {
        return v.clone();
    }
    let mut v = alone(p, known, id);
    if v.clean() {
        let mut seen = BTreeSet::from([id]);
        let mut todo: std::collections::VecDeque<usize> = v.calls.iter().copied().collect();
        let mut blame = None;
        let mut trust = v.trust.clone();
        while let Some(i) = todo.pop_front() {
            if known.calm.contains(&i) || !seen.insert(i) {
                continue;
            }
            let w = alone(p, known, i);
            if !w.clean() {
                blame = Some(p.cx.fn_name(i));
                break;
            }
            trust.extend(&w.trust);
            todo.extend(&w.calls);
        }
        // Lo que se fía de C se vuelve a recorrer cada vez, para poder decir de quién se fía.
        if blame.is_none() && trust.is_empty() {
            known.calm.extend(seen);
        } else {
            let mut w = (*v).clone();
            (w.blame, w.trust) = (blame, trust);
            v = Rc::new(w);
        }
    }
    known.whole.insert(id, v.clone());
    v
}
/// Solo la función `id`, sin entrar en lo que llama.
fn alone(p: &mut Program, known: &mut Known, id: usize) -> Rc<Verdict> {
    if let Some(v) = known.done.get(&id) {
        return v.clone();
    }
    let Some(body) = body_of(p, id) else {
        // El motor de Fragua (`rt_…`) solo se para si no queda memoria.
        let own = p.cx.fns[p.cx.insts[id].fid].is_std;
        let v = Rc::new(Verdict { gave_up: (!own).then_some("es una función externa"), ..Verdict::default() });
        known.done.insert(id, v.clone());
        return v;
    };
    let (mut v, more) = attempt(p, known, id, &body, false);
    if more && (!v.clean() || !v.fallen.is_empty()) {
        // Con lo que hacen los bucles de las funciones a las que llama quizá sí. Cuesta bastante más.
        let mut w = attempt(p, known, id, &body, true).0;
        if w.gave_up.is_none() {
            if v.gave_up.is_none() {
                // Basta con demostrarlo de una de las dos formas.
                w.fallen.retain(|x| v.fallen.contains(x));
                v.fallen.clone_from(&w.fallen);
            }
            if v.gave_up.is_some() || w.open.len() < v.open.len() {
                v = w;
            }
        }
    }
    let v = Rc::new(v);
    known.done.insert(id, v.clone());
    v
}
/// Con `follow`, entrando en las funciones cortas con un bucle. Dice si hay alguna.
fn attempt(p: &mut Program, known: &mut Known, id: usize, body: &Rc<Body>, follow: bool) -> (Verdict, bool) {
    let mut m = Prover::new(p, known, id, body, follow);
    if let Err(e) = m.function(body) {
        m.v.gave_up = Some(e);
    }
    (std::mem::take(&mut m.v), m.loopy)
}
impl<'a> Prover<'a> {
    fn new(p: &'a mut Program, known: &'a mut Known, id: usize, body: &Rc<Body>, follow: bool) -> Self {
        let inside = p.cx.fns[p.cx.insts[id].fid].is_std;
        Prover {
            p,
            known,
            body: body.clone(),
            inside,
            at: None,
            nested: vec![id],
            hidden: BTreeSet::new(),
            cuts: HashMap::new(),
            slices: any(&body.root, &mut |x| matches!(x.k, XK::SliceRange(..))),
            axioms: HashMap::new(),
            atoms: 0,
            names: HashMap::new(),
            memo: BTreeMap::new(),
            born: HashMap::new(),
            defs: HashMap::new(),
            types: HashMap::new(),
            home: HashMap::new(),
            bags: HashMap::new(),
            quants: BTreeMap::new(),
            log: None,
            reading: 0,
            loose: false,
            blind: 0,
            defined: false,
            raw: 0,
            laws: BTreeMap::new(),
            models1: vec![],
            orders: vec![],
            mixed: false,
            reads: any(&body.root, &mut |x| matches!(x.k, XK::Index(..) | XK::ForEach { .. })),
            opened: BTreeSet::new(),
            total: HashMap::new(),
            measure: None,
            hints: vec![],
            depth: 0,
            quiet: 0,
            spec: 0,
            fuel: 60_000,
            effort: 150,
            models: vec![],
            steps: 40_000,
            follow,
            loopy: false,
            frames: vec![],
            v: Verdict::default(),
        }
    }
}
/// Lo que podría parar a `id` y a todo lo que alcanza, función a función.
pub fn weak(p: &mut Program, known: &mut Known, id: usize, seen: &mut BTreeSet<usize>, out: &mut Vec<(usize, Rc<Verdict>)>) {
    let mut todo = vec![id];
    while let Some(i) = todo.pop() {
        if seen.insert(i) {
            let v = alone(p, known, i);
            if !v.clean() {
                out.push((i, v.clone()));
            }
            todo.extend(&v.calls);
        }
    }
}
pub fn body_of(p: &mut Program, id: usize) -> Option<Rc<Body>> {
    p.ensure(id).ok()?;
    match p.slots.get(id)? {
        Some(Slot::Done(c, _)) => Some(c.body.clone()),
        _ => None,
    }
}

/// Todas las expresiones que cuelgan directamente de otra.
pub fn kids<'a>(x: &'a X, f: &mut dyn FnMut(&'a X)) {
    let parts = |v: &'a [FP], f: &mut dyn FnMut(&'a X)| {
        for p in v {
            if let FP::Val(x, _) = p {
                f(x)
            }
        }
    };
    match &x.k {
        XK::Int(_) | XK::Float(_) | XK::Bool(_) | XK::Char(_) | XK::Str(_) | XK::Unit | XK::Foreign(_) | XK::Local(_) | XK::Closure(_) | XK::Break | XK::Continue => {}
        XK::Field(a, _) | XK::Deref(a) | XK::AddrOf(a) | XK::ToView(a) | XK::Neg(a) | XK::Not(a) | XK::Cast(a, _) | XK::Clone(a) | XK::Let(_, a) | XK::Discard(a) | XK::Loop(a) => f(a),
        XK::Quant(_, a) => f(a),
        XK::Index(a, b) | XK::Bin(_, a, b) | XK::Cmp(_, a, b) | XK::And(a, b) | XK::Or(a, b) | XK::While(a, b) | XK::Assign(a, b) | XK::OpAssign(_, a, b) => {
            f(a);
            f(b)
        }
        XK::SliceRange(a, l, h, _) => {
            f(a);
            l.iter().chain(h).for_each(|x| f(x))
        }
        XK::Call { args, .. } | XK::CallLocal(_, args) => args.iter().for_each(|a| f(&a.1)),
        XK::Intrin(_, _, v) | XK::List(v) => v.iter().for_each(f),
        XK::Make(_, v) => v.iter().for_each(|a| f(&a.1)),
        XK::Fmt(p) | XK::Panic(p) | XK::Print { parts: p, .. } => parts(p, f),
        XK::If(a, b, c) => {
            f(a);
            f(b);
            c.iter().for_each(|x| f(x))
        }
        XK::Match { scrut, arms, .. } => {
            f(scrut);
            for a in arms {
                a.guard.iter().for_each(&mut *f);
                f(&a.body)
            }
        }
        XK::LetPat { init, els, .. } => {
            f(init);
            els.iter().for_each(|x| f(x))
        }
        XK::Block(v, t) => {
            v.iter().for_each(&mut *f);
            t.iter().for_each(|x| f(x))
        }
        XK::ForRange { lo, hi, body, .. } => {
            f(lo);
            f(hi);
            f(body)
        }
        XK::ForEach { init, body, .. } => {
            f(init);
            f(body)
        }
        XK::Return(v) => v.iter().for_each(|x| f(x)),
    }
}
pub fn any(x: &X, f: &mut dyn FnMut(&X) -> bool) -> bool {
    let mut r = f(x);
    kids(x, &mut |k| r = r || any(k, f));
    r
}
/// Variables cuyo contenido cambia al escribir en `x`.
fn roots(x: &X, out: &mut BTreeSet<u32>) {
    match &x.k {
        XK::Local(l) => {
            out.insert(*l);
        }
        XK::Field(a, _) | XK::Deref(a) | XK::AddrOf(a) | XK::ToView(a) | XK::Clone(a) | XK::Index(a, _) | XK::SliceRange(a, ..) => roots(a, out),
        _ => {}
    }
}
fn assigned(b: &Body, x: &X, out: &mut BTreeSet<u32>) {
    match &x.k {
        XK::Assign(l, _) | XK::OpAssign(_, l, _) => roots(l, out),
        XK::Call { args, .. } | XK::CallLocal(_, args) => args.iter().filter(|a| a.0 == Mode::Mut).for_each(|a| roots(&a.1, out)),
        XK::Match { scrut, mode: Mode::Mut, .. } => roots(scrut, out),
        XK::Intrin(_, _, v) => v.iter().for_each(|a| roots(a, out)),
        XK::Closure(i) => assigned(b, &b.closures[*i].body, out),
        XK::ForEach { seq, init, .. } if b.locals[*seq as usize].wview => roots(init, out),
        _ => {}
    }
    kids(x, &mut |k| assigned(b, k, out));
}

struct Measure {
    id: usize,
    params: Vec<V>,
    alive: Vec<bool>,
}
enum Lp<'a> {
    While(&'a X, &'a X),
    Loop(&'a X),
    /// Variable, principio y final (sin incluir).
    Range(u32, Poly, Poly, &'a X),
    /// Variable, lista, longitud, tipo, si cambia los elementos y si es un texto. Al final, dónde está
    /// la lista cuando se puede seguir lo que se cambia en ella.
    Each(u32, u32, Poly, Ty, bool, bool, &'a X, Option<&'a X>),
}
/// Al seguir una función por dentro, las variables de quien la llama también se ven, desde este número.
const OUTER: u32 = 1 << 24;
/// Una función de la biblioteca que se sigue por dentro, y la función de quien llama que recibe.
#[derive(Clone)]
struct Frame {
    callee: Rc<Body>,
    param: u32,
    body: Rc<Body>,
    closure: usize,
    vars: BTreeMap<u32, V>,
    at: Option<Pos>,
}
enum Cand {
    Rel(F),
    /// a·f(args) + b == c
    App { a: Poly, b: Poly, c: Poly, id: usize, args: Vec<Poly> },
    /// En `at` del texto que hay en esa variable empieza una letra.
    Edge { text: Place, at: Poly },
    All(Guess),
}
impl Cand {
    /// Hay muchas relaciones sencillas y casi todas sobran: poco esfuerzo con cada una. Las que
    /// hablan de una función recursiva son pocas y cuestan más.
    fn effort(&self, full: usize) -> usize {
        if matches!(self, Cand::App { .. } | Cand::All(_)) { full } else { full.min(40) }
    }
}
/// De un bucle: fórmulas que enseñar, valor de cada letra y relaciones que se conservan.
type Study = (Vec<(String, Poly)>, BTreeMap<u32, Poly>, Vec<Cand>);
/// Qué valen las letras de un bucle.
enum Sub<'a> {
    /// Lo mismo: se habla de la propia vuelta.
    Same,
    /// Lo que diga la función. Con `true`, de lo que no diga nada es que no ha cambiado.
    To(&'a dyn Fn(u32) -> Option<Poly>, bool),
}
struct Hint {
    id: usize,
    args: Vec<Poly>,
    value: Poly,
}

struct Prover<'a> {
    p: &'a mut Program,
    known: &'a mut Known,
    body: Rc<Body>,
    /// Se está mirando código de la biblioteca: ahí hay punteros.
    inside: bool,
    /// Dentro de una función corta de la biblioteca: el sitio desde el que se la llamó.
    at: Option<Pos>,
    nested: Vec<usize>,
    /// Métodos que se ejecutan sin verse, ya apuntados.
    hidden: BTreeSet<(&'static str, Ty)>,
    /// De un trozo: de quién es, cuánto mide el dueño y dónde empieza.
    cuts: HashMap<u32, (u32, Poly, Poly)>,
    slices: bool,
    /// Verdades sobre cada letra; se usan solo cuando la letra aparece.
    axioms: HashMap<u32, Vec<Rc<F>>>,
    atoms: u32,
    names: HashMap<u32, String>,
    memo: BTreeMap<Key, V>,
    /// De qué sale cada letra que no es un dato de entrada.
    born: HashMap<u32, Key>,
    /// Cómo se hizo cada lista, de qué son sus elementos y qué elementos tiene.
    defs: HashMap<u32, Def>,
    types: HashMap<u32, Ty>,
    bags: HashMap<u32, Poly>,
    /// Las letras que son un elemento: de qué lista y en qué posición.
    home: HashMap<u32, (u32, Poly)>,
    quants: BTreeMap<u32, Quant>,
    /// Lo que se va leyendo, si alguien lo pide.
    log: Option<Vec<(u32, Poly)>>,
    reading: u32,
    /// Letras nuevas sin los límites de su tipo.
    loose: bool,
    /// > 0: no se sabe en qué posición se escribe.
    blind: u32,
    /// Lo que se promete tiene que poder calcularse: mirar fuera de una lista no es cierto ni falso.
    defined: bool,
    /// > 0: se está comprobando un struct recién cambiado, que aún no se sabe si cumple lo suyo.
    raw: u32,
    laws: BTreeMap<(Ty, V), F>,
    /// De dónde sacar ideas para los bucles: lo prometido sobre todos, los órdenes que salen,
    /// si se habla de «los mismos elementos» y si se leen listas.
    models1: Vec<Model1>,
    orders: Vec<Order>,
    mixed: bool,
    reads: bool,
    /// Aplicaciones ya desplegadas con la definición de la función.
    opened: BTreeSet<u32>,
    total: HashMap<usize, bool>,
    measure: Option<Measure>,
    hints: Vec<Hint>,
    depth: u32,
    /// > 0: ensayo, no se apunta nada.
    quiet: u32,
    /// > 0: dentro de un contrato, donde los números no tienen límite y nada se para.
    spec: u32,
    fuel: usize,
    /// Ejemplos que ya han desmentido algo.
    models: Vec<Model>,
    /// Lo que se gasta como mucho en cada pregunta.
    effort: usize,
    steps: usize,
    follow: bool,
    loopy: bool,
    frames: Vec<Frame>,
    v: Verdict,
}

/// Ninguna lista ni texto puede medir más: no cabría en la memoria.
const MOST: i128 = 1 << 50;
const UNIT_V: V = V::Make(0, vec![]);
fn val(st: St, v: V) -> Vec<Out> {
    vec![(st, Fl::Val(v))]
}
fn int(v: &V) -> M<Poly> {
    if let V::Int(p) = v { Ok(p.clone()) } else { Err("usa números que no son enteros") }
}
fn limits(k: &K) -> Option<(i128, i128)> {
    match *k {
        K::Int(b, true) if b <= 64 => Some((-(1 << (b - 1)), (1 << (b - 1)) - 1)),
        K::Int(b, false) if b <= 64 => Some((0, (1 << b) - 1)),
        K::Char => Some((0, 0x10FFFF)),
        _ => None,
    }
}
fn within(p: &Poly, (lo, hi): (i128, i128)) -> F {
    F::all([F::ge0(&p.plus_int(-lo)), F::ge0(&Poly::int(hi).sub(p))])
}

impl Prover<'_> {
    fn t(&mut self, x: &X) -> Ty {
        let b = self.body.clone();
        b.t(&mut self.p.cx, x.ty)
    }
    fn k(&self, t: Ty) -> K {
        self.p.cx.k(t).clone()
    }
    /// Quita préstamos y cajas: aquí solo importa el valor.
    fn strip(&self, mut t: Ty) -> Ty {
        loop {
            match self.p.cx.k(t) {
                K::Ref(a) | K::RefMut(a) => t = *a,
                K::Adt(d, a) if *d == self.p.cx.boxed => t = a[0],
                _ => return t,
            }
        }
    }
    fn is_list(&self, t: Ty) -> bool {
        matches!(self.p.cx.k(t), K::Adt(d, _) if *d == self.p.cx.list)
    }
    fn is_seq(&mut self, t: Ty) -> bool {
        self.is_list(t) || matches!(self.p.cx.k(t), K::Slice(_) | K::Str) || t == self.p.cx.string_ty()
    }
    fn has_mut(&mut self, t: Ty, deep: u32) -> bool {
        match self.k(t) {
            K::RefMut(_) => true,
            K::Ref(a) | K::Slice(a) => self.has_mut(a, deep),
            K::Tuple(v) => v.into_iter().any(|a| self.has_mut(a, deep)),
            K::Adt(_, v) => {
                v.into_iter().any(|a| self.has_mut(a, deep))
                    || deep < 4 && self.p.cx.has_view(t) && self.p.cx.fields(t).iter().flatten().copied().collect::<Vec<_>>().into_iter().any(|a| self.has_mut(a, deep + 1))
            }
            _ => false,
        }
    }

    // ---- letras y verdades ----
    fn atom(&mut self) -> u32 {
        self.atoms += 1;
        self.atoms
    }
    fn axiom(&mut self, atoms: &[u32], f: F) {
        if f == F::True {
            return;
        }
        let f = Rc::new(f);
        for a in atoms {
            self.axioms.entry(*a).or_default().push(f.clone());
        }
    }
    fn fresh(&mut self, t: Ty) -> V {
        let t = self.strip(t);
        let k = self.k(t);
        let a = self.atom();
        let p = Poly::atom(a);
        if let Some(l) = limits(&k) {
            if !self.loose {
                self.axiom(&[a], within(&p, l));
            }
            return V::Int(p);
        }
        if t == BOOL {
            self.axiom(&[a], within(&p, (0, 1)));
            return V::Bool(F::eq0(&p.plus_int(-1)));
        }
        if self.is_seq(t) {
            if !self.loose {
                self.axiom(&[a], within(&p, (0, MOST)));
            }
            return V::Seq(a, p);
        }
        match k {
            K::Tuple(v) => V::Make(0, v.into_iter().map(|t| self.fresh(t)).collect()),
            K::Adt(d, _) if !self.p.cx.adts[d as usize].is_enum => {
                let v = self.p.cx.fields(t)[0].clone();
                V::Make(0, v.into_iter().map(|t| self.fresh(t)).collect())
            }
            _ => V::Any(a),
        }
    }
    fn memo(&mut self, k: Key, new: impl FnOnce(&mut Self) -> V) -> V {
        if let Some(v) = self.memo.get(&k) {
            return v.clone();
        }
        let was = self.atoms;
        let v = new(self);
        // Con una sola letra se sabe cuál es; con más, no hace falta.
        if self.atoms == was + 1 {
            self.born.insert(self.atoms, k.clone());
        }
        self.memo.insert(k, v.clone());
        v
    }
    fn number(&mut self, k: Key) -> (Poly, Option<u32>) {
        let was = self.atoms;
        let v = self.memo(k, |s| V::Int(Poly::atom(s.atom())));
        let new = (self.atoms != was).then_some(self.atoms);
        (int(&v).unwrap(), new)
    }
    /// Un entero que vale 1 o 0.
    fn as_number(&mut self, v: &V) -> M<Poly> {
        let V::Bool(f) = v else { return int(v) };
        let (p, new) = self.number(Key::Flag(f.clone()));
        if let Some(a) = new {
            let one = F::eq0(&p.plus_int(-1));
            self.axiom(&[a], F::any([F::all([f.clone(), one]), F::all([f.not(), F::eq0(&p)])]));
        }
        Ok(p)
    }
    /// ¿Se sigue `goal` de lo que se sabe?
    fn prove(&mut self, facts: &[F], goal: &F) -> bool {
        match goal {
            F::True => return true,
            F::And(v) if v.len() < 9 => return v.iter().all(|g| self.prove(facts, g)),
            _ => {}
        }
        // Por aquí no se pasa nunca, o ya se sabía.
        if facts.iter().any(|f| *f == F::False || f == goal) {
            return true;
        }
        let neg = goal.not();
        // Solo lo que tiene letras en común, directa o indirectamente.
        let mut seen = BTreeSet::new();
        neg.atoms(&mut seen);
        let all = *goal == F::False;
        let mut got = vec![neg];
        let mut left: Vec<(&F, BTreeSet<u32>)> = facts
            .iter()
            .map(|f| {
                let mut s = BTreeSet::new();
                f.atoms(&mut s);
                (f, s)
            })
            .collect();
        let mut done = BTreeSet::new();
        self.gather(all, &mut left, &mut seen, &mut done, &mut got);
        // Con solo límites sueltos ya se ve a menudo, también en productos.
        if let F::Ge(p) = goal {
            // Lo lineal lo resuelve luego el símplex: propagar cotas solo compensa con productos.
            let low = |p: &Poly| {
                let deep = p.0.keys().any(|m| m.len() > 1);
                exact(|| self.span(&got[1..], p, false).0.is_some_and(|l| l.n >= 0)) == Some(true) || deep && exact(|| self.span(&got[1..], p, true).0.is_some_and(|l| l.n >= 0)) == Some(true)
            };
            if low(p) {
                return true;
            }
            // Y poniendo en vez de cada letra su fórmula, si la tiene.
            let mut q = p.clone();
            for _ in 0..4 {
                let mut to: BTreeMap<u32, Poly> = BTreeMap::new();
                for f in &got[1..] {
                    let F::Eq(e) = f else { continue };
                    let own = |a: u32| q.has(a) && !to.contains_key(&a) && e.0.keys().filter(|m| m.contains(&a)).count() == 1;
                    if let Some((m, c)) = e.0.iter().rev().find(|(m, _)| m.len() == 1 && own(m[0])) {
                        let v = Poly::atom(m[0]).plus(e, c.inv().neg());
                        if !to.keys().any(|a| v.has(*a)) {
                            to.insert(m[0], v);
                        }
                    }
                }
                if to.is_empty() {
                    break;
                }
                let Some(new) = exact(|| q.subst(&|a| to.get(&a).cloned())) else { break };
                q = new;
                if q.0.len() > 24 {
                    break;
                }
                if low(&q) {
                    return true;
                }
            }
        }
        // Lo que se afirma de todos los elementos, en los que aparecen en la pregunta. Al usarlo
        // aparecen otros: con unas pocas vueltas basta.
        if !self.home.is_empty() || !self.quants.is_empty() {
            let known = self.claims(facts);
            let mut used = BTreeSet::new();
            for _ in 0..3 {
                let size = seen.len();
                let more = self.instances(&got, &mut seen, &known, &mut used);
                if more.is_empty() && seen.len() == size {
                    break;
                }
                got.extend(more);
                self.gather(all, &mut left, &mut seen, &mut done, &mut got);
            }
        }
        // Si ya se conoce un ejemplo en el que todo se cumple menos esto, no hay demostración.
        if let Some(i) = self.models.iter().rposition(|m| got.iter().all(|f| f.holds(m))) {
            let m = self.models.remove(i);
            self.models.push(m);
            return false;
        }
        // La misma pregunta vuelve muchas veces con otras letras: se renombran en orden.
        let mut names = BTreeSet::new();
        got.iter().for_each(|f| f.atoms(&mut names));
        let old: Vec<u32> = names.iter().copied().collect();
        let names: HashMap<u32, u32> = names.into_iter().zip(0..).collect();
        let mut got: Vec<F> = got.iter().map(|f| f.rename(&names)).collect();
        got.sort_unstable();
        got.dedup();
        let some = self.fuel.min(self.effort);
        if let Some((r, tried)) = self.known.asked.get(&got) {
            if *r || *tried >= some {
                return *r;
            }
        }
        let mut fuel = some;
        let r = refute(got.clone(), &mut fuel);
        self.fuel -= some - fuel;
        if !r {
            if let Some(m) = model(&got) {
                if self.models.len() > 40 {
                    self.models.remove(0);
                }
                self.models.push(m.into_iter().map(|(a, v)| (old[a as usize], v)).collect());
            }
        }
        self.known.work += got.len() * (1 + some - fuel);
        self.known.asked.insert(got, (r, some));
        r
    }
    /// Añade a `got` lo que se sabe de las letras de `seen`, y de las que salgan con ellas.
    fn gather(&self, all: bool, left: &mut Vec<(&F, BTreeSet<u32>)>, seen: &mut BTreeSet<u32>, done: &mut BTreeSet<u32>, got: &mut Vec<F>) {
        loop {
            let size = got.len();
            left.retain(|(f, s)| {
                let hit = all || !s.is_disjoint(seen);
                if hit {
                    got.push((*f).clone());
                    seen.extend(s);
                }
                !hit
            });
            let new: Vec<u32> = seen.iter().filter(|a| !done.contains(*a)).copied().collect();
            for a in &new {
                done.insert(*a);
                for f in self.axioms.get(a).into_iter().flatten() {
                    f.atoms(seen);
                    if !got.contains(&**f) {
                        got.push((**f).clone());
                    }
                }
            }
            if new.is_empty() && got.len() == size {
                return;
            }
        }
    }
    /// Entre qué números está `p`, mirando solo los límites sueltos de cada letra.
    fn span(&self, facts: &[F], p: &Poly, deep: bool) -> Span {
        let mut of: HashMap<u32, Span> = HashMap::new();
        let mut s = BTreeSet::new();
        p.atoms(&mut s);
        fn learn(f: &F, of: &mut HashMap<u32, Span>) {
            let (p, eq) = match f {
                F::And(v) => return v.iter().for_each(|f| learn(f, of)),
                F::Ge(p) => (p, false),
                F::Eq(p) => (p, true),
                _ => return,
            };
            let mut m = p.0.iter().filter(|m| !m.0.is_empty());
            let (Some((a, c)), None) = (m.next(), m.next()) else { return };
            if let [a] = a.as_slice() {
                // c·a + k >= 0
                let k = p.0.get(&vec![]).copied().unwrap_or(Q::ZERO);
                let at = k.neg().mul(c.inv());
                let e = of.entry(*a).or_insert((None, None));
                if (eq || c.n > 0) && e.0.is_none_or(|l| at.add(l.neg()).n > 0) {
                    e.0 = Some(at);
                }
                if (eq || c.n < 0) && e.1.is_none_or(|h| at.add(h.neg()).n < 0) {
                    e.1 = Some(at);
                }
            }
        }
        facts.iter().for_each(|f| learn(f, &mut of));
        for a in s {
            self.axioms.get(&a).into_iter().flatten().for_each(|f| learn(f, &mut of));
        }
        // Lo que se sabe de una letra limita a las que se comparan con ella: k < m y m <= 9.
        fn flat<'x>(f: &'x F, out: &mut Vec<(&'x Poly, bool)>) {
            match f {
                F::And(v) => v.iter().for_each(|f| flat(f, out)),
                F::Ge(p) => out.push((p, false)),
                F::Eq(p) => out.push((p, true)),
                _ => {}
            }
        }
        let mut rows = vec![];
        if deep {
            facts.iter().for_each(|f| flat(f, &mut rows));
        }
        rows.retain(|(p, _)| p.0.keys().all(|m| m.len() < 2) && (2..5).contains(&p.0.keys().filter(|m| !m.is_empty()).count()));
        for _ in 0..if deep { 3 } else { 0 } {
            let mut more = false;
            for (p, eq) in &rows {
                for (m, c) in p.0.iter().filter(|(m, _)| !m.is_empty()) {
                    // c·a + resto >= 0
                    let get = |a: u32| of.get(&a).copied().unwrap_or((None, None));
                    let rest = p.plus(&Poly::term(m.clone(), Q::ONE), c.neg());
                    let (lo, hi) = rest.span(&get);
                    let now = get(m[0]);
                    let mut new = now;
                    let mut limit = |v: Q, low: bool| {
                        let at = v.neg().mul(c.inv());
                        if low && new.0.is_none_or(|l| at.add(l.neg()).n > 0) {
                            new.0 = Some(at);
                        } else if !low && new.1.is_none_or(|h| at.add(h.neg()).n < 0) {
                            new.1 = Some(at);
                        }
                    };
                    if let Some(h) = hi {
                        limit(h, c.n > 0);
                    }
                    if let (Some(l), true) = (lo, *eq) {
                        limit(l, c.n < 0);
                    }
                    if new != now {
                        of.insert(m[0], new);
                        more = true;
                    }
                }
            }
            if !more {
                break;
            }
        }
        p.span(&|a| of.get(&a).copied().unwrap_or((None, None)))
    }
    /// El estado si además se cumple `f`; None si es imposible.
    fn assume(&mut self, st: &St, f: &F) -> Option<St> {
        // Descartar un camino imposible solo ahorra trabajo: no merece mucho esfuerzo.
        let effort = std::mem::replace(&mut self.effort, 12);
        let never = *f == F::False || *f != F::True && self.prove(&st.facts, &f.not());
        self.effort = effort;
        if never {
            return None;
        }
        let mut st = st.clone();
        if *f != F::True {
            st.facts.push(f.clone());
        }
        Some(st)
    }
    /// Aquí el programa se pararía si `goal` fuera falso: hay que demostrarlo. Después se
    /// da por cierto, porque solo se sigue si lo es.
    fn need(&mut self, st: &mut St, goal: F, why: Why, pos: Pos) {
        let pos = self.at.unwrap_or(pos);
        if self.spec == 0 && self.quiet == 0 && !(why == Why::Requires && goal == F::True) {
            self.v.asked.insert((why, pos));
        }
        if self.spec > 0 || goal == F::True {
            if self.defined && matches!(why, Why::Bounds | Why::Zero | Why::Requires) {
                st.facts.push(goal);
            }
            return;
        }
        let ok = self.prove(&st.facts, &goal);
        if !ok && self.quiet == 0 && !self.v.open.contains(&(why, pos)) {
            self.v.open.push((why, pos));
        }
        st.facts.push(goal);
    }
    /// Podría pararse aquí y no hay forma de saberlo.
    fn doubt(&mut self, why: Why, pos: Pos) {
        let pos = self.at.unwrap_or(pos);
        if self.quiet == 0 && self.spec == 0 {
            self.v.asked.insert((why, pos));
            if !self.v.open.contains(&(why, pos)) {
                self.v.open.push((why, pos));
            }
        }
    }

    // ---- la función entera ----
    fn function(&mut self, b: &Rc<Body>) -> M<()> {
        let mut st = St::default();
        self.drops(b);
        for (_, l) in &b.params {
            let loc = &b.locals[*l as usize];
            let v = self.fresh(loc.ty);
            if let V::Int(p) | V::Seq(_, p) = &v {
                let mut s = BTreeSet::new();
                p.atoms(&mut s);
                let n = if matches!(v, V::Int(_)) { loc.name.to_string() } else { format!("{}.len()", loc.name) };
                s.into_iter().for_each(|a| drop(self.names.insert(a, n.clone())));
            }
            self.uphold(&mut st, &v, loc.ty);
            st.vars.insert(*l, v);
        }
        for r in &b.requires {
            let f = self.formula(b, r, st.vars.clone())?;
            st.facts.push(f);
        }
        st.vars = self.olds(b, st.vars.clone());
        // Las funciones que se nombran en lo prometido son buenas pistas para los bucles.
        let mut calls = vec![];
        for e in &b.ensures {
            fn go<'x>(x: &'x X, out: &mut Vec<&'x X>) {
                if matches!(x.k, XK::Call { .. }) {
                    out.push(x);
                }
                kids(x, &mut |k| go(k, out));
            }
            go(e, &mut calls);
        }
        for c in calls {
            let XK::Call { fid, targs, args } = &c.k else { continue };
            let id = self.p.callee(b, *fid, targs);
            if !self.is_pure(id) {
                continue;
            }
            let vs: Vec<V> = args.iter().filter_map(|a| self.peek(&a.1, &st).ok()).collect();
            if vs.len() == args.len() && vs.iter().all(|v| matches!(v, V::Int(_))) {
                if let V::Int(value) = self.app(id, vs.clone()) {
                    self.hints.push(Hint { id, args: vs.iter().map(|v| int(v).unwrap()).collect(), value });
                }
            }
        }
        // Y lo que se dice de todos los elementos, aquí o en un assert.
        if !self.inside {
            let names: BTreeMap<u32, u32> = (0..b.locals.len() as u32).map(|l| (l, l)).collect();
            let mut m = vec![];
            for x in b.ensures.iter().chain([&b.root]) {
                self.find_models(b, x, &names, 0, &mut m);
            }
            // Leer lo prometido de una posición cualquiera enseña en qué orden va.
            self.models1 = m;
            for e in &b.ensures {
                let mut vars = st.vars.clone();
                let v = self.fresh(b.ret);
                vars.insert(b.result.unwrap(), v);
                self.formula(b, e, vars).ok();
            }
        }
        let start = st.clone();
        let d = self.p.cx.fns[self.p.cx.insts[self.nested[0]].fid].clone();
        if let Some(c) = d.c {
            // De C no se puede demostrar nada. Lo que promete se comprueba al volver, y para eso
            // hay que calcularlo.
            self.v.trust.insert(c.sym);
            if let Some(r) = b.result {
                for (m, l) in &b.params {
                    if *m == Mode::Mut {
                        let v = self.fresh(b.locals[*l as usize].ty);
                        st.vars.insert(*l, v);
                    }
                }
                let v = self.fresh(b.ret);
                st.vars.insert(r, v);
                for e in &b.ensures {
                    let f = self.formula(b, e, st.vars.clone())?;
                    st.facts.push(f);
                }
                b.ensures.iter().for_each(|e| self.compute(e, &st));
            }
            b.requires.iter().chain(&b.olds).for_each(|r| self.compute(r, &start));
            return Ok(());
        }
        for (mut st, fl) in self.eval(&b.root, st)? {
            let (Fl::Val(v) | Fl::Return(v)) = fl else { continue };
            if !b.ensures.is_empty() {
                self.uphold(&mut st, &v, b.ret);
                for (_, l) in &b.params {
                    if let Some(v) = st.vars.get(l).cloned() {
                        self.uphold(&mut st, &v, b.locals[*l as usize].ty);
                    }
                }
            }
            for e in &b.ensures {
                let mut vars = st.vars.clone();
                vars.insert(b.result.unwrap(), v.clone());
                self.defined = true;
                let f = self.formula(b, e, vars);
                self.defined = false;
                let f = f?;
                self.need(&mut st, f, Why::Ensures, e.pos);
            }
            // De una función genérica se comprueban al ejecutar aunque estén demostradas.
            if d.is_std || !promised(&d) {
                for e in &b.ensures {
                    st.vars.insert(b.result.unwrap(), v.clone());
                    self.compute(e, &st);
                }
            }
        }
        // Lo que pide la función se calcula al entrar: calcularlo tampoco puede pararla.
        for r in b.requires.iter().chain(b.olds.iter().filter(|_| d.is_std || !promised(&d))) {
            self.compute(r, &start);
        }
        Ok(())
    }
    /// Un valor que existe cumple lo que promete su struct, y los que lleva dentro también.
    fn uphold(&mut self, st: &mut St, v: &V, t: Ty) {
        if self.spec > 0 || self.raw > 0 {
            return;
        }
        let V::Make(_, fs) = v else { return };
        let t = self.strip(t);
        match self.k(t) {
            K::Tuple(ts) => ts.into_iter().zip(fs).for_each(|(t, f)| self.uphold(st, f, t)),
            K::Adt(d, _) if !self.p.cx.adts[d as usize].is_enum => {
                let ts = self.p.cx.fields(t)[0].clone();
                ts.into_iter().zip(fs).for_each(|(t, f)| self.uphold(st, f, t));
                match self.law(v, t) {
                    // Suelto se encuentra antes lo que hace falta.
                    Some(F::And(fs)) => fs.into_iter().for_each(|f| if !st.facts.contains(&f) { st.facts.push(f) }),
                    Some(f) if f != F::True && !st.facts.contains(&f) => st.facts.push(f),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    /// Lo que promete el struct `t`, dicho de este valor.
    fn law(&mut self, v: &V, t: Ty) -> Option<F> {
        let (V::Make(_, fs), K::Adt(d, targs)) = (v, self.k(t)) else { return None };
        let d = self.p.cx.adts[d as usize].clone();
        let law = d.law.as_ref()?;
        let key = (t, v.clone());
        if let Some(f) = self.laws.get(&key) {
            return Some(f.clone());
        }
        let id = self.p.cx.inst(self.p.cx.methods[&(d.name, crate::parser::LAW)], targs);
        let b = body_of(self.p, id)?;
        let vars = b.params.iter().zip(law).map(|(p, i)| (p.1, fs[*i as usize].clone())).collect();
        let was = std::mem::replace(&mut self.defined, true);
        let f = self.formula(&b, &b.root, vars);
        self.defined = was;
        self.laws.insert(key, f.clone().ok()?);
        f.ok()
    }
    /// En un `__law`, el struct si lo que cumple es una suposición.
    fn guessed(&mut self, x: &X) -> Option<Name> {
        let XK::Intrin("__law", t, _) = &x.k else { return None };
        let b = self.body.clone();
        guessed(&mut self.p.cx, &b, *t)
    }
    /// Con lo que valía cada `old(…)`.
    fn olds(&mut self, b: &Rc<Body>, mut vars: BTreeMap<u32, V>) -> BTreeMap<u32, V> {
        for o in &b.olds {
            let XK::Let(l, x) = &o.k else { unreachable!() };
            let v = match self.value(b, x, &vars) {
                Some(v) => v,
                None => self.fresh(b.locals[*l as usize].ty),
            };
            vars.insert(*l, v);
        }
        vars
    }
    /// Una condición de un contrato, como código que se ejecuta: con números que tienen límite.
    fn compute(&mut self, x: &X, st: &St) {
        if self.eval(x, st.clone()).is_err() {
            self.doubt(Why::Requires, x.pos);
        }
    }
    /// Una condición de un contrato, como afirmación sobre las letras.
    fn formula(&mut self, b: &Rc<Body>, x: &X, vars: BTreeMap<u32, V>) -> M<F> {
        self.contract(b, x, vars, true)
    }
    /// Con `value` a false, solo que se pueda calcular.
    fn contract(&mut self, b: &Rc<Body>, x: &X, vars: BTreeMap<u32, V>, value: bool) -> M<F> {
        let was = std::mem::replace(&mut self.body, b.clone());
        self.spec += 1;
        let r = self.eval(x, St { vars, facts: vec![] });
        self.spec -= 1;
        self.body = was;
        let mut ways = vec![];
        for (st, fl) in r? {
            if let Fl::Val(V::Bool(f)) = fl {
                ways.push(F::all(st.facts.into_iter().chain([if value { f } else { F::True }])));
            }
        }
        Ok(F::any(ways))
    }
    /// Valor de una expresión sin efectos ni bifurcaciones.
    fn peek(&mut self, x: &X, st: &St) -> M<V> {
        self.spec += 1;
        let r = self.eval(x, st.clone());
        self.spec -= 1;
        match r?.pop() {
            Some((_, Fl::Val(v))) => Ok(v),
            _ => Err("hay una expresión que no sigo"),
        }
    }

    /// Caminos que acaban igual (mismas variables, mismo valor) siguen como uno solo.
    fn join(&self, base: usize, outs: Vec<Out>) -> Vec<Out> {
        if outs.len() < 2 {
            return outs;
        }
        let mut r: Vec<(St, Fl, Vec<Vec<F>>)> = vec![];
        for (mut st, fl) in outs {
            let same = |o: &(St, Fl, Vec<Vec<F>>)| matches!((&o.1, &fl), (Fl::Val(a), Fl::Val(b)) if a == b) && o.0.vars == st.vars;
            let more = st.facts.split_off(base.min(st.facts.len()));
            match r.iter_mut().find(|o| same(o)) {
                Some(o) => o.2.push(more),
                None => r.push((st, fl, vec![more])),
            }
        }
        r.into_iter()
            .map(|(mut st, fl, mut ways)| {
                if ways.len() == 1 {
                    st.facts.extend(ways.pop().unwrap());
                } else {
                    let all: Vec<F> = ways[0].iter().filter(|f| ways.iter().all(|w| w.contains(f))).cloned().collect();
                    ways.iter_mut().for_each(|w| w.retain(|f| !all.contains(f)));
                    st.facts.extend(all);
                    if ways.len() < 4 && ways.iter().all(|w| w.len() < 5) {
                        st.facts.push(F::any(ways.into_iter().map(F::all)));
                    }
                }
                (st, fl)
            })
            .collect()
    }

    // ---- expresiones ----
    /// Sigue con cada resultado normal; los saltos pasan de largo.
    fn then(&mut self, outs: Vec<Out>, mut f: impl FnMut(&mut Self, St, V) -> M<Vec<Out>>) -> M<Vec<Out>> {
        let mut r = vec![];
        for (st, fl) in outs {
            match fl {
                Fl::Val(v) => r.extend(f(self, st, v)?),
                fl => r.push((st, fl)),
            }
        }
        Ok(r)
    }
    /// Evalúa varias en orden y sigue con todos sus valores.
    fn each(&mut self, xs: &[&X], st: St, f: &mut dyn FnMut(&mut Self, St, Vec<V>) -> M<Vec<Out>>) -> M<Vec<Out>> {
        self.each_from(xs, st, vec![], f)
    }
    fn each_from(&mut self, xs: &[&X], st: St, got: Vec<V>, f: &mut dyn FnMut(&mut Self, St, Vec<V>) -> M<Vec<Out>>) -> M<Vec<Out>> {
        let Some((x, rest)) = xs.split_first() else {
            return f(self, st, got);
        };
        let o = self.eval(x, st)?;
        self.then(o, |s, st, v| {
            let mut got = got.clone();
            got.push(v);
            s.each_from(rest, st, got, f)
        })
    }
    fn eval(&mut self, x: &X, st: St) -> M<Vec<Out>> {
        self.steps = self.steps.checked_sub(1).ok_or("hay demasiados caminos")?;
        if self.fuel == 0 || self.known.limit != 0 && self.known.work >= self.known.limit {
            return Err("es demasiado largo");
        }
        let b = self.body.clone();
        let pos = x.pos;
        match &x.k {
            XK::Int(n) => {
                let t = self.t(x);
                if t == F64 || matches!(self.k(t), K::F32) {
                    let v = self.fresh(t);
                    return Ok(val(st, v));
                }
                Ok(val(st, V::Int(Poly::int(*n))))
            }
            XK::Bool(v) => Ok(val(st, V::Bool(if *v { F::True } else { F::False }))),
            XK::Char(c) => Ok(val(st, V::Int(Poly::int(*c as i128)))),
            XK::Str(s) => {
                let n = s.len() as i128;
                let v = self.memo(Key::Text(s.clone()), |p| V::Seq(p.atom(), Poly::int(n)));
                if let (V::Seq(id, _), false) = (&v, s.contains('\0')) {
                    if let (p, Some(a)) = self.number(Key::NoZero(*id)) {
                        self.axiom(&[a], F::eq0(&p.plus_int(-1)));
                    }
                }
                Ok(val(st, v))
            }
            XK::Unit => Ok(val(st, UNIT_V)),
            XK::Foreign(_) => Err("llama a C"),
            XK::Local(l) => {
                // Un acceso para escribir solo se sigue si se usa en el sitio (ver Deref). Si se
                // guarda o se entrega, alguien podría cambiar por él lo que aquí se cree saber.
                if !self.inside && matches!(self.k(b.locals[*l as usize].ty), K::RefMut(_)) {
                    return Err("guarda un acceso para escribir");
                }
                let v = st.vars.get(l).cloned().ok_or("usa una variable que no sigo")?;
                Ok(val(st, v))
            }
            XK::Float(_) => {
                let t = self.t(x);
                let v = self.fresh(t);
                Ok(val(st, v))
            }
            XK::Deref(a) if matches!(a.k, XK::Local(l) if st.vars.contains_key(&l)) => {
                let XK::Local(l) = a.k else { unreachable!() };
                let v = st.vars[&l].clone();
                Ok(val(st, v))
            }
            XK::Deref(a) | XK::AddrOf(a) | XK::ToView(a) => self.eval(a, st),
            XK::Clone(a) => {
                let t = self.t(a);
                let t = self.view(t);
                self.unseen("clone", t);
                let own = self.custom("clone", t);
                let o = self.eval(a, st)?;
                self.then(o, |s, st, v| {
                    let v = if own { s.fresh(t) } else { v };
                    Ok(val(st, v))
                })
            }
            XK::Field(a, _) if self.is_box(a) => {
                let o = self.eval(a, st)?;
                self.then(o, |s, st, _| {
                    let v = V::Any(s.atom());
                    Ok(val(st, v))
                })
            }
            XK::Field(a, i) => {
                let t = self.t(x);
                let of = self.t(a);
                let o = self.eval(a, st)?;
                self.then(o, |s, mut st, v| {
                    if !b.loose.contains(&x.ord) {
                        s.uphold(&mut st, &v, of);
                    }
                    let v = s.part(&v, 0, *i, t)?;
                    Ok(val(st, v))
                })
            }
            XK::Index(a, i) if self.is_ptr(a) => {
                // Lo que hay dentro de una caja es la propia caja; de otros punteros no se sabe nada.
                match &a.k {
                    XK::Field(b, 0) if self.is_box(b) => self.eval(b, st),
                    _ => {
                        let t = self.t(x);
                        self.each(&[a, i], st, &mut |s, st, _| {
                            let v = s.fresh(t);
                            Ok(val(st, v))
                        })
                    }
                }
            }
            XK::Index(a, i) => {
                let t = self.t(x);
                let text = self.is_text(a);
                self.each(&[a, i], st, &mut |s, mut st, v| {
                    let (V::Seq(id, len), V::Int(i)) = (&v[0], &v[1]) else {
                        return Err("mira dentro de algo que no sigo");
                    };
                    s.need(&mut st, F::all([F::ge0(i), F::lt(i, len)]), Why::Bounds, pos);
                    // La biblioteca cambia listas a través de punteros: allí cada lectura es nueva.
                    let v = if s.inside && !text { s.fresh(t) } else { s.element(*id, len, i, t, text) };
                    Ok(val(st, v))
                })
            }
            XK::SliceRange(a, lo, hi, incl) => {
                let mut xs: Vec<&X> = vec![a];
                xs.extend(lo.iter().chain(hi).map(|x| &**x));
                let text = self.is_text(a);
                self.each(&xs, st, &mut |s, mut st, v| {
                    let V::Seq(id, len) = &v[0] else { return Err("corta algo que no sigo") };
                    let l = if lo.is_some() { int(&v[1])? } else { Poly::int(0) };
                    let h = if hi.is_some() { int(v.last().unwrap())?.plus_int(*incl as i128) } else { len.clone() };
                    s.need(&mut st, F::all([F::ge0(&l), F::ge(&h, &l), F::ge(len, &h)]), Why::Bounds, pos);
                    if text {
                        // Una letra no se puede partir por la mitad.
                        let whole = F::all([s.edge(*id, len, &l), s.edge(*id, len, &h)]);
                        s.need(&mut st, whole, Why::Bounds, pos);
                    }
                    let v = s.cut(*id, len, l, h);
                    Ok(val(st, v))
                })
            }
            XK::Bin(op, a, c) => {
                let t = self.t(x);
                self.each(&[a, c], st, &mut |s, mut st, v| {
                    let v = s.arith(op, t, &v[0], &v[1], &mut st, pos)?;
                    Ok(val(st, v))
                })
            }
            XK::Neg(a) => {
                let t = self.t(x);
                let o = self.eval(a, st)?;
                self.then(o, |s, mut st, v| {
                    let v = s.arith("-", t, &V::Int(Poly::int(0)), &v, &mut st, pos)?;
                    Ok(val(st, v))
                })
            }
            XK::Not(a) => {
                let t = self.t(x);
                let o = self.eval(a, st)?;
                self.then(o, |s, st, v| {
                    let v = match (&v, limits(&s.k(t))) {
                        (V::Bool(f), _) => V::Bool(f.not()),
                        (V::Int(p), Some((lo, hi))) => V::Int(Poly::int(lo + hi).sub(p)),
                        _ => return Err("usa una operación que no sigo"),
                    };
                    Ok(val(st, v))
                })
            }
            XK::Cast(a, wrap) => {
                let t = self.t(x);
                let o = self.eval(a, st)?;
                self.then(o, |s, mut st, v| {
                    let Some(l) = limits(&s.k(t)) else {
                        let v = s.fresh(t);
                        return Ok(val(st, v));
                    };
                    if !matches!(v, V::Int(_) | V::Bool(_)) {
                        // De decimal a entero: puede no caber.
                        if !*wrap {
                            s.doubt(Why::Cast, pos);
                        }
                        let v = s.fresh(t);
                        return Ok(val(st, v));
                    }
                    let p = s.as_number(&v)?;
                    let v = if *wrap {
                        s.wrapped("as%", &p, &Poly::int(0), &p, l)
                    } else {
                        s.need(&mut st, within(&p, l), Why::Cast, pos);
                        V::Int(p)
                    };
                    Ok(val(st, v))
                })
            }
            XK::Cmp(op, a, c) => {
                let m = if matches!(*op, "==" | "!=") { "eq" } else { "cmp" };
                let (mut own, ty) = (false, self.t(a));
                for a in [a, c] {
                    let t = self.t(a);
                    self.unseen(m, t);
                    own |= self.custom(m, t);
                }
                self.each(&[a, c], st, &mut |s, st, v| {
                    let f = if own { s.unknown() } else { s.compare(op, &v[0], &v[1], ty)? };
                    Ok(val(st, V::Bool(f)))
                })
            }
            XK::And(a, c) | XK::Or(a, c) => {
                let and = matches!(x.k, XK::And(..));
                let o = self.eval(a, st)?;
                self.then(o, |s, st, v| {
                    let V::Bool(fa) = v else { return Err("usa una condición que no sigo") };
                    let go = if and { fa.clone() } else { fa.not() };
                    let (skip, stop) = (go.not(), V::Bool(if and { F::False } else { F::True }));
                    let Some(yes) = s.assume(&st, &go) else {
                        return Ok(val(st, stop));
                    };
                    let known = yes.facts.len();
                    let mut o = s.eval(c, yes)?;
                    if o.len() == 1 && matches!(o[0].1, Fl::Val(V::Bool(_))) && o[0].0.vars == st.vars {
                        // Un solo camino: se queda como una condición, sin bifurcar.
                        let (mut n, Fl::Val(V::Bool(fb))) = o.pop().unwrap() else { unreachable!() };
                        let extra: Vec<F> = n.facts.split_off(known);
                        n.facts = st.facts;
                        n.facts.extend(extra.into_iter().map(|f| F::any([skip.clone(), f])));
                        let f = if and { F::all([fa, fb]) } else { F::any([fa, fb]) };
                        return Ok(val(n, V::Bool(f)));
                    }
                    if let Some(no) = s.assume(&st, &skip) {
                        o.push((no, Fl::Val(stop)));
                    }
                    Ok(o)
                })
            }
            XK::Call { fid, targs, args } => {
                let id = self.p.callee(&b, *fid, targs);
                let xs: Vec<&X> = args.iter().map(|a| &a.1).collect();
                let t = self.t(x);
                if let Some(c) = self.guided(&b, *fid, args) {
                    self.loopy = true;
                    if self.follow {
                        let was = (self.v.clone(), self.steps);
                        self.steps /= 12;
                        let given = self.steps;
                        let o = self.each(&xs[..xs.len() - 1], st.clone(), &mut |s, st, v| s.through(id, c, v, st, pos));
                        self.steps = if o.is_ok() { was.1 - (given - self.steps) } else { was.1 };
                        if o.is_ok() {
                            return o;
                        }
                        self.v = was.0;
                    }
                }
                self.each(&xs, st, &mut |s, st, v| s.call(id, args, v, t, st, pos))
            }
            XK::CallLocal(l, args) => {
                let xs: Vec<&X> = args.iter().map(|a| &a.1).collect();
                if let Some(f) = self.frames.last().filter(|f| f.param == *l && Rc::ptr_eq(&f.callee, &b)).cloned() {
                    return self.each(&xs, st, &mut |s, st, v| s.enter(&f, v, st));
                }
                // Lo que pueda pararla se mira donde se escribió la función.
                let t = self.t(x);
                self.each(&xs, st, &mut |s, mut st, _| {
                    for (m, a) in args {
                        if *m == Mode::Mut {
                            let t = s.t(a);
                            let new = s.fresh(t);
                            s.write(&mut st, a, new)?;
                        }
                    }
                    let v = s.fresh(t);
                    Ok(val(st, v))
                })
            }
            XK::Closure(i) => {
                // Se ejecutará no se sabe cuántas veces: lo que toca queda desconocido.
                let mut st = st;
                let mut touched = BTreeSet::new();
                assigned(&b, &b.closures[*i].body, &mut touched);
                for l in touched {
                    if st.vars.contains_key(&l) {
                        let v = self.fresh(b.locals[l as usize].ty);
                        st.vars.insert(l, v);
                    }
                }
                if self.quiet == 0 && self.spec == 0 {
                    // Una vez con argumentos cualesquiera vale por todas.
                    let mut st = st.clone();
                    for (_, l) in &b.closures[*i].params {
                        let v = self.fresh(b.locals[*l as usize].ty);
                        st.vars.insert(*l, v);
                    }
                    self.eval(&b.closures[*i].body, st)?;
                }
                let v = V::Any(self.atom());
                Ok(val(st, v))
            }
            XK::Intrin(n, _, v) => self.intrinsic(n, x, v, st),
            XK::Make(k, fs) => {
                let t = self.t(x);
                let seq = self.is_seq(t);
                let xs: Vec<&X> = fs.iter().map(|f| &f.1).collect();
                self.each(&xs, st, &mut |s, st, v| {
                    if seq {
                        // Una lista por dentro: puntero, longitud y sitio reservado.
                        let i = fs.iter().position(|f| f.0 == 1).ok_or("crea algo que no sigo")?;
                        let new = V::Seq(s.atom(), int(&v[i])?);
                        return Ok(val(st, new));
                    }
                    let mut out = vec![UNIT_V; v.len()];
                    for (f, v) in fs.iter().zip(v) {
                        *out.get_mut(f.0 as usize).ok_or("crea algo que no sigo")? = v;
                    }
                    Ok(val(st, V::Make(*k, out)))
                })
            }
            XK::List(v) => {
                let xs: Vec<&X> = v.iter().collect();
                self.each(&xs, st, &mut |s, st, v| {
                    let n = v.len() as i128;
                    if s.spec == 0 && !s.inside {
                        let new = s.made(Def::Lit(v), Poly::int(n));
                        return Ok(val(st, new));
                    }
                    // En un contrato los números no tienen límite, y ahí dentro sí.
                    let id = s.atom();
                    for (i, v) in v.into_iter().enumerate() {
                        s.memo.insert(Key::Elem(id, Poly::int(i as i128)), v);
                    }
                    Ok(val(st, V::Seq(id, Poly::int(n))))
                })
            }
            XK::Fmt(p) | XK::Print { parts: p, .. } => {
                let t = self.t(x);
                let xs: Vec<&X> = p.iter().filter_map(|p| if let FP::Val(x, _) = p { Some(x) } else { None }).collect();
                for x in &xs {
                    let t = self.t(x);
                    self.unseen("show", t);
                }
                self.each(&xs, st, &mut |s, st, _| {
                    let v = s.fresh(t);
                    Ok(val(st, v))
                })
            }
            XK::Panic(_) => {
                let mut st = st;
                self.need(&mut st, F::False, Why::Panic, pos);
                Ok(vec![])
            }
            XK::If(c, t, e) => {
                let o = self.eval(c, st)?;
                self.then(o, |s, st, v| {
                    let V::Bool(f) = v else { return Err("usa una condición que no sigo") };
                    let base = st.facts.len();
                    let mut r = vec![];
                    if let Some(st) = s.assume(&st, &f) {
                        r.extend(s.eval(t, st)?);
                    }
                    if let Some(st) = s.assume(&st, &f.not()) {
                        match e {
                            Some(e) => r.extend(s.eval(e, st)?),
                            None => r.extend(val(st, UNIT_V)),
                        }
                    }
                    Ok(s.join(base, r))
                })
            }
            XK::Quant(any, run) => self.quantifier(*any, run, st),
            XK::Match { scrut, mode, arms } => {
                let t = self.t(scrut);
                let o = self.eval(scrut, st)?;
                self.then(o, |s, mut st, v| {
                    let base = st.facts.len();
                    let mut r = vec![];
                    for a in arms {
                        let mut binds = vec![];
                        let f = s.pattern(&a.pat, &v, t, &mut binds)?;
                        let change = *mode == Mode::Mut && !binds.is_empty();
                        let Some(mut yes) = s.assume(&st, &f) else { continue };
                        if change {
                            for (l, v) in binds {
                                let lt = b.locals[l as usize].ty;
                                let inner = if let K::RefMut(a) = s.k(lt) { a } else { lt };
                                if s.has_mut(inner, 0) {
                                    return Err("guarda un acceso para escribir");
                                }
                                yes.vars.insert(l, v);
                            }
                        } else {
                            s.bind(&mut yes, binds)?;
                        }
                        let mut taken = f;
                        if let Some(g) = &a.guard {
                            let V::Bool(g) = s.peek(g, &yes)? else { return Err("usa una condición que no sigo") };
                            taken = F::all([taken, g.clone()]);
                            match s.assume(&yes, &g) {
                                Some(st) => yes = st,
                                None => continue,
                            }
                        }
                        if change {
                            // Mientras la rama usa los trozos nadie más mira el valor entero, y
                            // después puede haber cambiado de cualquier manera.
                            let v = s.fresh(t);
                            s.write(&mut yes, scrut, v)?;
                        }
                        r.extend(s.eval(&a.body, yes)?);
                        match s.assume(&st, &taken.not()) {
                            Some(n) => st = n,
                            None => break,
                        }
                    }
                    Ok(s.join(base, r))
                })
            }
            XK::LetPat { pat, init, els } => {
                let t = self.t(init);
                let o = self.eval(init, st)?;
                self.then(o, |s, st, v| {
                    let mut binds = vec![];
                    let f = s.pattern(pat, &v, t, &mut binds)?;
                    let mut r = vec![];
                    if let Some(mut st) = s.assume(&st, &f) {
                        s.bind(&mut st, binds)?;
                        r.extend(val(st, UNIT_V));
                    }
                    if let (Some(e), Some(st)) = (els, s.assume(&st, &f.not())) {
                        r.extend(s.eval(e, st)?);
                    }
                    Ok(r)
                })
            }
            XK::Block(v, tail) => {
                let mut o = val(st, UNIT_V);
                for x in v.iter().chain(tail.as_deref()) {
                    o = self.then(o, |s, st, _| s.eval(x, st))?;
                }
                if tail.is_none() {
                    o = self.then(o, |_, st, _| Ok(val(st, UNIT_V)))?;
                }
                Ok(o)
            }
            XK::Let(l, i) => {
                let o = self.eval(i, st)?;
                self.then(o, |s, mut st, v| {
                    s.bind(&mut st, vec![(*l, v)])?;
                    Ok(val(st, UNIT_V))
                })
            }
            XK::Assign(l, r) => {
                let o = self.eval(r, st)?;
                self.then(o, |s, st, v| {
                    // Calcular el sitio comprueba sus índices.
                    let o = if matches!(l.k, XK::Local(_)) { val(st, UNIT_V) } else { s.eval(l, st)? };
                    s.then(o, |s, mut st, _| {
                        s.write(&mut st, l, v.clone())?;
                        Ok(val(st, UNIT_V))
                    })
                })
            }
            XK::OpAssign(op, l, r) => {
                let t = self.t(l);
                self.each(&[r, l], st, &mut |s, mut st, v| {
                    let v = s.arith(op, t, &v[1], &v[0], &mut st, pos)?;
                    s.write(&mut st, l, v)?;
                    Ok(val(st, UNIT_V))
                })
            }
            XK::Discard(a) => {
                let o = self.eval(a, st)?;
                self.then(o, |_, st, _| Ok(val(st, UNIT_V)))
            }
            XK::Return(v) => {
                let o = match v {
                    Some(v) => self.eval(v, st)?,
                    None => val(st, UNIT_V),
                };
                Ok(o.into_iter().map(|(st, f)| (st, if let Fl::Val(v) = f { Fl::Return(v) } else { f })).collect())
            }
            XK::Break => Ok(vec![(st, Fl::Break)]),
            XK::Continue => Ok(vec![(st, Fl::Continue)]),
            XK::While(c, body) => self.repeat(Lp::While(c, body), body, Some(c), st),
            XK::Loop(body) => self.repeat(Lp::Loop(body), body, None, st),
            XK::ForRange { var, lo, hi, incl, body } => self.each(&[lo, hi], st, &mut |s, st, v| {
                let hi = int(&v[1])?.plus_int(*incl as i128);
                s.repeat(Lp::Range(*var, int(&v[0])?, hi, body), body, None, st)
            }),
            XK::ForEach { seq, init, elem, body } => {
                let change = b.locals[*seq as usize].wview;
                let text = self.is_text(init);
                let t = b.locals[*elem as usize].ty;
                let o = self.eval(init, st)?;
                self.then(o, |s, mut st, v| {
                    let V::Seq(mut id, n) = v else { return Err("recorre algo que no sigo") };
                    let place = (change && !text && !s.inside && s.fixed(init)).then_some(&**init);
                    if change && place.is_none() {
                        // Mientras dura el bucle nadie más mira la lista.
                        id = s.atom();
                        s.write(&mut st, init, V::Seq(id, n.clone()))?;
                    }
                    s.repeat(Lp::Each(*elem, id, n, t, change, text, body, place), body, None, st)
                })
            }
        }
    }
    fn bind(&mut self, st: &mut St, binds: Vec<(u32, V)>) -> M<()> {
        for (l, v) in binds {
            let (t, w) = (self.body.locals[l as usize].ty, self.body.locals[l as usize].wview);
            if self.inside {
                st.vars.insert(l, v);
                continue;
            }
            if w || self.has_mut(t, 0) {
                return Err("guarda un acceso para escribir");
            }
            st.vars.insert(l, v);
        }
        Ok(())
    }
    /// Campo `i` de la variante `k`.
    fn part(&mut self, v: &V, k: u32, i: u32, t: Ty) -> M<V> {
        match v {
            V::Make(n, fs) if *n == k => fs.get(i as usize).cloned().ok_or("mira un campo que no sigo"),
            V::Any(id) => Ok(self.memo(Key::Part(*id, k, i), |s| s.fresh(t))),
            V::Seq(_, n) if i == 1 => Ok(V::Int(n.clone())),
            V::Seq(id, n) if i == 2 => Ok(self.memo(Key::Part(*id, 9, i), |s| {
                let a = s.atom();
                let p = Poly::atom(a);
                s.axiom(&[a], F::all([F::ge(&p, n), F::ge(&Poly::int(MOST), &p)]));
                V::Int(p)
            })),
            V::Seq(..) => Ok(V::Any(self.atom())),
            _ => Err("mira un campo que no sigo"),
        }
    }
    fn pattern(&mut self, p: &TP, v: &V, t: Ty, binds: &mut Vec<(u32, V)>) -> M<F> {
        Ok(match &p.k {
            TPK::Wild => F::True,
            TPK::Bind(l) => {
                binds.push((*l, v.clone()));
                F::True
            }
            TPK::Int(n) => match v {
                V::Bool(f) => if *n != 0 { f.clone() } else { f.not() },
                v => F::eq0(&int(v)?.plus_int(-*n)),
            },
            TPK::Range(a, b) => within(&int(v)?, (*a, *b)),
            TPK::Str(_) => self.unknown(),
            TPK::Or(ps) => {
                let mut r = vec![];
                for p in ps {
                    let n = binds.len();
                    r.push(self.pattern(p, v, t, binds)?);
                    if binds.len() > n {
                        return Err("usa un patrón que no sigo");
                    }
                }
                F::any(r)
            }
            TPK::Variant(k, ps) => {
                let b = self.body.clone();
                let t = b.t(&mut self.p.cx, t);
                let t = self.strip(t);
                let fields = self.p.cx.fields(t);
                let mut r = vec![match v {
                    V::Make(n, _) => if n == k { F::True } else { return Ok(F::False) },
                    V::Any(id) => {
                        let (tag, new) = self.number(Key::Tag(*id));
                        if let Some(a) = new {
                            self.axiom(&[a], within(&tag, (0, fields.len() as i128 - 1)));
                        }
                        F::eq0(&tag.plus_int(-(*k as i128)))
                    }
                    _ => return Err("usa un patrón que no sigo"),
                }];
                for (i, p) in ps.iter().enumerate() {
                    let ft = fields[*k as usize][i];
                    let w = self.part(v, *k, i as u32, ft)?;
                    r.push(self.pattern(p, &w, ft, binds)?);
                }
                F::all(r)
            }
        })
    }
    // ---- textos y trozos ----
    fn texts(&mut self, v: &V, t: Ty, at: &mut Place, out: &mut Vec<Place>) {
        let t = self.strip(t);
        match (v, self.k(t)) {
            (V::Seq(..), _) if t == STR || t == self.p.cx.string_ty() => out.push(at.clone()),
            (V::Make(0, fs), K::Tuple(_) | K::Adt(..)) => {
                let ts = self.p.cx.fields(t).first().cloned().unwrap_or_default();
                for (i, (f, t)) in fs.iter().zip(ts).enumerate() {
                    at.1.push(i as u32);
                    self.texts(f, t, at, out);
                    at.1.pop();
                }
            }
            _ => {}
        }
    }
    fn element(&mut self, id: u32, len: &Poly, i: &Poly, t: Ty, text: bool) -> V {
        if !text {
            return self.read(id, i, t);
        }
        let (own, at) = match self.cuts.get(&id) {
            Some((o, _, l)) => (*o, l.add(i)),
            None => (id, i.clone()),
        };
        let was = self.atoms;
        let v = self.memo(Key::Elem(own, at), |s| s.fresh(t));
        if let (true, V::Int(p), true) = (text, &v, self.atoms != was) {
            // UTF-8: un byte menor que 128 es una letra entera.
            let mut s = BTreeSet::new();
            p.atoms(&mut s);
            let both = F::all([self.edge(id, len, i), self.edge(id, len, &i.plus_int(1))]);
            self.axiom(&s.into_iter().collect::<Vec<_>>(), F::any([F::ge(p, &Poly::int(128)), both]));
        }
        v
    }
    fn cut(&mut self, id: u32, len: &Poly, l: Poly, h: Poly) -> V {
        let n = h.sub(&l);
        let from = match self.cuts.get(&id) {
            Some((o, m, k)) => (*o, m.clone(), k.add(&l)),
            None => (id, len.clone(), l.clone()),
        };
        let v = self.memo(Key::Cut(id, l, h), |s| V::Seq(s.atom(), n));
        if let V::Seq(new, _) = &v {
            self.cuts.insert(*new, from);
        }
        v
    }
    /// En la posición `at` del texto empieza una letra, o se acaba.
    fn edge(&mut self, id: u32, len: &Poly, at: &Poly) -> F {
        let (id, len, at) = match self.cuts.get(&id) {
            Some((o, n, l)) => (*o, n.clone(), l.add(at)),
            None => (id, len.clone(), at.clone()),
        };
        if at.as_int() == Some(0) || at == len {
            return F::True;
        }
        let (p, new) = self.number(Key::Edge(id, at.clone()));
        let f = F::eq0(&p.plus_int(-1));
        if let Some(a) = new {
            self.axiom(&[a], within(&p, (0, 1)));
            self.axiom(&[a], F::any([F::eq0(&at).not(), f.clone()]));
            self.axiom(&[a], F::any([F::eq(&at, &len).not(), f.clone()]));
        }
        f
    }

    /// Una condición de la que no se sabe nada.
    fn unknown(&mut self) -> F {
        F::eq0(&Poly::atom(self.atom()))
    }

    // ---- operaciones ----
    fn compare(&mut self, op: &str, a: &V, b: &V, t: Ty) -> M<F> {
        let eq = match (a, b) {
            (V::Int(a), V::Int(b)) => match op {
                "<" => return Ok(F::lt(a, b)),
                ">" => return Ok(F::lt(b, a)),
                "<=" => return Ok(F::ge(b, a)),
                ">=" => return Ok(F::ge(a, b)),
                _ => F::eq(a, b),
            },
            _ if matches!(op, "==" | "!=") => self.equal(a, b, t),
            _ => self.unknown(),
        };
        Ok(match op {
            "==" => eq,
            "!=" => eq.not(),
            _ => self.unknown(),
        })
    }
    /// Resultado de una operación que da la vuelta: el exacto, `p`, si cabe.
    fn wrapped(&mut self, op: &'static str, a: &Poly, b: &Poly, p: &Poly, l: (i128, i128)) -> V {
        if p.as_int().is_some_and(|n| l.0 <= n && n <= l.1) {
            return V::Int(p.clone());
        }
        let (r, new) = self.number(Key::Op(op, a.clone(), b.clone(), l.1));
        if let Some(x) = new {
            self.axiom(&[x], within(&r, l));
            self.axiom(&[x], F::any([F::eq(&r, p), within(p, l).not()]));
        }
        V::Int(r)
    }
    /// a = b·q + r, como divide el procesador (hacia cero).
    fn divide(&mut self, a: &Poly, b: &Poly) -> (Poly, Poly) {
        if let (Some(x), Some(y)) = (a.as_int(), b.as_int()) {
            if y != 0 {
                return (Poly::int(x / y), Poly::int(x % y));
            }
        }
        let (q, new) = self.number(Key::Quot(a.clone(), b.clone()));
        let (r, _) = self.number(Key::Rem(a.clone(), b.clone()));
        if new.is_some() {
            let z = Poly::int(0);
            let m = z.sub(b);
            let size = |b: &Poly| F::all([F::lt(&r, b), F::lt(&z.sub(&r), b)]);
            let f = F::all([
                F::eq(a, &b.mul(&q).add(&r)),
                F::any([F::all([F::ge0(a), F::ge0(&r)]), F::all([F::lt(a, &z), F::ge(&z, &r)])]),
                match b.as_int() {
                    Some(n) => size(if n > 0 { b } else { &m }),
                    None => F::any([size(b), size(&m)]),
                },
            ]);
            let both = [self.atoms - 1, self.atoms];
            self.axiom(&both, F::any([F::eq0(b), f]));
            if b.as_int().is_none() {
                let simple = F::all([F::ge0(&q), F::ge(a, &q), F::ge(a, &r)]);
                self.axiom(&both, F::any([F::lt(a, &z), F::lt(b, &Poly::int(1)), simple]));
            }
        }
        (q, r)
    }
    fn arith(&mut self, op: &'static str, t: Ty, a: &V, b: &V, st: &mut St, pos: Pos) -> M<V> {
        if t == BOOL {
            let (V::Bool(a), V::Bool(b)) = (a, b) else { return Err("usa una operación que no sigo") };
            let both = F::all([a.clone(), b.clone()]);
            let one = F::any([a.clone(), b.clone()]);
            return Ok(V::Bool(match op {
                "&" => both,
                "|" => one,
                _ => F::all([one, both.not()]),
            }));
        }
        let Some(l) = limits(&self.k(t)) else {
            return Ok(self.fresh(t));
        };
        let (a, b) = (int(a)?, int(b)?);
        let exact = match op {
            "+" | "+%" => a.add(&b),
            "-" | "-%" => a.sub(&b),
            "*" | "*%" => a.mul(&b),
            _ => Poly::int(0),
        };
        Ok(V::Int(match op {
            "+" | "-" | "*" => {
                self.need(st, within(&exact, l), Why::Overflow, pos);
                exact
            }
            "+%" | "-%" | "*%" => {
                // Si se ve que cabe, no da la vuelta.
                if let Some((Some(x), Some(y))) = exact_(|| self.span(&st.facts, &exact, false)) {
                    if x.add(Q { n: -l.0, d: 1 }).n >= 0 && y.add(Q { n: -l.1, d: 1 }).n <= 0 {
                        return Ok(V::Int(exact));
                    }
                }
                return Ok(self.wrapped(op, &a, &b, &exact, l));
            }
            "/" | "%" => {
                self.need(st, F::eq0(&b).not(), Why::Zero, pos);
                if l.0 < 0 {
                    let bad = F::all([F::eq0(&a.plus_int(-l.0)), F::eq0(&b.plus_int(1))]);
                    self.need(st, bad.not(), Why::Overflow, pos);
                }
                let (q, r) = self.divide(&a, &b);
                if op == "/" { q } else { r }
            }
            "<<" | ">>" => {
                let bits = (l.1 - l.0 + 1).ilog2() as i128;
                self.need(st, within(&b, (0, bits - 1)), Why::Overflow, pos);
                match b.as_int().filter(|n| (0..bits).contains(n)) {
                    Some(n) if op == "<<" => {
                        let p = a.scale(Q { n: 1 << n, d: 1 });
                        return Ok(self.wrapped(op, &a, &b, &p, l));
                    }
                    Some(n) => self.floor(&a, 1 << n).0,
                    None => return Ok(self.any_op(op, &a, &b, l)),
                }
            }
            "&" => {
                let mask = |p: &Poly| p.as_int().filter(|n| *n >= 0 && (n + 1) & n == 0);
                match (mask(&a), mask(&b)) {
                    (_, Some(m)) => self.floor(&a, m + 1).1,
                    (Some(m), _) => self.floor(&b, m + 1).1,
                    _ => return Ok(self.any_op(op, &a, &b, l)),
                }
            }
            _ => return Ok(self.any_op(op, &a, &b, l)),
        }))
    }
    /// Operación de bits de la que solo se sabe que cabe en su tipo.
    fn any_op(&mut self, op: &'static str, a: &Poly, b: &Poly, l: (i128, i128)) -> V {
        let (r, new) = self.number(Key::Op(op, a.clone(), b.clone(), l.1));
        if let Some(x) = new {
            self.axiom(&[x], within(&r, l));
        }
        V::Int(r)
    }
    /// a = n·q + r con 0 <= r < n.
    fn floor(&mut self, a: &Poly, n: i128) -> (Poly, Poly) {
        let (q, new) = self.number(Key::Op("floor", a.clone(), Poly::int(n), 0));
        let r = a.plus(&q, Q { n: -n, d: 1 });
        if let Some(x) = new {
            self.axiom(&[x], within(&r, (0, n - 1)));
        }
        (q, r)
    }

    // ---- escribir ----
    fn write(&mut self, st: &mut St, x: &X, v: V) -> M<()> {
        match &x.k {
            XK::Local(l) => {
                st.vars.insert(*l, v);
                Ok(())
            }
            XK::Deref(a) | XK::AddrOf(a) | XK::ToView(a) => self.write(st, a, v),
            XK::Index(a, _) if self.is_ptr(a) => match &a.k {
                XK::Field(b, 0) if self.is_box(b) => self.write(st, b, v),
                _ => Ok(()),
            },
            XK::Field(a, _) if self.is_box(a) => Ok(()),
            XK::Field(a, i) => {
                let t = self.t(a);
                let t = self.strip(t);
                let cur = self.peek(a, st)?;
                if let V::Seq(_, n) = &cur {
                    let new = V::Seq(self.atom(), if *i == 1 { int(&v)? } else { n.clone() });
                    return self.write(st, a, new);
                }
                let types = self.p.cx.fields(t)[0].clone();
                let mut fs = vec![];
                for (j, ft) in types.iter().enumerate() {
                    fs.push(self.part(&cur, 0, j as u32, *ft)?);
                }
                fs[*i as usize] = v;
                self.write(st, a, V::Make(0, fs))
            }
            XK::Index(a, _) | XK::SliceRange(a, ..) => match self.peek(a, st)? {
                V::Seq(old, n) => {
                    let def = match (&x.k, &v) {
                        _ if self.inside || self.is_text(a) => None,
                        (XK::Index(_, i), _) => self.spot(i, st).map(|at| Def::Store { old, at, v }),
                        (XK::SliceRange(_, lo, _, _), V::Seq(part, m)) => {
                            let lo = match lo {
                                Some(lo) => self.spot(lo, st),
                                None => Some(Poly::int(0)),
                            };
                            lo.map(|lo| Def::Splice { old, hi: lo.add(m), lo, part: *part })
                        }
                        _ => None,
                    };
                    let new = match def {
                        Some(d) => self.made(d, n),
                        None => V::Seq(self.atom(), n),
                    };
                    self.write(st, a, new)
                }
                _ => {
                    let t = self.t(a);
                    let new = self.fresh(t);
                    self.write(st, a, new)
                }
            },
            XK::Call { args, .. } => {
                for (m, a) in args {
                    if *m == Mode::Mut {
                        let t = self.t(a);
                        let new = self.fresh(t);
                        self.write(st, a, new)?;
                    }
                }
                Ok(())
            }
            _ => Err("escribe en un sitio que no sigo"),
        }
    }

    // ---- lo que se ejecuta sin verse ----
    fn view(&self, mut t: Ty) -> Ty {
        while let K::Ref(a) | K::RefMut(a) = self.p.cx.k(t) {
            t = *a;
        }
        t
    }
    fn is_box(&mut self, x: &X) -> bool {
        let t = self.t(x);
        let t = self.view(t);
        matches!(self.p.cx.k(t), K::Adt(d, _) if *d == self.p.cx.boxed)
    }
    fn is_ptr(&mut self, x: &X) -> bool {
        let t = self.t(x);
        matches!(self.p.cx.k(t), K::Ptr(_))
    }
    fn is_text(&mut self, x: &X) -> bool {
        let t = self.t(x);
        let t = self.strip(t);
        t == STR || t == self.p.cx.string_ty()
    }
    /// Comparar, copiar, enseñar, mezclar o destruir un `t` llama a estos métodos.
    fn unseen(&mut self, m: &'static str, t: Ty) {
        if self.quiet > 0 || self.spec > 0 || !self.hidden.insert((m, t)) {
            return;
        }
        match self.k(t) {
            K::Ref(a) | K::RefMut(a) if m != "drop" => self.unseen(m, a),
            K::Slice(a) if !matches!(m, "drop" | "clone") => {
                if let Some(f) = self.p.cx.methods.get(&("[]", m)).copied() {
                    let id = self.p.cx.inst(f, vec![a]);
                    self.v.calls.insert(id);
                }
            }
            k @ (K::Tuple(_) | K::Adt(..)) => {
                if let (Some(f), K::Adt(_, a)) = (self.p.cx.user_method(t, m), k) {
                    let id = self.p.cx.inst(f, a);
                    self.v.calls.insert(id);
                    if m != "drop" {
                        return;
                    }
                }
                let fields: Vec<Ty> = self.p.cx.fields(t).iter().flatten().copied().collect();
                fields.into_iter().for_each(|f| self.unseen(m, f));
            }
            _ => {}
        }
    }
    /// Todo lo que una función podría destruir: sus variables y sus valores intermedios.
    fn drops(&mut self, b: &Rc<Body>) {
        let mut types: BTreeSet<Ty> = b.locals.iter().map(|l| l.ty).collect();
        for x in [&b.root].into_iter().chain(b.closures.iter().map(|c| &c.body)) {
            any(x, &mut |x| {
                types.insert(x.ty);
                false
            });
        }
        for t in types {
            let t = b.t(&mut self.p.cx, t);
            self.unseen("drop", t);
        }
    }
    /// ¿Ha escrito alguien su propio `m` para `t` o algo que lleva dentro?
    fn custom(&mut self, m: &'static str, t: Ty) -> bool {
        let (mut seen, mut todo) = (BTreeSet::new(), vec![t]);
        while let Some(t) = todo.pop() {
            if !seen.insert(t) {
                continue;
            }
            match self.k(t) {
                K::Ref(a) | K::RefMut(a) | K::Slice(a) | K::Ptr(a) => todo.push(a),
                k @ (K::Tuple(_) | K::Adt(..)) => {
                    if self.p.cx.user_method(t, m).is_some_and(|f| !self.p.cx.fns[f].is_std) {
                        return true;
                    }
                    if let K::Adt(_, a) = k {
                        todo.extend(a);
                    }
                    todo.extend(self.p.cx.fields(t).iter().flatten());
                }
                _ => {}
            }
        }
        false
    }

    // ---- la biblioteca ----
    /// Operaciones que solo usa la biblioteca. Que toquen la memoria que deben es cosa suya;
    /// ninguna se para, salvo por falta de memoria.
    fn intrinsic(&mut self, n: &'static str, x: &X, args: &[X], st: St) -> M<Vec<Out>> {
        let t = self.t(x);
        let ty = |s: &mut Self, i: usize| args.get(i).map(|a| s.t(a));
        match n {
            "__radix" | "__needs_drop" => {
                let b = self.body.clone();
                let XK::Intrin(_, of, _) = &x.k else { unreachable!() };
                let of = b.t(&mut self.p.cx, *of);
                let v = if n == "__needs_drop" {
                    V::Bool(if self.p.cx.needs_drop(of) { F::True } else { F::False })
                } else {
                    V::Int(Poly::int(self.p.cx.radix(of) as i128))
                };
                return Ok(val(st, v));
            }
            "__cmp" | "__hash" | "__drop" => {
                if let Some(a) = ty(self, 0) {
                    self.unseen(&n[2..], a);
                }
            }
            "__own" => {
                if let Some(a) = ty(self, 0) {
                    let a = self.view(a);
                    self.unseen("clone", a);
                }
            }
            "__show" => {
                if let Some(a) = ty(self, 1) {
                    self.unseen("show", a);
                }
            }
            "__law" => {
                let XK::Call { fid, targs, args: fields } = &args[0].k else { unreachable!() };
                let b = self.body.clone();
                let id = self.p.callee(&b, *fid, targs);
                let xs: Vec<&X> = fields.iter().map(|a| &a.1).collect();
                let guess = self.guessed(x);
                self.raw += 1;
                let r = self.each(&xs, st, &mut |s, mut st, v| {
                    let b = body_of(s.p, id).unwrap();
                    let vars: BTreeMap<u32, V> = b.params.iter().map(|p| p.1).zip(v).collect();
                    if let Some(name) = guess {
                        // Lo supuesto se mira parte a parte, y no se comprueba al ejecutar.
                        for (i, part) in parts_of(&b.root).into_iter().enumerate() {
                            let was = std::mem::replace(&mut s.defined, true);
                            let f = s.formula(&b, part, vars.clone());
                            s.defined = was;
                            match f {
                                Ok(f) if s.spec > 0 || s.quiet > 0 || s.prove(&st.facts, &f) => st.facts.push(f),
                                _ if s.spec == 0 && s.quiet == 0 => drop(s.v.fallen.insert((name, i))),
                                _ => {}
                            }
                        }
                        return Ok(val(st, UNIT_V));
                    }
                    let was = std::mem::replace(&mut s.defined, true);
                    let f = s.formula(&b, &b.root, vars);
                    s.defined = was;
                    s.need(&mut st, f?, Why::Law, x.pos);
                    if s.spec == 0 && s.quiet == 0 {
                        s.v.calls.insert(id);
                    }
                    Ok(val(st, UNIT_V))
                });
                self.raw -= 1;
                return r;
            }
            "__init" => {
                let o = self.eval(&args[1], st)?;
                return self.then(o, |s, mut st, v| {
                    s.write(&mut st, &args[0], v)?;
                    Ok(val(st, UNIT_V))
                });
            }
            _ => {}
        }
        let xs: Vec<&X> = args.iter().collect();
        self.each(&xs, st, &mut |s, mut st, v| {
            let r = match (n, v.as_slice()) {
                ("__len", [V::Seq(_, n)]) => V::Int(n.clone()),
                ("__len", _) => return Err("mide algo que no sigo"),
                ("__take" | "__wide", [v]) => v.clone(),
                ("__str" | "__slice", [_, V::Int(n)]) => V::Seq(s.atom(), n.clone()),
                ("__show", _) => {
                    let t = s.p.cx.string_ty();
                    let new = s.fresh(t);
                    s.write(&mut st, &args[0], new)?;
                    UNIT_V
                }
                _ => s.fresh(t),
            };
            Ok(val(st, r))
        })
    }
    /// Lo que hacen las operaciones básicas de listas y textos, contado con longitudes.
    fn library(&mut self, d: &crate::parser::FnDecl, id: usize, args: &[(Mode, X)], v: &[V], ret: Ty, st: &mut St, pos: Pos) -> M<Option<Vec<Out>>> {
        if d.self_ty.is_none() {
            // Con enteros, `min` y `max` son uno de los dos.
            if let ("min" | "max", [V::Int(a), V::Int(b)], 0) = (d.name, v, self.spec) {
                if limits(&self.k(ret)).is_some() {
                    let r = self.app(id, v.to_vec());
                    let p = int(&r)?;
                    let side = |x: &Poly| if d.name == "min" { F::ge(x, &p) } else { F::ge(&p, x) };
                    st.facts.extend([side(a), side(b), F::any([F::eq(&p, a), F::eq(&p, b)])]);
                    return Ok(Some(val(st.clone(), r)));
                }
            }
            // `[x; n]`
            if let ("__filled", [_, V::Int(n)]) = (d.name, v) {
                self.also(id);
                let new = match self.fits(st, n) {
                    true if !self.inside => self.made(Def::Same(v[0].clone()), n.clone()),
                    true => V::Seq(self.atom(), n.clone()),
                    false => self.fresh(ret),
                };
                return Ok(Some(val(st.clone(), new)));
            }
            if let ("same_items", [V::Seq(a, n), V::Seq(b, m)], true) = (d.name, v, d.is_std) {
                self.also(id);
                let t = self.elem_type(&self.body.clone(), &args[0].1);
                let f = if self.plain(t) { F::all([F::eq(n, m), F::eq(&self.bag(*a), &self.bag(*b))]) } else { self.unknown() };
                return Ok(Some(val(st.clone(), V::Bool(f))));
            }
            return Ok((d.name == "__full").then(Vec::new));
        }
        if let (false, [V::Seq(a, n), rest @ ..], false) = (self.inside, v, matches!(d.self_ty, Some(TypeE::Name(_, "str" | "String", _)))) {
            if let Some(o) = self.look(d, id, args, (*a, n), rest, ret, st)? {
                return Ok(Some(o));
            }
        }
        let of = args.first().map(|a| {
            let t = self.t(&a.1);
            self.strip(t)
        });
        let string = self.p.cx.string_ty();
        let list = of.is_some_and(|t| self.is_list(t));
        let grows = list || of == Some(string);
        let text = of == Some(string) || of == Some(STR);
        // Una lista que crece hasta `n`: si no cupiera, el programa se habría quedado sin memoria.
        let grown = |s: &mut Self, st: &mut St, n: Poly| -> M<Option<Vec<Out>>> {
            st.facts.push(within(&n, (0, MOST)));
            // Qué hay ahora dentro.
            let def = match (d.name, v) {
                _ if s.inside || !list => None,
                ("push", [V::Seq(old, at), v]) => Some(Def::Store { old: *old, at: at.clone(), v: v.clone() }),
                ("clear", _) => Some(Def::Lit(vec![])),
                ("extend", [V::Seq(old, lo), V::Seq(part, m)]) => Some(Def::Splice { old: *old, lo: lo.clone(), hi: lo.add(m), part: *part }),
                ("resize", [V::Seq(old, lo), _, v]) => {
                    let V::Seq(part, _) = s.made(Def::Same(v.clone()), n.clone()) else { unreachable!() };
                    Some(Def::Splice { old: *old, lo: lo.clone(), hi: n.clone(), part })
                }
                _ => None,
            };
            let new = match def {
                Some(d) => s.made(d, n),
                None => V::Seq(s.atom(), n),
            };
            s.write(st, &args[0].1, new)?;
            Ok(Some(val(st.clone(), UNIT_V)))
        };
        Ok(match (d.name, v) {
            ("len", [V::Seq(_, n)]) => Some(val(st.clone(), V::Int(n.clone()))),
            ("is_empty", [V::Seq(_, n)]) => Some(val(st.clone(), V::Bool(F::eq0(n)))),
            ("new", []) | ("with_capacity", [_]) if self.is_list(ret) || ret == string => {
                if let [V::Int(n)] = v {
                    st.facts.push(F::ge(&Poly::int(MOST), n));
                }
                let new = V::Seq(self.atom(), Poly::int(0));
                Some(val(st.clone(), new))
            }
            ("new", [b]) if matches!(self.p.cx.k(ret), K::Adt(d, _) if *d == self.p.cx.boxed) => Some(val(st.clone(), b.clone())),
            ("into", [b]) if args.len() == 1 && self.is_box(&args[0].1) => Some(val(st.clone(), b.clone())),
            ("push", [V::Seq(_, n), _]) if list => return grown(self, st, n.plus_int(1)),
            ("push_byte_raw", [V::Seq(_, n), _]) => return grown(self, st, n.plus_int(1)),
            ("push_str", [V::Seq(_, n), V::Seq(_, m)]) => return grown(self, st, n.add(m)),
            ("push", [V::Seq(_, n), _]) if grows => {
                let size = Poly::atom(self.atom());
                st.facts.push(within(&size, (1, 4)));
                return grown(self, st, n.add(&size));
            }
            ("grow", [V::Seq(..), V::Int(n)]) => {
                st.facts.push(F::ge(&Poly::int(MOST), n));
                Some(val(st.clone(), UNIT_V))
            }
            ("clear", [V::Seq(..)]) if grows => {
                self.also(id);
                return grown(self, st, Poly::int(0));
            }
            ("extend", [V::Seq(_, n), V::Seq(_, m)]) if list => {
                self.also(id);
                return grown(self, st, n.add(m));
            }
            ("resize", [V::Seq(..), V::Int(n), _]) if list && self.prove(&st.facts, &F::ge0(n)) => {
                self.also(id);
                return grown(self, st, n.clone());
            }
            // Una copia es igual, salvo que alguien haya escrito su propio `clone`.
            ("to_list" | "to_string" | "clone", [V::Seq(a, n)]) => {
                self.also(id);
                let a = if self.inside || self.custom("clone", ret) { self.atom() } else { *a };
                Some(val(st.clone(), V::Seq(a, n.clone())))
            }
            ("contains", [m, k]) if self.dict(of).is_some() => {
                self.also(id);
                let f = self.has(m, k, &args[1].1);
                Some(val(st.clone(), V::Bool(f)))
            }
            ("at", [m, k]) if self.dict(of).is_some() => {
                // Si la clave no está, se para; buscarla puede llamar a `hash` y `==`.
                let id = self.sister(id, "Map", "contains");
                self.also(id);
                let f = self.has(m, k, &args[1].1);
                self.need(st, f, Why::Bounds, pos);
                let v = self.fresh(ret);
                Some(val(st.clone(), v))
            }
            ("get", [m, k]) if self.dict(of) == Some("Map") => {
                self.also(id);
                let f = self.has(m, k, &args[1].1);
                let (mut yes, mut no) = (st.clone(), st.clone());
                no.facts.push(f.not());
                yes.facts.push(f);
                let t = self.payload(ret);
                let some = self.fresh(t);
                Some(vec![(yes, Fl::Val(V::Make(0, vec![some]))), (no, Fl::Val(V::Make(1, vec![])))])
            }
            ("insert", [_, k, _]) | ("add", [_, k]) if self.dict(of).is_some() => {
                self.also(id);
                let new = self.fresh(of.unwrap());
                let f = self.has(&new, k, &args[1].1);
                st.facts.push(f);
                self.write(st, &args[0].1, new)?;
                let v = self.fresh(ret);
                Some(val(st.clone(), v))
            }
            ("map", [V::Seq(_, n), _]) => {
                self.also(id);
                Some(val(st.clone(), V::Seq(self.atom(), n.clone())))
            }
            ("find", [V::Seq(a, n), V::Seq(_, m)]) if text => {
                let i = Poly::atom(self.atom());
                let mut yes = st.clone();
                yes.facts.extend([F::ge0(&i), F::ge(n, &i.add(m))]);
                let ends = [self.edge(*a, n, &i), self.edge(*a, n, &i.add(m))];
                yes.facts.extend(ends);
                Some(vec![(yes, Fl::Val(V::Make(0, vec![V::Int(i)]))), (st.clone(), Fl::Val(V::Make(1, vec![])))])
            }
            // Al recorrer líneas o palabras, cada una se quita de lo que queda.
            ("next", [V::Make(0, fs)]) if matches!(&d.self_ty, Some(TypeE::Name(_, "Lines" | "Words", _))) => {
                self.also(id);
                let [V::Seq(_, n)] = fs.as_slice() else { return Ok(None) };
                let (part, rest) = (Poly::atom(self.atom()), Poly::atom(self.atom()));
                let mut yes = st.clone();
                yes.facts.extend([F::ge0(&part), F::ge0(&rest), F::lt(&rest, n), F::ge(n, &part.add(&rest))]);
                let (part, rest) = (V::Seq(self.atom(), part), V::Seq(self.atom(), rest));
                self.write(&mut yes, &args[0].1, V::Make(0, vec![rest]))?;
                let new = self.fresh(STR);
                self.write(st, &args[0].1, V::Make(0, vec![new]))?;
                Some(vec![(yes, Fl::Val(V::Make(0, vec![part]))), (st.clone(), Fl::Val(V::Make(1, vec![])))])
            }
            ("next", [V::Make(0, fs)]) if matches!(&d.self_ty, Some(TypeE::Name(_, "Split", _))) => {
                self.also(id);
                let [_, sep, V::Int(n)] = fs.as_slice() else { return Ok(None) };
                let (part, left) = (Poly::atom(self.atom()), Poly::atom(self.atom()));
                let mut yes = st.clone();
                yes.facts.extend([F::ge0(&part), F::ge0(&left), F::ge(n, &part.add(&left).plus_int(1))]);
                let rest = self.fresh(STR);
                self.write(&mut yes, &args[0].1, V::Make(0, vec![rest, sep.clone(), V::Int(left)]))?;
                let part = V::Seq(self.atom(), part);
                Some(vec![(yes, Fl::Val(V::Make(0, vec![part]))), (st.clone(), Fl::Val(V::Make(1, vec![])))])
            }
            ("is_boundary", [V::Seq(a, n), V::Int(i)]) if text => {
                let f = F::all([F::ge0(i), F::ge(n, i), self.edge(*a, n, i)]);
                Some(val(st.clone(), V::Bool(f)))
            }
            ("starts_with" | "ends_with", [V::Seq(a, n), V::Seq(_, m)]) if text => {
                let at = if d.name == "ends_with" { n.sub(m) } else { m.clone() };
                let f = self.unknown();
                let cut = self.edge(*a, n, &at);
                st.facts.push(F::any([f.not(), F::all([F::ge(n, m), cut])]));
                Some(val(st.clone(), V::Bool(f)))
            }
            _ => None,
        })
    }
    fn dict(&self, t: Option<Ty>) -> Option<Name> {
        let K::Adt(d, _) = self.p.cx.k(t?) else { return None };
        // Los de la biblioteca: un programa puede tener su propio tipo `Map`.
        let name = self.p.cx.adts[*d as usize].name;
        ((*d as usize) < self.p.cx.std_adts && matches!(name, "Map" | "Set")).then_some(name)
    }
    /// ¿Ese texto no lleva dentro ningún carácter 0?
    fn no_zero(&mut self, id: u32) -> F {
        let (p, new) = self.number(Key::NoZero(id));
        if let Some(a) = new {
            self.axiom(&[a], within(&p, (0, 1)));
        }
        F::eq0(&p.plus_int(-1))
    }
    /// Lo que lleva dentro un `Option`.
    fn payload(&mut self, t: Ty) -> Ty {
        self.p.cx.fields(t)[0][0]
    }
    /// Otro método del mismo tipo, con los mismos tipos dentro.
    fn sister(&mut self, id: usize, head: &'static str, m: &'static str) -> usize {
        let targs = self.p.cx.insts[id].targs.clone();
        let f = self.p.cx.methods[&(head, m)];
        self.p.cx.inst(f, targs)
    }
    /// ¿Es siempre igual a sí mismo? Los decimales no (NaN), y un `==` propio, quién sabe.
    fn steady(&mut self, t: Ty) -> bool {
        let t = self.strip(t);
        match self.k(t) {
            K::Int(..) | K::Bool | K::Char | K::Str => true,
            K::Slice(a) => self.steady(a),
            K::Tuple(v) => v.into_iter().all(|t| self.steady(t)),
            K::Adt(_, v) if self.is_list(t) => v.into_iter().all(|t| self.steady(t)),
            _ => t == self.p.cx.string_ty(),
        }
    }
    /// ¿Está la clave `k` en el mapa `m`? Lo mismo con el mismo contenido.
    fn has(&mut self, m: &V, k: &V, key: &X) -> F {
        let t = self.t(key);
        if !self.steady(t) {
            return self.unknown();
        }
        fn mark(v: &V) -> Option<u32> {
            match v {
                V::Seq(id, _) | V::Any(id) => Some(*id),
                V::Make(_, v) => v.iter().find_map(mark),
                _ => None,
            }
        }
        let Some(id) = mark(m) else { return self.unknown() };
        let (p, new) = self.number(Key::Has(id, k.clone()));
        if let Some(a) = new {
            self.axiom(&[a], within(&p, (0, 1)));
        }
        F::eq0(&p.plus_int(-1))
    }
    /// Se resume lo que hace, pero también hay que mirar qué podría pararla.
    fn also(&mut self, id: usize) {
        if self.quiet == 0 && self.spec == 0 {
            self.v.calls.insert(id);
        }
    }
    /// Tras reservar `n`, se sabe que cabe. ¿Y que no es negativo?
    fn fits(&mut self, st: &mut St, n: &Poly) -> bool {
        st.facts.push(F::ge(&Poly::int(MOST), n));
        self.prove(&st.facts, &F::ge0(n))
    }
    /// Sin bucles y breve: sale a cuenta seguirla con los valores de cada llamada.
    fn short(&mut self, id: usize, b: &Rc<Body>) -> bool {
        if let Some(s) = self.known.short.get(&id) {
            return *s;
        }
        let (mut n, mut loops) = (0, 0);
        let most = if self.p.cx.fns[self.p.cx.insts[id].fid].is_std { 90 } else { 600 };
        let long = any(&b.root, &mut |x| {
            n += 1;
            loops += matches!(x.k, XK::While(..) | XK::Loop(_) | XK::ForRange { .. } | XK::ForEach { .. }) as usize;
            n > most || loops > most / 600 || matches!(x.k, XK::Foreign(_) | XK::Closure(_))
        }) || loops > 0 && n > 120;
        let mut r = !long && !self.recursive(b, id);
        self.known.short.insert(id, false);
        // Si es larga y nada la para con ningún valor, basta con saber eso. Salvo al recorrer
        // algo: cuánto queda por ver es lo que pone límite a los contadores.
        let d = &self.p.cx.fns[self.p.cx.insts[id].fid];
        if r && n > 40 && d.is_std && d.name != "next" {
            r = !alone(self.p, self.known, id).clean();
        }
        self.known.short.insert(id, r);
        r
    }
    /// Sigue una función de la biblioteca como si estuviera escrita donde se la llama.
    fn within_std(&mut self, id: usize, b: &Rc<Body>, args: &[(Mode, X)], v: Vec<V>, st: St, pos: Pos) -> M<Vec<Out>> {
        let vars = st.vars;
        let base = st.facts.len();
        let mut st = St { vars: b.params.iter().map(|p| p.1).zip(v).collect(), facts: st.facts };
        for r in &b.requires {
            let f = self.formula(b, r, st.vars.clone())?;
            self.need(&mut st, f, Why::Requires, pos);
        }
        let was = (std::mem::replace(&mut self.body, b.clone()), self.at, self.inside);
        self.at.get_or_insert(pos);
        self.inside = self.p.cx.fns[self.p.cx.insts[id].fid].is_std;
        self.nested.push(id);
        self.drops(b);
        let r = self.eval(&b.root, st);
        let std = self.inside;
        self.nested.pop();
        (self.body, self.at, self.inside) = was;
        let mut outs = vec![];
        for (st, fl) in r? {
            let (Fl::Val(r) | Fl::Return(r)) = fl else { continue };
            let mut back = St { vars: vars.clone(), facts: st.facts };
            for ((m, a), (_, l)) in args.iter().zip(&b.params) {
                if *m == Mode::Mut {
                    let v = st.vars.get(l).cloned().ok_or("cambia algo que no sigo")?;
                    let v = if std { self.stir(&v, b.locals[*l as usize].ty) } else { v };
                    self.write(&mut back, a, v)?;
                }
            }
            // Lo que devuelve la biblioteca pudo cambiarlo también por un puntero.
            let r = if std { self.stir(&r, b.ret) } else { r };
            outs.push((back, Fl::Val(r)));
        }
        Ok(self.join(base, outs))
    }
    /// ¿Es siempre el mismo sitio? Una variable o un campo suyo, sin índices que puedan cambiar.
    fn fixed(&mut self, x: &X) -> bool {
        match &x.k {
            XK::Local(_) => true,
            XK::Deref(a) | XK::AddrOf(a) | XK::ToView(a) => self.fixed(a),
            XK::Field(a, _) => !self.is_box(a) && self.fixed(a),
            _ => false,
        }
    }
    /// Una función de la biblioteca que recorre una lista con la función que se le escribe ahí mismo,
    /// si esa función no cambia nada de fuera. Devuelve cuál es.
    fn guided(&mut self, b: &Body, fid: usize, args: &[(Mode, X)]) -> Option<usize> {
        let d = &self.p.cx.fns[fid];
        if !d.is_std || self.inside || self.spec > 0 || self.nested.len() > 3 || !matches!(d.name, "map" | "filter" | "fold" | "count") {
            return None;
        }
        let XK::Closure(c) = args.last()?.1.k else { return None };
        let t = self.t(&args[0].1);
        let t = self.strip(t);
        let f = &b.closures[c];
        let mut out = BTreeSet::new();
        assigned(b, &f.body, &mut out);
        ((self.is_list(t) || matches!(self.k(t), K::Slice(_))) && f.params.iter().all(|p| p.0 != Mode::Mut) && !out.iter().any(|l| f.captures.contains(l))).then_some(c)
    }
    /// La sigue por dentro, como si estuviera escrita aquí.
    fn through(&mut self, id: usize, c: usize, mut v: Vec<V>, st: St, pos: Pos) -> M<Vec<Out>> {
        let callee = body_of(self.p, id).ok_or("llama a algo que no sigo")?;
        self.also(id);
        let (vars, base) = (st.vars, st.facts.len());
        self.frames.push(Frame { callee: callee.clone(), param: callee.params[v.len()].1, body: self.body.clone(), closure: c, vars: vars.clone(), at: self.at });
        v.push(V::Any(self.atom()));
        let outer = vars.range(..OUTER).map(|(l, v)| (l + OUTER, v.clone()));
        let inner = St { vars: callee.params.iter().map(|p| p.1).zip(v).chain(outer).collect(), facts: st.facts };
        let was = (std::mem::replace(&mut self.body, callee.clone()), self.at);
        self.at.get_or_insert(pos);
        self.nested.push(id);
        // Lo que la pudiera parar a ella se mira aparte; aquí, solo lo que haga la función que recibe.
        self.quiet += 1;
        let r = self.eval(&callee.root, inner);
        self.quiet -= 1;
        self.nested.pop();
        (self.body, self.at) = was;
        self.frames.pop();
        let mut outs = vec![];
        for (st, fl) in r? {
            let (Fl::Val(r) | Fl::Return(r)) = fl else { continue };
            outs.push((St { vars: vars.clone(), facts: st.facts }, Fl::Val(r)));
        }
        Ok(self.join(base, outs))
    }
    /// La llamada a la función recibida: se ejecuta con las variables de donde está escrita.
    fn enter(&mut self, f: &Frame, v: Vec<V>, st: St) -> M<Vec<Out>> {
        let c = &f.body.closures[f.closure];
        let base = st.facts.len();
        let mut inner = St { vars: f.vars.clone(), facts: st.facts };
        c.params.iter().zip(v).for_each(|(p, v)| drop(inner.vars.insert(p.1, v)));
        let was = (std::mem::replace(&mut self.body, f.body.clone()), std::mem::replace(&mut self.at, f.at));
        let frame = self.frames.pop();
        self.quiet -= 1;
        let r = self.eval(&c.body, inner);
        self.quiet += 1;
        self.frames.extend(frame);
        (self.body, self.at) = was;
        let mut outs = vec![];
        for (s, fl) in r? {
            let (Fl::Val(r) | Fl::Return(r)) = fl else { continue };
            outs.push((St { vars: st.vars.clone(), facts: s.facts }, Fl::Val(r)));
        }
        Ok(self.join(base, outs))
    }
    /// Lo mismo, pero sin saber ya qué hay dentro de las listas: pudo cambiar por un puntero.
    fn stir(&mut self, v: &V, t: Ty) -> V {
        let t = self.strip(t);
        if t == STR {
            return v.clone();
        }
        match (v, self.k(t)) {
            (V::Seq(_, n), _) => V::Seq(self.atom(), n.clone()),
            (V::Any(_), _) => V::Any(self.atom()),
            (V::Make(k, fs), K::Tuple(_) | K::Adt(..)) => {
                let ts = self.p.cx.fields(t).get(*k as usize).cloned().unwrap_or_default();
                if ts.len() != fs.len() {
                    return self.fresh(t);
                }
                V::Make(*k, fs.iter().zip(ts).map(|(f, t)| self.stir(f, t)).collect())
            }
            (v, _) => v.clone(),
        }
    }

    // ---- llamadas ----
    /// Solo hace cuentas con números y da siempre lo mismo para las mismas entradas.
    fn is_pure(&mut self, id: usize) -> bool {
        if let Some(b) = self.known.pure_.get(&id) {
            return *b;
        }
        let (mut seen, mut todo, mut ok) = (BTreeSet::from([id]), vec![id], true);
        while let (Some(i), true) = (todo.pop(), ok) {
            let Some(b) = body_of(self.p, i) else {
                ok = false;
                break;
            };
            let small = |s: &Self, t: Ty| t == BOOL || limits(s.p.cx.k(t)).is_some();
            ok = small(self, b.ret) && b.params.iter().all(|(m, l)| *m != Mode::Mut && small(self, b.locals[*l as usize].ty));
            let mut calls = vec![];
            ok = ok
                && !any(&b.root, &mut |x| match &x.k {
                    XK::Call { fid, targs, .. } => {
                        calls.push((*fid, targs.clone()));
                        false
                    }
                    XK::Print { .. } | XK::Foreign(_) | XK::CallLocal(..) | XK::Closure(_) | XK::Intrin(..) | XK::ForEach { .. } | XK::Fmt(_) | XK::Index(..) | XK::Float(_) => true,
                    _ => false,
                });
            for (fid, targs) in calls {
                let c = self.p.callee(&b, fid, &targs);
                if seen.insert(c) {
                    todo.push(c);
                }
            }
        }
        self.known.pure_.insert(id, ok);
        ok
    }
    /// Termina siempre, así que se puede usar su definición como una igualdad.
    fn is_total(&mut self, id: usize) -> bool {
        if let Some(b) = self.total.get(&id) {
            return *b;
        }
        self.total.insert(id, false);
        if !self.is_pure(id) {
            return false;
        }
        let Some(b) = body_of(self.p, id) else { return false };
        let mut calls = vec![];
        if any(&b.root, &mut |x| {
            if let XK::Call { fid, targs, .. } = &x.k {
                calls.push((*fid, targs.clone()));
            }
            matches!(x.k, XK::While(..) | XK::Loop(_) | XK::ForRange { .. })
        }) {
            return false;
        }
        let mut again = false;
        for (fid, targs) in calls {
            let c = self.p.callee(&b, fid, &targs);
            again |= c == id;
            if c != id && !self.is_total(c) {
                return false;
            }
        }
        let ok = !again || {
            // Algún parámetro tiene que acercarse a cero en cada llamada a sí misma.
            let params: Vec<V> = b
                .params
                .iter()
                .map(|(_, l)| if b.locals[*l as usize].ty == BOOL { self.fresh(BOOL) } else { V::Int(Poly::atom(self.atom())) })
                .collect();
            let m = Measure { id, alive: vec![true; params.len()], params: params.clone() };
            let was = self.measure.replace(m);
            self.depth += 1;
            let r = self.define(id, &b, params);
            self.depth -= 1;
            let m = std::mem::replace(&mut self.measure, was).unwrap();
            r.is_ok() && m.alive.contains(&true)
        };
        self.total.insert(id, ok);
        ok
    }
    /// Los caminos de una función sin bucles: condiciones de cada uno y lo que devuelve.
    fn define(&mut self, id: usize, b: &Rc<Body>, args: Vec<V>) -> M<Vec<(Vec<F>, Option<V>)>> {
        let _ = id;
        let mut st = St::default();
        for ((_, l), v) in b.params.iter().zip(args) {
            st.vars.insert(*l, v);
        }
        for r in &b.requires {
            let f = self.formula(b, r, st.vars.clone())?;
            st.facts.push(f);
        }
        // Lo que vale una función no depende de quién pregunte.
        let was = (std::mem::replace(&mut self.body, b.clone()), std::mem::replace(&mut self.defined, false));
        self.spec += 1;
        let r = self.eval(&b.root, st);
        self.spec -= 1;
        (self.body, self.defined) = was;
        Ok(r?
            .into_iter()
            .map(|(st, f)| {
                let v = match f {
                    Fl::Val(v) | Fl::Return(v) => Some(v),
                    _ => None,
                };
                (st.facts, v)
            })
            .collect())
    }
    /// El valor de una función pura aplicada a unos valores.
    fn app(&mut self, id: usize, args: Vec<V>) -> V {
        let b = body_of(self.p, id).unwrap();
        let v = self.memo(Key::App(id, args.clone()), |s| {
            let a = s.atom();
            let p = Poly::atom(a);
            if b.ret == BOOL {
                s.axiom(&[a], within(&p, (0, 1)));
                V::Bool(F::eq0(&p.plus_int(-1)))
            } else {
                V::Int(p)
            }
        });
        let mut s = BTreeSet::new();
        match &v {
            V::Int(p) => p.atoms(&mut s),
            V::Bool(f) => f.atoms(&mut s),
            _ => {}
        }
        let a = *s.first().unwrap();
        if self.depth < 2 && !self.opened.contains(&a) && self.is_total(id) && (self.depth == 0 || !self.recursive(&b, id)) {
            self.opened.insert(a);
            self.depth += 1;
            let r = self.define(id, &b, args.clone());
            self.depth -= 1;
            let mut vars = BTreeMap::new();
            for ((_, l), v) in b.params.iter().zip(&args) {
                vars.insert(*l, v.clone());
            }
            let reqs: M<Vec<F>> = b.requires.iter().map(|r| self.formula(&b, r, vars.clone())).collect();
            // Si algún camino acaba en panic no aparece: entonces no se usa la definición.
            let stops = any(&b.root, &mut |x| matches!(x.k, XK::Panic(_)));
            if let (Ok(ways), Ok(reqs), false) = (r, reqs, stops) {
                let f = F::any(ways.into_iter().map(|(mut fs, r)| {
                    match (&v, r) {
                        (V::Int(p), Some(V::Int(r))) => fs.push(F::eq(p, &r)),
                        (V::Bool(p), Some(V::Bool(r))) => fs.push(F::any([F::all([p.clone(), r.clone()]), F::all([p.not(), r.not()])])),
                        _ => {}
                    }
                    F::all(fs)
                }));
                self.axiom(&[a], F::any([F::all(reqs).not(), f]));
            }
        }
        v
    }
    fn recursive(&mut self, b: &Rc<Body>, id: usize) -> bool {
        let mut calls = vec![];
        any(&b.root, &mut |x| {
            if let XK::Call { fid, targs, .. } = &x.k {
                calls.push((*fid, targs.clone()));
            }
            false
        });
        calls.into_iter().any(|(f, t)| self.p.callee(b, f, &t) == id)
    }
    fn call(&mut self, id: usize, args: &[(Mode, X)], v: Vec<V>, ret: Ty, st: St, pos: Pos) -> M<Vec<Out>> {
        // `f(mut l[i], { i += 1; i })`: al volver, `i` ya no es la posición que se prestó.
        let b = self.body.clone();
        let mut touched = BTreeSet::new();
        if args.iter().any(|a| a.0 == Mode::Mut) {
            args.iter().for_each(|a| assigned(&b, &a.1, &mut touched));
        }
        let blind = !touched.is_empty();
        self.blind += blind as u32;
        let d = self.p.cx.fns[self.p.cx.insts[id].fid].clone();
        let before = (d.is_std && d.self_ty.is_some() && !self.inside).then(|| v.clone());
        let mut r = self.call_(&d, id, args, v, ret, st, pos);
        if let (Some(v), Ok(outs)) = (before, &mut r) {
            for (st, fl) in outs {
                if let Fl::Val(r) = fl {
                    self.refine(&d, args, &v, st, r)?;
                }
            }
        }
        self.blind -= blind as u32;
        r
    }
    #[allow(clippy::too_many_arguments)]
    fn call_(&mut self, d: &crate::parser::FnDecl, id: usize, args: &[(Mode, X)], v: Vec<V>, ret: Ty, mut st: St, pos: Pos) -> M<Vec<Out>> {
        if d.is_std {
            if let Some(o) = self.library(d, id, args, &v, ret, &mut st, pos)? {
                return Ok(o);
            }
        }
        let Some(b) = body_of(self.p, id) else {
            if !d.is_std {
                return Err("llama a una función externa");
            }
            if d.name == "rt_exit" {
                return Ok(vec![]);
            }
            for (m, a) in args {
                if *m == Mode::Mut {
                    let t = self.t(a);
                    let new = self.fresh(t);
                    self.write(&mut st, a, new)?;
                }
            }
            let v = self.fresh(ret);
            if let (V::Int(p), "rt_threads") = (&v, d.name) {
                st.facts.push(within(p, (1, 256)));
            }
            return Ok(val(st, v));
        };
        let short = d.is_std && self.spec == 0 && self.nested.len() < 7 && !self.nested.contains(&id) && self.short(id, &b);
        if short {
            if !self.is_pure(id) {
                return self.within_std(id, &b, args, v, st, pos);
            }
            // Da un número: basta saber qué la pararía; lo que vale sale de su definición.
            if self.quiet == 0 {
                self.within_std(id, &b, args, v.clone(), st.clone(), pos)?;
            }
        }
        // De una función corta del programa se aprovecha lo que hace; si algo la para se dice
        // en ella, y aquí solo se comprueba lo que pide.
        if !d.is_std && self.spec == 0 && self.nested.len() < 4 && b.ensures.is_empty() && !self.nested.contains(&id) && !self.is_pure(id) && self.short(id, &b) {
            self.also(id);
            let mut st2 = st.clone();
            let mut vars = BTreeMap::new();
            b.params.iter().zip(&v).for_each(|(p, v)| drop(vars.insert(p.1, v.clone())));
            for r in &b.requires {
                let f = self.formula(&b, r, vars.clone())?;
                self.need(&mut st2, f, Why::Requires, pos);
            }
            // Una con un bucle cuesta más de seguir: se le da solo una parte de lo que queda, y si no
            // le basta se devuelve.
            let loops = any(&b.root, &mut |x| matches!(x.k, XK::While(..) | XK::Loop(_) | XK::ForRange { .. } | XK::ForEach { .. }));
            let was = self.steps;
            if loops {
                self.steps /= 12;
                self.loopy = true;
            }
            let given = self.steps;
            self.quiet += 1;
            let o = if loops && !self.follow { Err("no se sigue") } else { self.within_std(id, &b, args, v.clone(), st2, pos) };
            self.quiet -= 1;
            if loops {
                self.steps = if o.is_ok() { was - (given - self.steps) } else { was };
            }
            if let Ok(o) = o {
                if o.len() < 5 {
                    return Ok(o);
                }
            }
        }
        let mut vars: BTreeMap<u32, V> = b.params.iter().map(|p| p.1).zip(v.iter().cloned()).collect();
        // En un contrato, una función que responde sí o no es lo que dice su cuerpo.
        if self.spec > 0 && !d.is_std && b.requires.is_empty() && self.strip(ret) == BOOL && self.nested.len() < 5 && !self.nested.contains(&id) && !args.iter().any(|a| a.0 == Mode::Mut) && self.short(id, &b) {
            self.nested.push(id);
            let inside = std::mem::replace(&mut self.inside, false);
            let f = self.formula(&b, &b.root, vars.clone());
            let fine = if self.defined { self.contract(&b, &b.root, vars.clone(), false) } else { Ok(F::True) };
            self.inside = inside;
            self.nested.pop();
            if let (Ok(f), Ok(fine)) = (f, fine) {
                if self.defined {
                    st.facts.push(fine);
                }
                return Ok(val(st, V::Bool(f)));
            }
        }
        let mut reqs = vec![];
        for r in &b.requires {
            reqs.push(self.formula(&b, r, vars.clone())?);
        }
        let reqs = F::all(reqs);
        if self.measure.as_ref().is_some_and(|m| m.id == id) {
            let old = self.measure.as_ref().unwrap().params.clone();
            let fine = self.prove(&st.facts, &reqs);
            for (i, (p, a)) in old.iter().zip(&v).enumerate() {
                let less = match (p, a) {
                    (V::Int(p), V::Int(a)) if fine => {
                        let (p2, a2) = (p.scale(Q::ONE.neg()), a.scale(Q::ONE.neg()));
                        F::any([F::all([F::lt(a, p), F::lt(&a2, p)]), F::all([F::lt(a, &p2), F::lt(&a2, &p2)])])
                    }
                    _ => F::False,
                };
                if !self.prove(&st.facts, &less) {
                    self.measure.as_mut().unwrap().alive[i] = false;
                }
            }
        }
        self.need(&mut st, reqs, Why::Requires, pos);
        vars = self.olds(&b, vars);
        if d.c.is_some() {
            // Un texto con un 0 dentro no puede cruzar a C.
            for (v, (_, l)) in v.iter().zip(&b.params) {
                if let (V::Seq(id, _), K::Str) = (v, self.k(b.locals[*l as usize].ty)) {
                    let f = self.no_zero(*id);
                    self.need(&mut st, f, Why::Panic, pos);
                }
            }
        }
        if self.spec == 0 && self.quiet == 0 && !short {
            self.v.calls.insert(id);
        }
        let r = if self.is_pure(id) {
            let r = self.app(id, v);
            if let (V::Int(p), Some(l), 0) = (&r, limits(self.p.cx.k(b.ret)), self.spec) {
                st.facts.push(within(p, l));
            }
            r
        } else {
            if self.spec > 0 && args.iter().any(|a| a.0 == Mode::Mut) {
                return Err("un contrato cambia algo");
            }
            for ((m, a), (_, l)) in args.iter().zip(&b.params) {
                if *m != Mode::Mut {
                    continue;
                }
                let t = b.locals[*l as usize].ty;
                let new = match (self.k(t), vars.get(l)) {
                    // Un trozo prestado no puede cambiar de longitud.
                    (K::Slice(_), Some(V::Seq(_, n))) => V::Seq(self.atom(), n.clone()),
                    _ => self.fresh(t),
                };
                vars.insert(*l, new.clone());
                self.write(&mut st, a, new)?;
            }
            self.fresh(ret)
        };
        if let Some(res) = b.result {
            vars.insert(res, r.clone());
            for e in &b.ensures {
                // Si no se entiende, simplemente no se usa.
                if let Ok(f) = self.formula(&b, e, vars.clone()) {
                    if self.spec == 0 {
                        st.facts.push(f);
                    }
                }
            }
        }
        Ok(val(st, r))
    }

    // ---- bucles ----
    /// Copia de `v` con todo desconocido. Apunta en `leaf` las letras nuevas.
    fn blur(&mut self, v: &V, t: Ty, name: &str, leaf: &mut Vec<(u32, String, Poly)>) -> V {
        let t = self.strip(t);
        let one = |p: &Poly| p.0.keys().next().map_or(0, |m| m[0]);
        match (v, self.k(t)) {
            (V::Make(_, fs), K::Tuple(ts)) => V::Make(0, fs.iter().zip(ts).enumerate().map(|(i, (f, t))| self.blur(f, t, &format!("{name}.{i}"), leaf)).collect()),
            (V::Make(_, fs), K::Adt(d, _)) if !self.p.cx.adts[d as usize].is_enum => {
                let ts = self.p.cx.fields(t)[0].clone();
                let names: Vec<Name> = self.p.cx.adts[d as usize].variants[0].1.iter().map(|f| f.0).collect();
                V::Make(0, fs.iter().zip(ts).zip(names).map(|((f, t), n)| self.blur(f, t, &format!("{name}.{n}"), leaf)).collect())
            }
            _ => {
                let new = self.fresh(t);
                match (v, &new) {
                    (V::Int(e), V::Int(p)) => leaf.push((one(p), name.to_string(), e.clone())),
                    (V::Seq(_, e), V::Seq(_, p)) => leaf.push((one(p), format!("{name}.len()"), e.clone())),
                    _ => {}
                }
                new
            }
        }
    }
    /// Los números de `v` en el mismo orden en que `blur` los apuntó.
    fn numbers(&mut self, like: &V, v: Option<&V>, out: &mut Vec<Option<Poly>>) {
        match (like, v) {
            (V::Make(_, a), Some(V::Make(_, b))) if a.len() == b.len() => a.iter().zip(b).for_each(|(a, b)| self.numbers(a, Some(b), out)),
            (V::Make(_, a), _) => a.iter().for_each(|a| self.numbers(a, None, out)),
            (V::Int(_), Some(V::Int(p))) | (V::Seq(..), Some(V::Seq(_, p))) => out.push(Some(p.clone())),
            (V::Int(_) | V::Seq(..), _) => out.push(None),
            _ => {}
        }
    }
    /// Una vuelta. Devuelve los estados al acabarla, las salidas a mitad y los estados en
    /// que la condición ya no se cumple.
    fn turn(&mut self, l: &Lp, mut st: St, k: &Poly) -> M<(Vec<St>, Vec<Out>, Vec<St>)> {
        let mut done = vec![];
        let outs = match l {
            Lp::Loop(b) => self.eval(b, st)?,
            Lp::While(c, b) => {
                let o = self.eval(c, st)?;
                self.then(o, |s, st, v| {
                    let V::Bool(f) = v else { return Err("usa una condición que no sigo") };
                    done.extend(s.assume(&st, &f.not()));
                    match s.assume(&st, &f) {
                        Some(st) => s.eval(b, st),
                        None => Ok(vec![]),
                    }
                })?
            }
            Lp::Range(v, lo, hi, b) => {
                let i = lo.add(k);
                st.facts.push(F::lt(&i, hi));
                st.vars.insert(*v, V::Int(i));
                self.eval(b, st)?
            }
            Lp::Each(e, _, n, t, _, _, b, Some(place)) => {
                // Como leer `l[k]`, cambiarlo y volver a escribirlo: mientras dura el bucle nadie más
                // toca la lista.
                st.facts.push(F::lt(k, n));
                let V::Seq(id, len) = self.peek(place, &st)? else { return Err("recorre algo que no sigo") };
                let v = self.element(id, &len, k, *t, false);
                st.vars.insert(*e, v);
                let mut outs = self.eval(b, st)?;
                for (st, _) in &mut outs {
                    let v = st.vars.get(e).cloned().ok_or("cambia algo que no sigo")?;
                    let new = self.made(Def::Store { old: id, at: k.clone(), v }, len.clone());
                    self.write(st, place, new)?;
                }
                outs
            }
            Lp::Each(e, id, n, t, change, text, b, None) => {
                st.facts.push(F::lt(k, n));
                if *change || self.inside && !text {
                    let v = self.fresh(*t);
                    st.vars.insert(*e, v);
                } else {
                    let v = self.element(*id, n, k, *t, *text);
                    self.bind(&mut st, vec![(*e, v)])?;
                }
                self.eval(b, st)?
            }
        };
        let (mut next, mut exits) = (vec![], vec![]);
        for (st, f) in outs {
            match f {
                Fl::Val(_) | Fl::Continue => next.push(st),
                Fl::Break => exits.push((st, Fl::Val(UNIT_V))),
                f => exits.push((st, f)),
            }
        }
        Ok((next, exits, done))
    }
    /// Lo que dice la candidata cuando las variables valen `vars` y cada letra del bucle lo que
    /// diga `sub`. None: ahí no se puede decir. `ka` es la primera letra del bucle.
    fn hold(&mut self, c: &Cand, ka: u32, sub: &Sub, vars: &BTreeMap<u32, V>) -> Option<F> {
        Some(match c {
            Cand::Rel(f) => self.carry_all(f, ka, sub)?,
            Cand::Edge { text, at } => {
                let Some(V::Seq(id, n)) = text.get(vars).cloned() else { return None };
                let at = self.carry(at, ka, sub)?;
                self.edge(id, &n, &at)
            }
            Cand::App { a, b, c, id, args } => {
                let args = args.iter().map(|p| Some(V::Int(self.carry(p, ka, sub)?))).collect::<Option<_>>()?;
                let V::Int(p) = self.app(*id, args) else { return None };
                let (a, b, c) = (self.carry(a, ka, sub)?, self.carry(b, ka, sub)?, self.carry(c, ka, sub)?);
                F::eq(&a.mul(&p).add(&b), &c)
            }
            Cand::All(g) => self.guess(g, &mut |s, p| s.carry(p, ka, sub), vars)?,
        })
    }
    /// `p` con el valor nuevo de cada letra, también dentro de las cuentas: si cambia m, cambia
    /// n / m. None si alguna no se puede seguir.
    fn carry(&mut self, p: &Poly, ka: u32, sub: &Sub) -> Option<Poly> {
        let Sub::To(to, same) = sub else { return Some(p.clone()) };
        let mut s = BTreeSet::new();
        p.atoms(&mut s);
        let mut new: BTreeMap<u32, Poly> = BTreeMap::new();
        for a in s.into_iter().filter(|a| *a >= ka) {
            if let Some(v) = to(a) {
                new.insert(a, v);
                continue;
            }
            let Some(k) = self.born.get(&a).cloned() else {
                // Una letra suelta: al salir del bucle, lo que cambia vale lo mismo que en la última vuelta.
                if *same { continue } else { return None };
            };
            let v = match k {
                Key::Quot(x, y) => {
                    let (x, y) = (self.carry(&x, ka, sub)?, self.carry(&y, ka, sub)?);
                    self.divide(&x, &y).0
                }
                Key::Rem(x, y) => {
                    let (x, y) = (self.carry(&x, ka, sub)?, self.carry(&y, ka, sub)?);
                    self.divide(&x, &y).1
                }
                Key::Op("floor", x, n, 0) => {
                    let x = self.carry(&x, ka, sub)?;
                    self.floor(&x, n.as_int()?).0
                }
                Key::App(id, args) => {
                    let args = args.iter().map(|v| if let V::Int(p) = v { Some(V::Int(self.carry(p, ka, sub)?)) } else { None }).collect::<Option<_>>()?;
                    int(&self.app(id, args)).ok()?
                }
                // De una lista que no cambia en el bucle.
                Key::Elem(id, at) if id < ka => {
                    let at = self.carry(&at, ka, sub)?;
                    let t = *self.types.get(&id)?;
                    int(&self.read(id, &at, t)).ok()?
                }
                _ => return None,
            };
            new.insert(a, v);
        }
        Some(p.subst(&|a| new.get(&a).cloned()))
    }
    fn carry_all(&mut self, f: &F, ka: u32, sub: &Sub) -> Option<F> {
        Some(match f {
            F::Ge(p) => F::ge0(&self.carry(p, ka, sub)?),
            F::Eq(p) => F::eq0(&self.carry(p, ka, sub)?),
            F::And(v) => F::all(v.iter().map(|f| self.carry_all(f, ka, sub)).collect::<Option<Vec<_>>>()?),
            F::Or(v) => F::any(v.iter().map(|f| self.carry_all(f, ka, sub)).collect::<Option<Vec<_>>>()?),
            f => f.clone(),
        })
    }
    fn repeat(&mut self, l: Lp, body: &X, cond: Option<&X>, st: St) -> M<Vec<Out>> {
        if self.spec > 0 {
            return Err("un contrato tiene un bucle");
        }
        let b = self.body.clone();
        let mut touched = BTreeSet::new();
        assigned(&b, body, &mut touched);
        cond.iter().for_each(|c| assigned(&b, c, &mut touched));
        if let Lp::Each(.., Some(place)) = &l {
            roots(place, &mut touched);
        }
        touched.retain(|l| st.vars.contains_key(l));

        // Una vuelta cualquiera: la número k, con lo que cambia desconocido.
        let ka = self.atom();
        let k = Poly::atom(ka);
        self.axiom(&[ka], within(&k, (0, 1 << 64)));
        let mut mid = st.clone();
        let mut leaf = vec![];
        let mut shapes = vec![];
        for v in &touched {
            let loc = &b.locals[*v as usize];
            let new = self.blur(&st.vars[v], loc.ty, loc.name, &mut leaf);
            shapes.push((*v, new.clone()));
            mid.vars.insert(*v, new);
        }
        self.quiet += 1;
        let r = self.study(&l, body, cond, &st, &mut mid, ka, &leaf, &shapes);
        self.quiet -= 1;
        let (formulas, solved, keep) = r?;
        if self.quiet == 0 {
            for (name, p) in formulas {
                let show = match &l {
                    Lp::Range(v, lo, ..) => {
                        let i = self.atom();
                        self.names.insert(i, b.locals[*v as usize].name.to_string());
                        self.show(&p.subst(&|a| (a == ka).then(|| Poly::atom(i).sub(lo))))
                    }
                    _ => {
                        self.names.insert(ka, "k".into());
                        self.show(&p)
                    }
                };
                self.v.found.push(format!("{name} = {show}"));
            }
        }
        let (_, mut outs, done) = self.turn(&l, mid.clone(), &k)?;
        outs.extend(done.into_iter().map(|st| (st, Fl::Val(UNIT_V))));
        // Un `for` acaba tras un número de vueltas conocido.
        let n = match &l {
            Lp::Range(_, lo, hi, _) => hi.sub(lo),
            Lp::Each(_, _, n, ..) => n.clone(),
            _ => return Ok(outs),
        };
        if let Some(st) = self.assume(&st, &F::ge(&Poly::int(0), &n)) {
            outs.extend(val(st, UNIT_V));
        }
        // Lo que se cumple en toda vuelta, escrito directamente para la última.
        let last = |a: u32| (a == ka).then(|| n.clone());
        mid.facts = st.facts;
        mid.facts.extend(solved.iter().map(|(a, p)| F::eq(&Poly::atom(*a), &p.subst(&last))));
        for c in &keep {
            let f = self.hold(c, ka, &Sub::To(&last, true), &mid.vars);
            mid.facts.extend(f);
        }
        // Con una fórmula entera, la variable vale eso: así un bucle de fuera puede seguirla.
        let whole = |a: u32| solved.get(&a).map(|p| p.subst(&last)).filter(|p| p.0.values().all(|c| c.d == 1));
        for (v, _) in &shapes {
            let new = mid.vars[v].subst(&whole);
            mid.vars.insert(*v, new);
        }
        if let Some(st) = self.assume(&mid, &F::lt(&Poly::int(0), &n)) {
            outs.extend(val(st, UNIT_V));
        }
        Ok(outs)
    }
    /// Averigua qué se cumple en toda vuelta y lo añade a `mid`.
    #[allow(clippy::too_many_arguments)]
    fn study(&mut self, l: &Lp, body: &X, cond: Option<&X>, st: &St, mid: &mut St, ka: u32, leaf: &[(u32, String, Poly)], shapes: &[(u32, V)]) -> M<Study> {
        let k = Poly::atom(ka);
        let mark = self.atoms;
        let after = |s: &mut Self, next: &[St]| -> Vec<Vec<Option<Poly>>> {
            next.iter()
                .map(|st| {
                    let mut out = vec![];
                    shapes.iter().for_each(|(v, like)| s.numbers(like, st.vars.get(v), &mut out));
                    out
                })
                .collect()
        };
        // 1. Lo que crece según un polinomio tiene una fórmula exacta.
        let (next, ..) = self.turn(l, mid.clone(), &k)?;
        // Lo que tras una vuelta cualquiera sigue siendo lo mismo no ha cambiado nunca.
        for (v, like) in shapes {
            let ends: Vec<&V> = next.iter().filter_map(|st| st.vars.get(v)).collect();
            if ends.len() == next.len() {
                let new = settle(like, &st.vars[v], &ends);
                mid.vars.insert(*v, new);
            }
        }
        let ends = after(self, &next);
        let mut there = BTreeSet::new();
        shapes.iter().for_each(|(v, _)| letters(&mid.vars[v], &mut there));
        let mut solved: BTreeMap<u32, Poly> = BTreeMap::new();
        loop {
            let size = solved.len();
            for (j, (a, _, entry)) in leaf.iter().enumerate() {
                if solved.contains_key(a) || ends.is_empty() {
                    continue;
                }
                let step = |e: &Vec<Option<Poly>>| Some(e[j].as_ref()?.sub(&Poly::atom(*a)).subst(&|x| solved.get(&x).cloned()));
                let Some(d) = step(&ends[0]) else { continue };
                if ends[1..].iter().any(|e| step(e).as_ref() != Some(&d)) {
                    continue;
                }
                let mut s = BTreeSet::new();
                d.atoms(&mut s);
                let stable = |x: &u32| *x == ka || *x <= mark && !leaf.iter().any(|l| l.0 == *x);
                if s.iter().all(stable) {
                    if let Some(total) = add_up(&d, ka) {
                        solved.insert(*a, entry.add(&total));
                    }
                }
            }
            if solved.len() == size {
                break;
            }
        }
        for (a, p) in &solved {
            mid.facts.push(F::eq(&Poly::atom(*a), p));
        }

        // 2. Relaciones que quizá se conserven: se prueban todas y quedan las que aguantan.
        let mut cands = vec![];
        let mut bounds: Vec<Poly> = vec![Poly::int(0)];
        for (v, x) in &st.vars {
            if !shapes.iter().any(|s| s.0 == *v) {
                if let V::Int(p) | V::Seq(_, p) = x {
                    if !bounds.contains(p) && bounds.len() < 8 {
                        bounds.push(p.clone());
                    }
                }
            }
        }
        let counted = matches!(l, Lp::Range(..) | Lp::Each(..));
        let all = leaf;
        let live: Vec<(u32, String, Poly)> = leaf.iter().filter(|l| there.contains(&l.0)).cloned().collect();
        let leaf = &live[..];
        for (a, _, entry) in leaf.iter().filter(|l| !counted || !solved.contains_key(&l.0)) {
            let p = Poly::atom(*a);
            cands.extend([F::ge(&p, entry), F::ge(entry, &p), F::ge(&entry.add(&k), &p)].map(Cand::Rel));
            for t in &bounds {
                cands.extend([F::ge(&p, t), F::lt(t, &p), F::ge(t, &p), F::lt(&p, t)].map(Cand::Rel));
            }
            for (o, ..) in leaf {
                if o != a {
                    cands.extend([F::ge(&p, &Poly::atom(*o)), F::ge(&Poly::atom(*o), &p)].map(Cand::Rel));
                }
            }
        }
        // Un contador que sube mientras algo se acorta: la suma no crece.
        let sizes: Vec<&(u32, String, Poly)> = leaf.iter().filter(|l| l.1.ends_with(".len()") || l.1.ends_with(".left")).collect();
        for (a, name, entry) in leaf {
            for (o, _, size) in sizes.iter().filter(|_| !name.ends_with(".len()") && !name.ends_with(".left")) {
                cands.push(Cand::Rel(F::ge(&entry.add(size), &Poly::atom(*a).add(&Poly::atom(*o)))));
            }
        }
        // Si en cada vuelta sube como mucho c, tras k vueltas ha subido como mucho c·k.
        for (j, (a, _, entry)) in all.iter().enumerate().filter(|(_, l)| there.contains(&l.0) && !solved.contains_key(&l.0)) {
            let mut range: Option<(Q, Q)> = None;
            for (st, e) in next.iter().zip(&ends) {
                let Some(d) = e[j].as_ref().map(|e| e.sub(&Poly::atom(*a))) else { range = None; break };
                let mut facts = st.facts.clone();
                facts.extend(self.about(&st.facts, &d));
                let (Some(l), Some(h)) = exact(|| self.span(&facts, &d, false)).unwrap_or((None, None)) else { range = None; break };
                range = Some(range.map_or((l, h), |(x, y)| (if l.add(x.neg()).n < 0 { l } else { x }, if h.add(y.neg()).n > 0 { h } else { y })));
            }
            if let Some((l, h)) = range.filter(|r| r.0.n.abs() < 1 << 40 && r.1.n.abs() < 1 << 40) {
                let p = Poly::atom(*a);
                cands.push(Cand::Rel(F::ge(&entry.add(&k.scale(h)), &p)));
                cands.push(Cand::Rel(F::ge(&p, &entry.add(&k.scale(l)))));
            }
        }
        // Lo que suman varios contadores: si en cada camino suben tanto como otro, siguen igual.
        let steps: Vec<(u32, &Poly, Vec<Q>)> = all
            .iter()
            .enumerate()
            .filter(|(_, l)| there.contains(&l.0))
            .filter_map(|(j, (a, _, entry))| Some((*a, entry, ends.iter().map(|e| e[j].as_ref()?.sub(&Poly::atom(*a)).constant()).collect::<Option<_>>()?)))
            .take(8)
            .collect();
        for c in exact(|| balance(&steps.iter().map(|s| s.2.clone()).collect::<Vec<_>>(), ends.len())).unwrap_or_default() {
            let sum = c.iter().zip(&steps).fold(Poly::default(), |s, (c, (a, entry, _))| s.plus(&Poly::atom(*a).sub(entry), *c));
            cands.push(Cand::Rel(F::eq0(&sum)));
        }
        // En un texto, el sitio por donde se va suele ser el principio de una letra.
        if self.slices {
            let mut texts = vec![];
            for (v, x) in mid.vars.range(..OUTER) {
                let t = self.body.locals[*v as usize].ty;
                self.texts(x, t, &mut Place(*v, vec![]), &mut texts);
            }
            for text in texts.into_iter().take(3) {
                for (a, ..) in leaf.iter().filter(|l| !l.1.ends_with(".len()")).take(6) {
                    cands.push(Cand::Edge { text: text.clone(), at: Poly::atom(*a) });
                }
            }
        }
        // La condición, relajada en uno: cierta también al salir.
        let mut todo: Vec<&X> = cond.into_iter().collect();
        while let Some(c) = todo.pop() {
            match &c.k {
                XK::And(a, b) => todo.extend([&**a, b]),
                XK::Cmp(op, a, b) => {
                    if let (Ok(V::Int(a)), Ok(V::Int(b))) = (self.peek(a, mid), self.peek(b, mid)) {
                        let (up, down) = (F::ge(&b, &a), F::ge(&a, &b));
                        match *op {
                            "<" => cands.push(Cand::Rel(up)),
                            ">" => cands.push(Cand::Rel(down)),
                            "<=" => cands.push(Cand::Rel(F::ge(&b.plus_int(1), &a))),
                            ">=" => cands.push(Cand::Rel(F::ge(&a.plus_int(1), &b))),
                            _ => cands.extend([up, down].map(Cand::Rel)),
                        }
                    }
                }
                _ => {}
            }
        }
        // Las funciones de lo prometido, en el punto por donde va el bucle.
        let whole: Vec<(u32, Poly)> = leaf.iter().map(|l| (l.0, Poly::atom(l.0))).collect();
        let at = if let Lp::Range(_, lo, ..) = l { lo.add(&k) } else { k.clone() };
        for h in std::mem::take(&mut self.hints).iter().take(4) {
            let mut places: Vec<Vec<Poly>> = vec![];
            for i in 0..h.args.len() {
                for w in whole.iter().map(|w| &w.1).chain([&at]) {
                    for c in -1..=2 {
                        let mut args = h.args.clone();
                        args[i] = w.plus_int(c);
                        places.push(args);
                    }
                }
            }
            if h.args.len() == 2 {
                for a in &whole {
                    places.extend(whole.iter().filter(|b| a.0 != b.0).map(|b| vec![a.1.clone(), b.1.clone()]));
                }
            }
            let (zero, one) = (Poly::int(0), Poly::int(1));
            for args in places {
                let mut add = |a: &Poly, b: &Poly, c: &Poly| cands.push(Cand::App { a: a.clone(), b: b.clone(), c: c.clone(), id: h.id, args: args.clone() });
                add(&one, &zero, &h.value);
                for (_, v) in &whole {
                    add(&one, &zero, v);
                    if args.iter().all(|a| a != v) {
                        add(v, &zero, &h.value);
                        add(&one, v, &h.value);
                    }
                }
            }
            self.hints.push(Hint { id: h.id, args: h.args.clone(), value: h.value.clone() });
        }
        let bounds: Vec<Poly> = bounds.into_iter().collect();
        cands.extend(self.guesses(l, body, st, mid, &k, leaf, &bounds, shapes).into_iter().map(Cand::All));
        // Al entrar (k = 0)...
        let start = |a: u32| if a == ka { Some(Poly::int(0)) } else { all.iter().find(|l| l.0 == a).map(|l| l.2.clone()) };
        let mut keep = vec![];
        let effort = self.effort;
        let mut seen = BTreeSet::new();
        for c in cands {
            // Cada relación, una vez; y las que ya son verdad por sí solas no enseñan nada.
            if !matches!(c, Cand::App { .. }) {
                match self.hold(&c, ka, &Sub::Same, &mid.vars) {
                    Some(f) if f != F::True && seen.insert(f.clone()) => {}
                    _ => continue,
                }
            }
            let Some(f) = self.hold(&c, ka, &Sub::To(&start, false), &st.vars) else { continue };
            self.effort = c.effort(effort);
            if self.prove(&st.facts, &f) {
                keep.push(c);
            }
        }
        // ...y de una vuelta a la siguiente.
        for _ in 0..12 {
            let mut now = mid.clone();
            let base = now.facts.len();
            keep.retain(|c| {
                let f = self.hold(c, ka, &Sub::Same, &mid.vars);
                now.facts.extend(f.iter().cloned());
                f.is_some()
            });
            self.effort = effort;
            let (next, ..) = self.turn(l, now.clone(), &k)?;
            let ends = after(self, &next);
            let size = keep.len();
            let mut left = vec![];
            'c: for (i, c) in keep.into_iter().enumerate() {
                self.effort = c.effort(effort);
                for (st, e) in next.iter().zip(&ends) {
                    let e: Vec<Poly> = e.iter().map(|p| p.clone().unwrap_or_else(|| Poly::atom(self.atom()))).collect();
                    let after = |a: u32| if a == ka { Some(k.plus_int(1)) } else { all.iter().position(|l| l.0 == a).map(|j| e[j].clone()) };
                    let Some(f) = self.hold(&c, ka, &Sub::To(&after, false), &st.vars) else { continue 'c };
                    // Primero sin las demás candidatas, que suelen estorbar más que ayudar.
                    let few: Vec<F> = st.facts.iter().enumerate().filter(|(j, _)| *j < base || *j >= base + size || *j == base + i).map(|f| f.1.clone()).collect();
                    if !self.prove(&few, &f) && !self.prove(&st.facts, &f) {
                        continue 'c;
                    }
                }
                left.push(c);
            }
            keep = left;
            if keep.len() == size {
                self.effort = effort;
                self.widest(&mut keep, &now.facts);
                trim(&mut keep, &|p| if let Some(V::Seq(_, n)) = p.get(&mid.vars) { Some(n.clone()) } else { None });
                for c in &keep {
                    let f = self.hold(c, ka, &Sub::Same, &mid.vars);
                    mid.facts.extend(f);
                }
                let names = all.iter().filter_map(|(a, n, _)| Some((n.clone(), solved.get(a)?.clone())));
                let curved = |p: &Poly| p.0.keys().any(|m| m.iter().filter(|a| **a == ka).count() > 1);
                return Ok((names.filter(|(_, p)| curved(p)).collect(), solved, keep));
            }
        }
        self.effort = effort;
        Err("un bucle es demasiado enredado")
    }

    /// Un polinomio como se escribe a mano: (i² + i) / 2.
    fn show(&self, p: &Poly) -> String {
        let den = p.0.values().fold(1i128, |l, c| l * c.d / gcd_small(l, c.d));
        let mut v: Vec<_> = p.0.iter().collect();
        v.sort_by_key(|(m, _)| std::cmp::Reverse(m.len()));
        let mut s = String::new();
        for (m, c) in &v {
            let n = c.n * (den / c.d);
            s += if s.is_empty() { if n < 0 { "-" } else { "" } } else if n < 0 { " - " } else { " + " };
            if n.abs() != 1 || m.is_empty() {
                s += &n.abs().to_string();
                s += if m.is_empty() { "" } else { "·" };
            }
            let mut i = 0;
            while i < m.len() {
                let e = m[i..].iter().take_while(|a| **a == m[i]).count();
                let name = self.names.get(&m[i]).cloned().unwrap_or_else(|| "?".into());
                s += if i > 0 { "·" } else { "" };
                s += &name;
                s += ["", "²", "³", "⁴", "⁵", "⁶", "⁷", "⁸"].get(e - 1).unwrap_or(&"^n");
                i += e;
            }
        }
        match (den, v.len()) {
            (_, 0) => "0".into(),
            (1, _) => s,
            (d, 1) => format!("{s} / {d}"),
            (d, _) => format!("({s}) / {d}"),
        }
    }
}
fn settle(like: &V, was: &V, ends: &[&V]) -> V {
    if ends.iter().all(|e| *e == like) {
        return was.clone();
    }
    match (like, was) {
        (V::Make(k, a), V::Make(n, b)) if k == n && a.len() == b.len() => {
            let part = |i: usize| -> Option<Vec<&V>> { ends.iter().map(|e| if let V::Make(m, v) = e { (m == k).then(|| v.get(i)).flatten() } else { None }).collect() };
            let one = |i: usize| part(i).map_or(a[i].clone(), |e| settle(&a[i], &b[i], &e));
            V::Make(*k, (0..a.len()).map(one).collect())
        }
        // Otra lista, pero igual de larga.
        (V::Seq(id, n), V::Seq(_, m)) if ends.iter().all(|e| matches!(e, V::Seq(_, x) if x == n)) => V::Seq(*id, m.clone()),
        _ => like.clone(),
    }
}
/// Combinaciones de las filas que dan cero en todas las columnas.
fn balance(rows: &[Vec<Q>], width: usize) -> Vec<Vec<Q>> {
    let n = rows.len();
    // Cada fila lleva apuntado de qué combinación sale.
    let mut m: Vec<Vec<Q>> = rows.iter().enumerate().map(|(i, r)| r.iter().copied().chain((0..n).map(|j| if i == j { Q::ONE } else { Q::ZERO })).collect()).collect();
    let mut top = 0;
    for c in 0..width {
        let Some(p) = (top..n).find(|i| m[*i][c].n != 0) else { continue };
        m.swap(top, p);
        for i in top + 1..n {
            let k = m[i][c].mul(m[top][c].inv()).neg();
            if k.n != 0 {
                for j in 0..width + n {
                    m[i][j] = m[i][j].add(m[top][j].mul(k));
                }
            }
        }
        top += 1;
    }
    m[top..].iter().map(|r| r[width..].to_vec()).filter(|r| r.iter().filter(|c| c.n != 0).count() > 1).collect()
}
fn gcd_small(a: i128, b: i128) -> i128 {
    if b == 0 { a } else { gcd_small(b, a % b) }
}
/// La suma de `d` para k = 0, 1, ..., k-1, como polinomio en k.
fn add_up(d: &Poly, k: u32) -> Option<Poly> {
    exact(|| {
        let mut r = Poly::default();
        for (m, c) in &d.0 {
            let e = m.iter().filter(|a| **a == k).count();
            if e > 5 {
                return None;
            }
            let rest: Mono = m.iter().filter(|a| **a != k).copied().collect();
            r = r.add(&power_sum(e, k).mul(&Poly::term(rest, *c)));
        }
        Some(r)
    })?
}
/// 0^e + 1^e + ... + (k-1)^e. Sale de que (j+1)^(e+1) - j^(e+1) suma k^(e+1).
fn power_sum(e: usize, k: u32) -> Poly {
    let mut r = Poly::term(vec![k; e + 1], Q::ONE);
    let mut choose = 1i128;
    for i in 0..e {
        r = r.plus(&power_sum(i, k), Q { n: -choose, d: 1 });
        choose = choose * (e as i128 + 1 - i as i128) / (i as i128 + 1);
    }
    r.scale(Q::new(1, e as i128 + 1))
}

/// El nombre del struct `t` de `b`, si lo que cumple siempre es una suposición.
fn guessed(cx: &mut Cx, b: &Body, t: Ty) -> Option<Name> {
    let t = b.t(cx, t);
    let K::Adt(d, _) = cx.k(t) else { return None };
    let d = &cx.adts[*d as usize];
    d.guessed.then_some(d.name)
}
/// Las condiciones unidas con `&&`, en orden.
fn parts_of(x: &X) -> Vec<&X> {
    match &x.k {
        XK::And(a, b) => parts_of(a).into_iter().chain(parts_of(b)).collect(),
        XK::Block(v, Some(x)) if v.is_empty() => parts_of(x),
        _ => vec![x],
    }
}
/// Los struct supuestos que crea o cambia una función.
fn touches(cx: &mut Cx, b: &Body) -> Vec<Name> {
    let mut ts = vec![];
    for x in b.closures.iter().map(|c| &c.body).chain([&b.root]) {
        any(x, &mut |x| {
            if let XK::Intrin("__law", t, _) = &x.k {
                ts.push(*t);
            }
            false
        });
    }
    let mut v: Vec<Name> = ts.into_iter().filter_map(|t| guessed(cx, b, t)).collect();
    v.sort_unstable();
    v.dedup();
    v
}
/// De las condiciones supuestas de un struct, las que no se siguen de las demás.
pub fn needed(p: &mut Program, known: &mut Known, name: Name) -> Vec<usize> {
    let Some(d) = p.cx.adt_by_name.get(name).map(|i| p.cx.adts[*i as usize].clone()) else { return vec![] };
    if !d.generics.is_empty() {
        // Sus campos no tienen un tipo fijo.
        return (0..64).collect();
    }
    let id = p.cx.inst(p.cx.methods[&(name, crate::parser::LAW)], vec![]);
    let Some(b) = body_of(p, id) else { return vec![] };
    let mut m = Prover::new(p, known, id, &b, false);
    let mut vars = BTreeMap::new();
    for (_, l) in &b.params {
        let v = m.fresh(b.locals[*l as usize].ty);
        vars.insert(*l, v);
    }
    m.defined = true;
    let mut fs: Vec<(usize, F)> = parts_of(&b.root).into_iter().enumerate().filter_map(|(i, x)| Some((i, m.formula(&b, x, vars.clone()).ok()?))).collect();
    let mut i = 0;
    while i < fs.len() {
        let rest: Vec<F> = fs.iter().enumerate().filter(|f| f.0 != i).map(|f| f.1 .1.clone()).collect();
        if m.prove(&rest, &fs[i].1) {
            fs.remove(i);
        } else {
            i += 1;
        }
    }
    fs.into_iter().map(|f| f.0).collect()
}
/// Trabajo que se dedica a cada función al descubrir. De lo que cuesta más no se supone nada.
const ENOUGH: usize = 80_000;
/// Lo que se supone de algún struct y no se demuestra en todos los sitios que lo crean o lo cambian.
/// Mira todas las funciones que hay o puede haber en el programa, también las especializadas de cada
/// genérica. None si alguna no compila.
pub fn fallen(p: &mut Program, known: &mut Known, first: usize) -> Option<Vec<(Name, usize)>> {
    let roots: Vec<usize> = (first..p.cx.fns.len())
        .filter(|i| {
            let d = &p.cx.fns[*i];
            d.body.is_some() && d.generics.is_empty() && d.name != crate::parser::LAW && !d.params.iter().any(|p| matches!(p.ty, TypeE::Fn(..)))
        })
        .collect();
    let roots: Vec<usize> = roots.into_iter().map(|f| p.cx.inst(f, vec![])).collect();
    let mut out = BTreeSet::new();
    let mut made: BTreeSet<Name> = BTreeSet::new();
    let (mut next, mut walked) = (0, false);
    loop {
        // Comprobar una función apunta las que llama, así que la lista crece mientras se recorre.
        while next < p.cx.insts.len() {
            let id = next;
            next += 1;
            p.ensure(id).ok()?;
            let Some(b) = body_of(p, id) else { continue };
            // Lo que llama con otros tipos, y lo que crea.
            let (mut calls, mut news) = (vec![], vec![]);
            for x in b.closures.iter().map(|c| &c.body).chain([&b.root]).chain(&b.requires).chain(&b.ensures).chain(&b.olds) {
                any(x, &mut |x| {
                    match &x.k {
                        XK::Call { fid, targs, .. } => calls.push((*fid, targs.clone())),
                        XK::Make(..) => news.push(x.ty),
                        _ => {}
                    }
                    false
                });
            }
            made.extend(news.into_iter().filter_map(|t| guessed(&mut p.cx, &b, t)));
            for (f, t) in calls {
                p.callee(&b, f, &t);
            }
            let ts = touches(&mut p.cx, &b);
            if ts.is_empty() {
                continue;
            }
            let key = (p.cx.fns[p.cx.insts[id].fid].pos, id);
            let spent = known.cost.get(&key).copied().unwrap_or(0);
            let from = known.work;
            known.limit = from + ENOUGH.saturating_sub(spent).max(1);
            let v = alone(p, known, id);
            known.limit = 0;
            known.cost.insert(key, spent + known.work - from);
            if v.gave_up.is_some() {
                out.extend(ts.into_iter().flat_map(|t| (0..64).map(move |i| (t, i))));
            } else if v.fallen.is_empty() {
                known.held.insert(id);
            } else {
                out.extend(v.fallen.iter().copied());
            }
        }
        // De un struct que no se crea en ningún sitio se podría suponer cualquier cosa: no vale.
        let never = p.cx.adts.iter().filter(|d| d.guessed && !made.contains(d.name)).map(|d| d.name);
        out.extend(never.flat_map(|n| (0..64).map(move |i| (n, i))));
        if walked || !out.is_empty() {
            return Some(out.into_iter().collect());
        }
        // Ahora también lo que se ejecuta sin que se vea: `drop`, `==`, `show`…
        let mut seen = BTreeSet::new();
        for id in &roots {
            weak(p, known, *id, &mut seen, &mut vec![]);
        }
        walked = next == p.cx.insts.len();
    }
}

/// Lo que esta función comprueba al ejecutarse y está demostrado que nunca falla.
pub fn safe(p: &mut Program, known: &mut Known, id: usize) -> BTreeSet<(Why, Pos)> {
    let v = alone(p, known, id);
    if v.gave_up.is_some() {
        return BTreeSet::new();
    }
    v.asked.iter().filter(|a| !v.open.contains(a)).copied().collect()
}

/// Las funciones del usuario que prometen algo y no son genéricas.
pub fn promises(p: &mut Program, first: usize) -> Vec<usize> {
    let mut v: Vec<usize> = (first..p.cx.fns.len()).filter(|f| promised(&p.cx.fns[*f])).collect();
    // Y las que crean o cambian un struct que promete algo.
    if p.cx.adts.iter().any(|a| a.law.is_some()) {
        for f in everything(p, first) {
            let id = p.cx.inst(f, vec![]);
            if !v.contains(&f) && body_of(p, id).is_some_and(|b| b.closures.iter().map(|c| &c.body).chain([&b.root]).any(|x| any(x, &mut |x| matches!(x.k, XK::Intrin("__law", ..))))) {
                v.push(f);
            }
        }
        v.sort();
    }
    v
}
fn promised(d: &crate::parser::FnDecl) -> bool {
    !d.ensures.is_empty() && d.c.is_none() && d.generics.is_empty() && !d.params.iter().any(|p| matches!(p.ty, TypeE::Fn(..)))
}

/// ¿Es la condición supuesta de un struct?
fn supposed(p: &Program, d: &crate::parser::FnDecl) -> bool {
    d.name == crate::parser::LAW && matches!(&d.self_ty, Some(TypeE::Name(_, n, _)) if p.cx.adt_by_name.get(n).is_some_and(|i| p.cx.adts[*i as usize].guessed))
}
/// Todas las funciones con cuerpo que no son genéricas: ¿puede algo pararlas?
pub fn everything(p: &Program, first: usize) -> Vec<usize> {
    let whole = |d: &crate::parser::FnDecl| d.body.is_some() && d.c.is_none() && d.generics.is_empty() && !d.is_test && !supposed(p, d) && !d.params.iter().any(|p| matches!(p.ty, TypeE::Fn(..)));
    (first..p.cx.fns.len()).filter(|i| whole(&p.cx.fns[*i])).collect()
}
/// Todo lo que se puede demostrar, en el orden del texto: promesas y pruebas con parámetros.
pub fn subjects(p: &mut Program, first: usize) -> Vec<usize> {
    let mut v = promises(p, first);
    v.extend((first..p.cx.fns.len()).filter(|i| p.cx.fns[*i].is_test && !p.cx.fns[*i].params.is_empty()));
    v.sort_by_key(|i| (p.cx.fns[*i].pos.file, p.cx.fns[*i].pos.line));
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sums_of_powers() {
        for e in 0..6 {
            let p = power_sum(e, 1);
            for n in 0..20i128 {
                let want: i128 = (0..n).map(|j| j.pow(e as u32)).sum();
                assert_eq!(p.subst(&|_| Some(Poly::int(n))).as_int(), Some(want));
            }
        }
    }
}
