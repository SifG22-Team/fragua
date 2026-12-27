//! Lo que hay dentro de las listas: de dónde sale cada elemento y qué cumplen todos a la vez.
//!
//! - Al cambiar una lista nace otra, y se apunta en qué se diferencia de la anterior (`Def`). Leer
//!   un elemento de la nueva lleva a la vieja, o a lo que se escribió.
//! - «Para todo i de lo a hi se cumple P(i)» es una letra que vale 1 o 0. Si vale 0, hay un testigo:
//!   una posición donde P falla. Si vale 1, P se puede usar en cualquier posición; se usa en las que
//!   ya aparecen en la pregunta.
//! - En los bucles se prueban afirmaciones así, sacadas de lo que promete la función.
use super::*;

/// En qué se diferencia una lista de otra. Lo que no se nombra está como estaba.
#[derive(Clone, Debug)]
pub(super) enum Def {
    /// En `at` está `v`.
    Store { old: u32, at: Poly, v: V },
    /// De `lo` a `hi` está lo de `part`, desde su principio.
    Splice { old: u32, lo: Poly, hi: Poly, part: u32 },
    Swap { old: u32, i: Poly, j: Poly },
    /// Del revés; `last` es la última posición.
    Reverse { old: u32, last: Poly },
    Remove { old: u32, at: Poly },
    Insert { old: u32, at: Poly, v: V },
    /// Todo es `v`.
    Same(V),
    Lit(Vec<V>),
    /// Los mismos `n` elementos en otro orden.
    Shuffle { old: u32, n: Poly },
}
enum Src {
    Val(V),
    At(u32, Poly),
    /// Alguno de los `.1` primeros.
    Some(u32, Poly),
    /// Fuera de la lista: no se sabe nada.
    None,
}
impl Def {
    /// De dónde sale la posición `j`, según el caso. Los casos se excluyen y no falta ninguno.
    fn cases(&self, j: &Poly) -> Vec<(F, Src)> {
        let one = |old: u32, at: &Poly, v: Src| vec![(F::eq(j, at), v), (F::lt(j, at), Src::At(old, j.clone())), (F::lt(at, j), Src::At(old, j.clone()))];
        let v = match self {
            Def::Store { old, at, v } => one(*old, at, Src::Val(v.clone())),
            Def::Splice { old, lo, hi, part } => vec![
                (F::all([F::ge(j, lo), F::lt(j, hi)]), Src::At(*part, j.sub(lo))),
                (F::lt(j, lo), Src::At(*old, j.clone())),
                (F::all([F::ge(j, lo), F::ge(j, hi)]), Src::At(*old, j.clone())),
            ],
            Def::Swap { old, i, j: k } => {
                let mut v = vec![(F::eq(j, i), Src::At(*old, k.clone()))];
                let off = |a: &Poly, b: &Poly| [F::lt(a, b), F::lt(b, a)];
                for a in off(j, i) {
                    v.push((F::all([a.clone(), F::eq(j, k)]), Src::At(*old, i.clone())));
                    v.extend(off(j, k).map(|b| (F::all([a.clone(), b]), Src::At(*old, j.clone()))));
                }
                v
            }
            Def::Reverse { old, last } => vec![(F::True, Src::At(*old, last.sub(j)))],
            Def::Remove { old, at } => vec![(F::lt(j, at), Src::At(*old, j.clone())), (F::ge(j, at), Src::At(*old, j.plus_int(1)))],
            Def::Insert { old, at, v } => vec![(F::eq(j, at), Src::Val(v.clone())), (F::lt(j, at), Src::At(*old, j.clone())), (F::lt(at, j), Src::At(*old, j.plus_int(-1)))],
            Def::Same(v) => vec![(F::True, Src::Val(v.clone()))],
            Def::Lit(v) => {
                let n = Poly::int(v.len() as i128);
                let out = [(F::lt(j, &Poly::int(0)), Src::None), (F::ge(j, &n), Src::None)];
                if v.len() > 12 && j.as_int().is_none() {
                    return vec![(F::True, Src::None)];
                }
                v.iter().enumerate().map(|(i, v)| (F::eq0(&j.plus_int(-(i as i128))), Src::Val(v.clone()))).chain(out).collect()
            }
            Def::Shuffle { old, n } => {
                let inside = F::all([F::ge0(j), F::lt(j, n)]);
                vec![(inside.not(), Src::None), (inside, Src::Some(*old, n.clone()))]
            }
        };
        v.into_iter().filter(|c| c.0 != F::False).collect()
    }
}

/// Dónde está escrita la condición.
#[derive(Clone)]
pub(super) enum Test {
    /// Un `all` o un `any`: lo que para su bucle.
    Run(Rc<X>),
    /// La función anónima número tal.
    Closure(usize),
}
/// Lo que se afirma de todas las posiciones.
#[derive(Clone)]
pub(super) enum Kind {
    /// Una condición del programa: la escrita en un `all`, un `any` o un `.all(|x| …)`.
    /// Con `defined`, solo que se pueda calcular.
    Code { body: Rc<Body>, test: Test, neg: bool, defined: bool, var: u32, each: Option<(u32, Ty)>, env: BTreeMap<u32, V> },
    /// l[i] >= v, o l[i] <= v.
    Bound { id: u32, t: Ty, path: Vec<u32>, low: bool, v: Poly },
    /// l[i] no es v.
    Differs { id: u32, t: Ty, v: V },
    /// a[i] == b[i].
    Equal { a: u32, b: u32, t: Ty },
    /// a[i] y b[j] están en orden, con j de `lo` a `hi`. Con `apart`, solo si i < j; `skip` es una
    /// j de la que no se dice nada.
    Pair { a: u32, b: u32, t: Ty, by: Order, lo: Poly, hi: Poly, apart: bool, skip: Option<Poly> },
}
/// Un orden: por qué campo, si baja y si no admite iguales.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(super) struct Order {
    pub path: Vec<u32>,
    pub down: bool,
    pub strict: bool,
}
pub(super) struct Quant {
    kind: Rc<Kind>,
    lo: Poly,
    hi: Poly,
    /// El testigo y las lecturas de P con él: dicen dónde merece la pena usarla.
    w: u32,
    terms: Vec<(u32, Poly)>,
    done: HashMap<(Poly, Poly), Rc<F>>,
}

/// Una lista guardada en una variable o en un campo suyo.
#[derive(Clone, PartialEq, Debug)]
pub(super) struct Place(pub u32, pub Vec<u32>);
impl Place {
    pub fn get<'v>(&self, vars: &'v BTreeMap<u32, V>) -> Option<&'v V> {
        pick(vars.get(&self.0)?, &self.1)
    }
    fn seq(&self, vars: &BTreeMap<u32, V>) -> Option<u32> {
        match self.get(vars)? {
            V::Seq(id, _) => Some(*id),
            _ => None,
        }
    }
}
/// Una afirmación sobre todos los elementos que quizá se conserve en un bucle.
#[derive(Clone, PartialEq, Debug)]
pub(super) enum Guess {
    /// La pista número `.0`, con las variables que hacen de las suyas. Con `true`, lo contrario:
    /// que alguno sí.
    Code(usize, Vec<(u32, u32)>, Poly, Poly, bool),
    Bound { at: Place, t: Ty, path: Vec<u32>, low: bool, v: Poly, lo: Poly, hi: Poly },
    Pair { a: Place, b: Place, t: Ty, by: Order, alo: Poly, ahi: Poly, lo: Poly, hi: Poly, apart: bool, skip: Option<Poly> },
    Equal { at: Place, id: u32, t: Ty, lo: Poly, hi: Poly },
    Bag { at: Place, id: u32 },
}
/// Un `all` o `any` de lo prometido: sirve de modelo para los bucles.
#[derive(Clone)]
pub(super) struct Model1 {
    pub body: Rc<Body>,
    pub any: bool,
    pub run: Rc<X>,
    /// Variables de `body` → variables de la función que se demuestra.
    pub names: BTreeMap<u32, u32>,
}

/// Las piezas de un `all`/`any` (ver `quant` en check.rs).
pub(super) struct Parts<'a> {
    pub var: u32,
    /// Principio, final e incluido; o la lista.
    pub over: Result<(&'a X, &'a X, bool), &'a X>,
    /// Lo que para el bucle.
    pub test: &'a X,
}
pub(super) fn parts(run: &X) -> Parts<'_> {
    let XK::Block(v, _) = &run.k else { unreachable!() };
    let (var, over, body) = match &v[1].k {
        XK::ForRange { var, lo, hi, incl, body } => (*var, Ok((&**lo, &**hi, *incl)), body),
        XK::ForEach { init, elem, body, .. } => (*elem, Err(&**init), body),
        _ => unreachable!(),
    };
    let XK::Block(b, _) = &body.k else { unreachable!() };
    let XK::If(test, ..) = &b[0].k else { unreachable!() };
    Parts { var, over, test }
}
fn pick<'v>(v: &'v V, path: &[u32]) -> Option<&'v V> {
    path.iter().try_fold(v, |v, i| if let V::Make(_, fs) = v { fs.get(*i as usize) } else { None })
}
/// Los números de un elemento y cómo se llega a ellos.
fn numbers_in(v: &V, path: &mut Vec<u32>, out: &mut Vec<(Vec<u32>, Poly)>) {
    match v {
        V::Int(p) => out.push((path.clone(), p.clone())),
        V::Make(_, fs) => fs.iter().enumerate().for_each(|(i, f)| {
            path.push(i as u32);
            numbers_in(f, path, out);
            path.pop();
        }),
        _ => {}
    }
}
pub(super) fn letters(v: &V, out: &mut BTreeSet<u32>) {
    match v {
        V::Int(p) | V::Seq(_, p) => p.atoms(out),
        V::Bool(f) => f.atoms(out),
        V::Make(_, v) => v.iter().for_each(|v| letters(v, out)),
        V::Any(_) => {}
    }
}
/// Lo que se sigue de que dos valores sean el mismo, contado con números.
fn same(a: &V, b: &V) -> F {
    match (a, b) {
        (V::Int(a), V::Int(b)) | (V::Seq(_, a), V::Seq(_, b)) => F::eq(a, b),
        (V::Bool(a), V::Bool(b)) => F::any([F::all([a.clone(), b.clone()]), F::all([a.not(), b.not()])]),
        (V::Make(k, a), V::Make(n, b)) if k == n => F::all(a.iter().zip(b).map(|(a, b)| same(a, b))),
        (V::Make(..), V::Make(..)) => F::False,
        _ => F::True,
    }
}
fn on(q: u32) -> F {
    F::ge0(&Poly::atom(q).plus_int(-1))
}
/// Las variables que usa `x` y no son suyas.
fn used(b: &Body, x: &X) -> BTreeSet<u32> {
    fn binds(p: &TP, own: &mut BTreeSet<u32>) {
        match &p.k {
            TPK::Bind(l) => drop(own.insert(*l)),
            TPK::Or(v) | TPK::Variant(_, v) => v.iter().for_each(|p| binds(p, own)),
            _ => {}
        }
    }
    let (mut out, mut own) = (BTreeSet::new(), BTreeSet::new());
    any(x, &mut |x| {
        match &x.k {
            XK::Local(l) | XK::CallLocal(l, _) => drop(out.insert(*l)),
            XK::Closure(i) => out.extend(&b.closures[*i].captures),
            XK::Let(l, _) | XK::ForRange { var: l, .. } => drop(own.insert(*l)),
            XK::ForEach { seq, elem, .. } => own.extend([*seq, *elem]),
            XK::LetPat { pat, .. } => binds(pat, &mut own),
            XK::Match { arms, .. } => arms.iter().for_each(|a| binds(&a.pat, &mut own)),
            _ => {}
        }
        false
    });
    out.retain(|l| !own.contains(l));
    out
}

/// Qué afirmaciones hay en lo que se sabe: las que son ciertas y las que dependen de algo.
pub(super) struct Claims {
    sure: BTreeSet<u32>,
    maybe: BTreeSet<u32>,
    /// Elementos de los que se sabe algo.
    items: Vec<u32>,
}

/// Quita lo que ya dice otra: si toda la lista va en orden, también cualquier trozo suyo.
pub(super) fn trim(keep: &mut Vec<Cand>, len: &dyn Fn(&Place) -> Option<Poly>) {
    let whole: Vec<(Place, Order)> = keep
        .iter()
        .filter_map(|c| match c {
            Cand::All(Guess::Pair { a, b, by, alo, ahi, lo, hi, apart: true, skip: None, .. }) if a == b && alo == &Poly::int(0) && lo == alo && ahi == hi && len(a).as_ref() == Some(hi) => Some((a.clone(), by.clone())),
            _ => None,
        })
        .collect();
    keep.retain(|c| match c {
        Cand::All(Guess::Pair { a, b, by, alo, ahi, lo, hi, apart, skip, .. }) if a == b && whole.contains(&(a.clone(), by.clone())) => {
            let all = alo == &Poly::int(0) && Some(hi) == len(a).as_ref();
            all && ahi == hi && lo == alo && skip.is_none() || !apart && ahi != lo
        }
        _ => true,
    });
}

/// De qué habla una candidata, sin contar el tramo, y el tramo.
fn stretch(c: &Cand) -> Option<(Guess, &Poly, &Poly)> {
    let none = Poly::default;
    Some(match c {
        Cand::All(Guess::Code(i, map, lo, hi, false)) => (Guess::Code(*i, map.clone(), none(), none(), false), lo, hi),
        Cand::All(Guess::Bound { at, t, path, low, v, lo, hi }) => (Guess::Bound { at: at.clone(), t: *t, path: path.clone(), low: *low, v: v.clone(), lo: none(), hi: none() }, lo, hi),
        Cand::All(Guess::Equal { at, id, t, lo, hi }) => (Guess::Equal { at: at.clone(), id: *id, t: *t, lo: none(), hi: none() }, lo, hi),
        _ => return None,
    })
}

impl Prover<'_> {
    /// Quita lo que se dice de un tramo si se dice de otro que lo contiene.
    pub(super) fn widest(&mut self, keep: &mut Vec<Cand>, facts: &[F]) {
        let mut gone = BTreeSet::new();
        for i in 0..keep.len() {
            let Some((a, lo, hi)) = stretch(&keep[i]) else { continue };
            for (j, other) in keep.iter().enumerate().filter(|(j, _)| *j != i) {
                let Some((b, lo2, hi2)) = stretch(other) else { continue };
                if gone.contains(&j) || a != b {
                    continue;
                }
                if self.prove(facts, &F::ge(lo, lo2)) && self.prove(facts, &F::ge(hi2, hi)) {
                    gone.insert(i);
                    break;
                }
            }
        }
        let mut n = 0;
        keep.retain(|_| {
            n += 1;
            !gone.contains(&(n - 1))
        });
    }
    pub(super) fn claims(&self, facts: &[F]) -> Claims {
        let (mut sure, mut maybe) = (BTreeSet::new(), BTreeSet::new());
        let mut todo: Vec<&F> = facts.iter().collect();
        while let Some(f) = todo.pop() {
            match f {
                F::And(v) => todo.extend(v),
                F::Ge(p) if p.0.len() == 2 && p.0.keys().last().is_some_and(|m| m.len() == 1 && self.quants.contains_key(&m[0]) && *f == on(m[0])) => {
                    sure.insert(p.0.keys().last().unwrap()[0]);
                }
                f => f.atoms(&mut maybe),
            }
        }
        let items = maybe.iter().filter(|a| self.home.contains_key(a)).copied().collect();
        maybe.retain(|a| self.quants.contains_key(a) && !sure.contains(a));
        Claims { sure, maybe, items }
    }
    /// De un trozo se pasa a la lista de la que es.
    fn whole(&self, id: u32, at: &Poly) -> (u32, Poly) {
        match self.cuts.get(&id) {
            Some((o, _, l)) => (*o, l.add(at)),
            None => (id, at.clone()),
        }
    }
    /// Lo que hay en la posición `at` de la lista `id`.
    pub(super) fn read(&mut self, id: u32, at: &Poly, t: Ty) -> V {
        let (mut id, mut at) = self.whole(id, at);
        let mut ways = vec![];
        while let Some(d) = self.defs.get(&id).cloned() {
            ways = d.cases(&at);
            if ways.len() != 1 {
                break;
            }
            match &ways[0].1 {
                Src::Val(v) => return v.clone(),
                Src::At(i, p) => (id, at) = self.whole(*i, p),
                _ => break,
            }
        }
        if let Some(l) = &mut self.log {
            l.push((id, at.clone()));
        }
        let key = Key::Elem(id, at.clone());
        if let Some(v) = self.memo.get(&key) {
            return v.clone();
        }
        self.types.insert(id, t);
        // Si sale de otro sitio, sus límites también: lo que se guardó cabía si se llegó a guardar.
        let (was, loose) = (self.atoms, std::mem::replace(&mut self.loose, !ways.is_empty()));
        let v = self.fresh(t);
        self.loose = loose;
        for a in was + 1..=self.atoms {
            self.home.insert(a, (id, at.clone()));
            self.born.insert(a, key.clone());
        }
        self.memo.insert(key, v.clone());
        if !ways.is_empty() && self.reading < 12 {
            self.reading += 1;
            let f: Vec<F> = ways
                .into_iter()
                .map(|(c, from)| {
                    let w = match from {
                        Src::None => return c,
                        Src::Val(w) => w,
                        Src::At(i, p) => self.read(i, &p, t),
                        Src::Some(i, n) => {
                            let p = Poly::atom(self.atom());
                            let w = self.read(i, &p, t);
                            return F::all([c, F::ge0(&p), F::lt(&p, &n), same(&v, &w)]);
                        }
                    };
                    F::all([c, same(&v, &w)])
                })
                .collect();
            self.reading -= 1;
            let mut a = BTreeSet::new();
            letters(&v, &mut a);
            self.axiom(&a.into_iter().collect::<Vec<_>>(), F::any(f));
        }
        v
    }
    /// Una lista nueva de la que se sabe de dónde sale.
    pub(super) fn made(&mut self, d: Def, n: Poly) -> V {
        let id = self.atom();
        let bag = match &d {
            Def::Swap { old, .. } | Def::Reverse { old, .. } | Def::Shuffle { old, .. } => Some(*old),
            // l[i] = l[j]; l[j] = lo que había en i: es un cambio de sitio.
            Def::Store { old: mid, at: j, v: b } => match self.defs.get(mid) {
                Some(Def::Store { old, at: i, v: a }) => {
                    let (old, i, a) = (*old, i.clone(), a.clone());
                    let has = |s: &Self, p: &Poly, v: &V| {
                        let (id, at) = s.whole(old, p);
                        s.memo.get(&Key::Elem(id, at)) == Some(v)
                    };
                    (has(self, j, &a) && has(self, &i, b)).then_some(old)
                }
                _ => None,
            },
            _ => None,
        };
        if let Some(b) = bag {
            let b = self.bag(b);
            self.bags.insert(id, b);
        }
        self.defs.insert(id, d);
        V::Seq(id, n)
    }
    /// Qué elementos tiene, sin mirar en qué orden: dos listas con la misma letra tienen los mismos.
    pub(super) fn bag(&mut self, id: u32) -> Poly {
        match self.bags.get(&id) {
            Some(b) => b.clone(),
            None => self.number(Key::Bag(id)).0,
        }
    }
    /// La posición en la que se escribe, si se calcula de una sola manera.
    pub(super) fn spot(&mut self, i: &X, st: &St) -> Option<Poly> {
        // Si calcularlo cambia algo, volver a calcularlo daría otra cosa.
        let mut touched = BTreeSet::new();
        assigned(&self.body.clone(), i, &mut touched);
        if self.blind > 0 || !touched.is_empty() {
            return None;
        }
        self.spec += 1;
        let r = self.eval(i, st.clone());
        self.spec -= 1;
        match r.ok()?.as_slice() {
            [(_, Fl::Val(V::Int(p)))] => Some(p.clone()),
            _ => None,
        }
    }

    // ---- para todos ----
    /// «Para todo i de `lo` a `hi` (sin llegar), `kind`».
    pub(super) fn claim(&mut self, kind: Kind, lo: &Poly, hi: &Poly) -> F {
        if F::ge(lo, hi) == F::True {
            return F::True;
        }
        let i = |n: u32| V::Int(Poly::int(n as i128));
        let p = |p: &Poly| V::Int(p.clone());
        let key = match &kind {
            Kind::Code { body, test, neg, defined, each, env, .. } => {
                let place = match test {
                    Test::Run(x) => (Rc::as_ptr(x) as usize, 0),
                    Test::Closure(i) => (Rc::as_ptr(body) as usize, i + 1),
                };
                let mut v = vec![V::Int(Poly::int(place.0 as i128)), i(place.1 as u32), i(*neg as u32 + 2 * *defined as u32), i(each.map_or(0, |e| e.0))];
                v.extend(env.iter().flat_map(|(l, v)| [i(*l), v.clone()]));
                (0, v)
            }
            Kind::Bound { id, path, low, v, .. } => (1, vec![i(*id), V::Make(0, path.iter().map(|n| i(*n)).collect()), i(*low as u32), p(v)]),
            Kind::Differs { id, v, .. } => (2, vec![i(*id), v.clone()]),
            Kind::Equal { a, b, .. } => (3, vec![i(*a), i(*b)]),
            Kind::Pair { a, b, by, lo, hi, apart, skip, .. } => {
                let mut v = vec![i(*a), i(*b), V::Make(by.down as u32 * 2 + by.strict as u32, by.path.iter().map(|n| i(*n)).collect()), p(lo), p(hi), i(*apart as u32)];
                v.extend(skip.iter().map(p));
                (4, v)
            }
        };
        let key = Key::All(key.0, key.1, lo.clone(), hi.clone());
        if let Some(V::Int(q)) = self.memo.get(&key) {
            let q = q.0.keys().next().unwrap()[0];
            if let (Some(l), Some(x)) = (&mut self.log, self.quants.get(&q)) {
                l.extend(x.terms.iter().cloned());
            }
            return on(q);
        }
        // Pocas posiciones y conocidas: se miran una a una.
        if let (Some(n), Some(l), false) = (hi.sub(lo).as_int(), lo.as_int(), matches!(kind, Kind::Pair { .. })) {
            if n <= 4 {
                return F::all((0..n).map(|k| self.at_pos(&kind, &Poly::int(l + k), &Poly::int(0))));
            }
        }
        let (q, w, w2) = (self.atom(), self.atom(), self.atom());
        self.memo.insert(key, V::Int(Poly::atom(q)));
        self.axiom(&[q], within(&Poly::atom(q), (0, 1)));
        let (pw, pw2) = (Poly::atom(w), Poly::atom(w2));
        let was = self.log.replace(vec![]);
        let f = self.at_pos(&kind, &pw, &pw2);
        let terms = std::mem::replace(&mut self.log, was).unwrap();
        if let Some(l) = &mut self.log {
            l.extend(terms.iter().cloned());
        }
        let mut miss = vec![F::ge(&pw, lo), F::lt(&pw, hi), f.not()];
        if let Kind::Pair { lo, hi, apart, skip, .. } = &kind {
            miss.extend([F::ge(&pw2, lo), F::lt(&pw2, hi)]);
            if *apart {
                miss.push(F::lt(&pw, &pw2));
            }
            if let Some(s) = skip {
                miss.push(F::eq(&pw2, s).not());
            }
        }
        self.axiom(&[q], F::any([on(q), F::all(miss)]));
        let code = matches!(kind, Kind::Code { .. });
        self.quants.insert(q, Quant { kind: Rc::new(kind), lo: lo.clone(), hi: hi.clone(), w, terms, done: HashMap::new() });
        if code {
            self.ordered(q, w, &f, lo, hi);
        }
        on(q)
    }
    /// Si cada elemento está en orden con el siguiente, lo están dos cualesquiera.
    fn ordered(&mut self, q: u32, w: u32, f: &F, lo: &Poly, hi: &Poly) {
        let F::Ge(p) = f else { return };
        let c = p.0.get(&vec![]).copied().unwrap_or(Q::ZERO);
        let v: Vec<(u32, Q)> = p.0.iter().filter(|(m, _)| m.len() == 1).map(|(m, c)| (m[0], *c)).collect();
        let [(x, cx), (y, cy)] = v.as_slice() else { return };
        if p.0.len() != 2 + (c.n != 0) as usize || cx.d != 1 || cx.n.abs() != 1 || cx.add(*cy).n != 0 || !(c.d == 1 && (c.n == 0 || c.n == -1)) {
            return;
        }
        let home = |s: &Self, a: u32| s.home.get(&a).cloned();
        let (Some((a, i)), Some((b, j))) = (home(self, *x), home(self, *y)) else { return };
        let w = Poly::atom(w);
        // Primero el de la izquierda.
        let (first, x, y, up) = match j.sub(&i).as_int() {
            Some(1) => (i.sub(&w), x, y, cy.n > 0),
            Some(-1) => (j.sub(&w), y, x, cx.n > 0),
            _ => return,
        };
        let (Some(first), true) = (first.as_int(), a == b) else { return };
        let spot = |s: &Self, a: u32| {
            let v = s.memo.get(&Key::Elem(home(s, a)?.0, home(s, a)?.1))?;
            let mut n = vec![];
            numbers_in(v, &mut vec![], &mut n);
            n.into_iter().find(|n| n.1 == Poly::atom(a)).map(|n| n.0)
        };
        let (Some(path), Some(other)) = (spot(self, *x), spot(self, *y)) else { return };
        if path != other {
            return;
        }
        let by = Order { path, down: !up, strict: c.n == -1 };
        if !self.orders.contains(&by) {
            self.orders.push(by.clone());
        }
        let Some(t) = self.types.get(&a).copied() else { return };
        let (from, to) = (lo.plus_int(first), hi.plus_int(first + 1));
        let all = self.claim(Kind::Pair { a, b: a, t, by, lo: from.clone(), hi: to.clone(), apart: true, skip: None }, &from, &to);
        self.axiom(&[q], F::any([on(q).not(), all]));
    }
    /// Lo que se afirma, en la posición `i` (y `j`, si habla de dos).
    fn at_pos(&mut self, k: &Kind, i: &Poly, j: &Poly) -> F {
        match k {
            Kind::Code { body, test, neg, defined, var, each, env } => {
                let mut vars = env.clone();
                let v = match each {
                    Some((id, t)) => self.read(*id, i, *t),
                    None => V::Int(i.clone()),
                };
                vars.insert(*var, v);
                let was = (self.measure.take(), std::mem::replace(&mut self.inside, false), std::mem::replace(&mut self.defined, *defined));
                let f = match test {
                    Test::Run(x) => self.contract(body, parts(x).test, vars, !defined),
                    Test::Closure(i) => self.contract(body, &body.closures[*i].body, vars, !defined),
                };
                (self.measure, self.inside, self.defined) = was;
                let f = f.unwrap_or_else(|_| self.unknown());
                if *neg { f.not() } else { f }
            }
            Kind::Bound { id, t, path, low, v } => match pick(&self.read(*id, i, *t), path) {
                Some(V::Int(e)) => if *low { F::ge(e, v) } else { F::ge(v, e) },
                _ => self.unknown(),
            },
            Kind::Differs { id, t, v } => {
                let e = self.read(*id, i, *t);
                self.equal(&e, v, *t).not()
            }
            Kind::Equal { a, b, t } => {
                let (x, y) = (self.read(*a, i, *t), self.read(*b, i, *t));
                self.equal(&x, &y, *t)
            }
            Kind::Pair { a, b, t, by, .. } => {
                let (x, y) = (self.read(*a, i, *t), self.read(*b, j, *t));
                match (pick(&x, &by.path), pick(&y, &by.path)) {
                    (Some(V::Int(x)), Some(V::Int(y))) => {
                        let (x, y) = if by.down { (y, x) } else { (x, y) };
                        if by.strict { F::lt(x, y) } else { F::ge(y, x) }
                    }
                    _ => self.unknown(),
                }
            }
        }
    }
    /// De qué elementos salen estas letras, en el orden en que aparecen.
    fn grounds(&self, seen: &BTreeSet<u32>) -> Vec<(u32, Poly)> {
        let mut out: Vec<(u32, Poly)> = vec![];
        let mut todo: Vec<u32> = seen.iter().rev().copied().collect();
        while let Some(a) = todo.pop() {
            if let Some(h) = self.home.get(&a).filter(|h| !out.contains(h)) {
                out.push(h.clone());
                todo.push(h.0);
            }
        }
        out
    }
    /// Lo que dicen las afirmaciones sobre todos los elementos de los que salen en `p`.
    pub(super) fn about(&mut self, facts: &[F], p: &Poly) -> Vec<F> {
        let mut seen = BTreeSet::new();
        p.atoms(&mut seen);
        if !seen.iter().any(|a| self.home.contains_key(a)) {
            return vec![];
        }
        let known = self.claims(facts);
        // Lo que se cumple si la posición es buena: aquí se ha leído, luego lo es.
        self.instances(&[], &mut seen, &known, &mut BTreeSet::new()).into_iter().filter_map(|f| self.simplify(facts, f)).collect()
    }
    /// `no(posición buena) o lo demás`, sin lo primero si se sabe.
    fn simplify(&mut self, facts: &[F], f: F) -> Option<F> {
        let F::Or(v) = f else { return Some(f) };
        let mut left: Vec<F> = v.into_iter().filter(|f| !self.prove(facts, &f.not())).collect();
        if left.len() == 1 { left.pop() } else { None }
    }
    /// Lo que añaden a la pregunta las afirmaciones sobre todos los elementos: las que hablan de las
    /// listas que salen en ella, usadas en las posiciones que salen en ella.
    pub(super) fn instances(&mut self, got: &[F], seen: &mut BTreeSet<u32>, known: &Claims, used: &mut BTreeSet<(u32, Poly, Poly)>) -> Vec<F> {
        // Lo que se sepa de otros elementos de las mismas listas también cuenta.
        let g = self.grounds(seen);
        seen.extend(known.items.iter().filter(|a| g.iter().any(|g| g.0 == self.home[a].0)));
        let g = self.grounds(seen);
        let near = |s: &Self, q: &u32| s.quants[q].terms.iter().any(|t| g.iter().any(|g| g.0 == t.0));
        for q in &known.maybe {
            if !seen.contains(q) && near(self, q) {
                seen.insert(*q);
            }
        }
        let mut out = vec![];
        // Las que ya se saben se usan sin nombrarlas: así no traen su testigo a la pregunta.
        let mut qs: Vec<(u32, bool)> = known.sure.iter().filter(|q| near(self, q)).map(|q| (*q, true)).collect();
        qs.extend(seen.iter().filter(|a| self.quants.contains_key(a) && !known.sure.contains(a)).map(|q| (*q, false)));
        for (q, sure) in qs {
            let yes = on(q);
            if !sure && got.contains(&yes.not()) {
                continue;
            }
            let x = &self.quants[&q];
            let (kind, lo, hi, w) = (x.kind.clone(), x.lo.clone(), x.hi.clone(), x.w);
            let mut spots: Vec<(Poly, Poly)> = vec![];
            if let Kind::Pair { a, b, .. } = &*kind {
                let (a, b) = (self.whole(*a, &Poly::int(0)), self.whole(*b, &Poly::int(0)));
                for x in g.iter().filter(|x| x.0 == a.0) {
                    spots.extend(g.iter().filter(|y| y.0 == b.0).map(|y| (x.1.sub(&a.1), y.1.sub(&b.1))));
                }
            } else {
                for (id, p) in &x.terms {
                    // De p(w) = posición sale w.
                    let c = p.0.get(&vec![w]).copied().unwrap_or(Q::ZERO);
                    if c.d != 1 || c.n.abs() != 1 || p.0.keys().any(|m| m.len() > 1 && m.contains(&w)) {
                        continue;
                    }
                    let rest = p.plus(&Poly::atom(w), c.neg());
                    spots.extend(g.iter().filter(|g| g.0 == *id).map(|g| (g.1.sub(&rest).scale(c), Poly::int(0))));
                }
            }
            for (i, j) in spots {
                if out.len() > 80 || i.has(w) || !used.insert((q, i.clone(), j.clone())) {
                    continue;
                }
                let cached = self.quants[&q].done.get(&(i.clone(), j.clone())).cloned();
                let f = match cached {
                    Some(f) => f,
                    None => {
                        let mut or = vec![F::lt(&i, &lo), F::ge(&i, &hi)];
                        if let Kind::Pair { lo, hi, apart, skip, .. } = &*kind {
                            or.extend([F::lt(&j, lo), F::ge(&j, hi)]);
                            if *apart {
                                or.push(F::ge(&i, &j));
                            }
                            or.extend(skip.iter().map(|s| F::eq(&j, s)));
                        }
                        if !or.contains(&F::True) {
                            or.push(self.at_pos(&kind, &i, &j));
                        }
                        let f = Rc::new(F::any(or));
                        self.quants.get_mut(&q).unwrap().done.insert((i, j), f.clone());
                        f
                    }
                };
                if *f != F::True {
                    out.push(if sure { (*f).clone() } else { F::any([yes.not(), (*f).clone()]) });
                }
            }
        }
        // La misma posición escrita de dos maneras tiene lo mismo.
        for (n, (id, i)) in g.iter().enumerate().take(12) {
            for (o, j) in g[n + 1..].iter().take(12) {
                if id != o || i.sub(j).constant().is_some() || !used.insert((u32::MAX, i.clone(), j.clone().add(&Poly::atom(*id)))) {
                    continue;
                }
                let v = (self.memo.get(&Key::Elem(*id, i.clone())), self.memo.get(&Key::Elem(*id, j.clone())));
                if let (Some(a), Some(b)) = v {
                    let f = same(a, b);
                    if f != F::True {
                        out.push(F::any([F::lt(i, j), F::lt(j, i), f]));
                    }
                }
            }
        }
        out.iter().for_each(|f| f.atoms(seen));
        out
    }

    // ---- la biblioteca ----
    /// Operaciones que solo miran una lista.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn look(&mut self, d: &crate::parser::FnDecl, id: usize, args: &[(Mode, X)], (a, n): (u32, &Poly), rest: &[V], ret: Ty, st: &mut St) -> M<Option<Vec<Out>>> {
        let t = self.elem_type(&self.body.clone(), &args[0].1);
        let zero = Poly::int(0);
        let some = |v: V| Fl::Val(V::Make(0, vec![v]));
        let none = || Fl::Val(V::Make(1, vec![]));
        Ok(match (d.name, rest) {
            ("is_sorted", []) => {
                self.also(id);
                let f = match limits(&self.k(t)) {
                    Some(_) => {
                        let by = Order { path: vec![], down: false, strict: false };
                        self.claim(Kind::Pair { a, b: a, t, by, lo: zero.clone(), hi: n.clone(), apart: true, skip: None }, &zero, n)
                    }
                    None => self.unknown(),
                };
                Some(val(st.clone(), V::Bool(f)))
            }
            ("contains", [v]) if !self.custom("eq", t) => {
                self.also(id);
                let f = self.claim(Kind::Differs { id: a, t, v: v.clone() }, &zero, n).not();
                Some(val(st.clone(), V::Bool(f)))
            }
            ("index_of", [v]) if !self.custom("eq", t) => {
                self.also(id);
                let i = Poly::atom(self.atom());
                let (mut yes, mut no) = (st.clone(), st.clone());
                let kind = Kind::Differs { id: a, t, v: v.clone() };
                no.facts.push(self.claim(kind.clone(), &zero, n));
                let e = self.read(a, &i, t);
                yes.facts.extend([F::ge0(&i), F::lt(&i, n), self.equal(&e, v, t), self.claim(kind, &zero, &i)]);
                Some(vec![(yes, some(V::Int(i))), (no, none())])
            }
            ("all" | "any", [_]) => {
                let XK::Closure(c) = args[1].1.k else { return Ok(None) };
                let b = self.body.clone();
                let [(_, var)] = b.closures[c].params.as_slice() else { return Ok(None) };
                let every = d.name == "all";
                let Some(f) = self.over(Test::Closure(c), !every, *var, Some((a, t)), st, &zero, n) else { return Ok(None) };
                self.also(id);
                Some(val(st.clone(), V::Bool(if every { f } else { f.not() })))
            }
            ("min" | "max", []) if limits(&self.k(t)).is_some() => {
                self.also(id);
                let i = Poly::atom(self.atom());
                let (mut yes, mut no) = (st.clone(), st.clone());
                no.facts.push(F::eq0(n));
                let e = self.read(a, &i, t);
                let v = int(&e)?;
                yes.facts.extend([F::ge0(&i), F::lt(&i, n), self.claim(Kind::Bound { id: a, t, path: vec![], low: d.name == "min", v }, &zero, n)]);
                Some(vec![(yes, some(e)), (no, none())])
            }
            _ => {
                let _ = ret;
                None
            }
        })
    }
    /// Lo que se sabe de más tras una operación de la biblioteca: qué hay ahora en la lista y qué
    /// elemento ha devuelto. `v` son los valores de antes; `st` y `r`, el estado y el resultado.
    pub(super) fn refine(&mut self, d: &crate::parser::FnDecl, args: &[(Mode, X)], v: &[V], st: &mut St, r: &mut V) -> M<()> {
        let [V::Seq(a, n), rest @ ..] = v else { return Ok(()) };
        let of = self.t(&args[0].1);
        let of = self.strip(of);
        if of == STR || of == self.p.cx.string_ty() {
            return Ok(());
        }
        let (a, t) = (*a, self.elem_type(&self.body.clone(), &args[0].1));
        let last = n.plus_int(-1);
        // Cuánto mide ahora.
        let now = match self.peek(&args[0].1, st) {
            Ok(V::Seq(_, n)) => n,
            _ => return Ok(()),
        };
        let got = matches!(r, V::Make(0, x) if x.len() == 1);
        let new = match (d.name, rest) {
            ("get", [V::Int(i)]) if got => {
                *r = V::Make(0, vec![self.read(a, i, t)]);
                return Ok(());
            }
            ("first", []) if got => {
                *r = V::Make(0, vec![self.read(a, &Poly::int(0), t)]);
                return Ok(());
            }
            ("last", []) if got => {
                *r = V::Make(0, vec![self.read(a, &last, t)]);
                return Ok(());
            }
            ("swap", [V::Int(i), V::Int(j)]) => self.made(Def::Swap { old: a, i: i.clone(), j: j.clone() }, now),
            ("reverse", []) => self.made(Def::Reverse { old: a, last }, now),
            ("fill", [v]) => self.made(Def::Same(v.clone()), now),
            ("insert", [V::Int(i), v]) if self.is_list(of) => self.made(Def::Insert { old: a, at: i.clone(), v: v.clone() }, now),
            ("remove", [V::Int(i)]) if self.is_list(of) => {
                *r = self.read(a, i, t);
                self.made(Def::Remove { old: a, at: i.clone() }, now)
            }
            ("swap_remove", [V::Int(i)]) => {
                *r = self.read(a, i, t);
                let v = self.read(a, &last, t);
                let V::Seq(mid, _) = self.made(Def::Store { old: a, at: i.clone(), v }, n.clone()) else { unreachable!() };
                self.cut(mid, n, Poly::int(0), last)
            }
            ("pop", []) if got => {
                *r = V::Make(0, vec![self.read(a, &last, t)]);
                self.cut(a, n, Poly::int(0), last)
            }
            ("pop", []) => V::Seq(a, n.clone()),
            ("truncate", [V::Int(i)]) => {
                let inside = F::all([F::ge0(i), F::lt(i, n)]);
                st.facts.push(F::any([F::all([inside.not(), F::eq(&now, n)]), F::all([inside, F::eq(&now, i)])]));
                self.cut(a, n, Poly::int(0), now)
            }
            ("sort" | "sort_by" | "sort_by_key", _) => {
                let new = self.made(Def::Shuffle { old: a, n: n.clone() }, now);
                let by = match (d.name, rest) {
                    ("sort", _) => limits(&self.k(t)).map(|_| Order { path: vec![], down: false, strict: false }),
                    _ => self.order_of(&args[1].1, d.name == "sort_by", t, st),
                };
                if let (Some(by), V::Seq(b, _)) = (by, &new) {
                    let zero = Poly::int(0);
                    let f = self.claim(Kind::Pair { a: *b, b: *b, t, by, lo: zero.clone(), hi: n.clone(), apart: true, skip: None }, &zero, n);
                    st.facts.push(f);
                }
                new
            }
            _ => return Ok(()),
        };
        self.write(st, &args[0].1, new)
    }
    /// Por qué campo ordena `|a, b| a.x < b.x`, o `|a| a.x`.
    fn order_of(&mut self, f: &X, two: bool, t: Ty, st: &St) -> Option<Order> {
        let XK::Closure(c) = f.k else { return None };
        let b = self.body.clone();
        let mut vars = st.vars.clone();
        let mut nums = vec![];
        for (_, l) in &b.closures[c].params {
            let v = self.fresh(t);
            let mut n = vec![];
            numbers_in(&v, &mut vec![], &mut n);
            nums.push(n);
            vars.insert(*l, v);
        }
        let path = |n: &[(Vec<u32>, Poly)], p: &Poly| n.iter().find(|n| n.1 == *p).map(|n| n.0.clone());
        if !two {
            let V::Int(p) = self.value(&b, &b.closures[c].body, &vars)? else { return None };
            return Some(Order { path: path(&nums[0], &p)?, down: false, strict: false });
        }
        let f = self.formula(&b, &b.closures[c].body, vars).ok()?;
        for (i, (path, x)) in nums[0].iter().enumerate() {
            let y = &nums[1].get(i)?.1;
            for down in [false, true] {
                if f == if down { F::lt(y, x) } else { F::lt(x, y) } {
                    return Some(Order { path: path.clone(), down, strict: false });
                }
            }
        }
        None
    }
    /// ¿Se comparan los `t` parte por parte, y cada uno es igual a sí mismo?
    pub(super) fn plain(&mut self, t: Ty) -> bool {
        let (mut seen, mut todo) = (BTreeSet::new(), vec![t]);
        while let Some(t) = todo.pop() {
            let t = self.strip(t);
            if !seen.insert(t) || t == self.p.cx.string_ty() {
                continue;
            }
            match self.k(t) {
                K::Int(..) | K::Bool | K::Char | K::Str => {}
                K::Slice(a) => todo.push(a),
                K::Adt(_, a) if self.is_list(t) => todo.extend(a),
                K::Tuple(_) | K::Adt(..) if self.p.cx.user_method(t, "eq").is_none() => todo.extend(self.p.cx.fields(t).iter().flatten()),
                _ => return false,
            }
        }
        true
    }

    // ---- igualdad ----
    /// ¿Son iguales dos valores de tipo `t`, si nadie ha escrito su propio `==`?
    pub(super) fn equal(&mut self, a: &V, b: &V, t: Ty) -> F {
        let t = self.strip(t);
        if matches!(a, V::Make(..)) && self.p.cx.user_method(t, "eq").is_some() {
            return self.unknown();
        }
        match (a, b) {
            (V::Int(a), V::Int(b)) => F::eq(a, b),
            (V::Bool(_), V::Bool(_)) => same(a, b),
            (V::Seq(x, n), V::Seq(y, m)) => {
                if !self.plain(t) {
                    return self.unknown();
                }
                if x == y {
                    return F::eq(n, m);
                }
                let long = F::eq(n, m);
                match self.k(t) {
                    K::Slice(e) => F::all([long, self.claim(Kind::Equal { a: *x, b: *y, t: e }, &Poly::int(0), n)]),
                    K::Adt(_, e) if self.is_list(t) => F::all([long, self.claim(Kind::Equal { a: *x, b: *y, t: e[0] }, &Poly::int(0), n)]),
                    _ => {
                        let (p, new) = self.number(Key::Text2(*x.min(y), *x.max(y)));
                        let yes = F::ge0(&p.plus_int(-1));
                        if let Some(a) = new {
                            self.axiom(&[a], within(&p, (0, 1)));
                            self.axiom(&[a], F::any([yes.not(), long]));
                        }
                        yes
                    }
                }
            }
            (V::Make(k, _), V::Make(n, _)) if k != n => F::False,
            (V::Make(k, x), V::Make(_, y)) => {
                let ts = self.p.cx.fields(t).get(*k as usize).cloned().unwrap_or_default();
                if ts.len() != x.len() || x.len() != y.len() {
                    return self.unknown();
                }
                let v: Vec<F> = x.iter().zip(y).zip(ts).map(|((a, b), t)| self.equal(a, b, t)).collect();
                F::all(v)
            }
            _ => self.unknown(),
        }
    }

    // ---- pistas para los bucles ----
    /// Los `all` y `any` que hay en `x`, también dentro de las funciones que solo miran.
    pub(super) fn find_models(&mut self, b: &Rc<Body>, x: &X, names: &BTreeMap<u32, u32>, deep: u32, out: &mut Vec<Model1>) {
        if let XK::Quant(any, run) = &x.k {
            out.push(Model1 { body: b.clone(), any: *any, run: run.clone(), names: names.clone() });
        }
        if let XK::Call { fid, targs, args } = &x.k {
            let d = self.p.cx.fns[*fid].clone();
            if d.is_std {
                self.mixed |= d.name == "same_items";
                let by = Order { path: vec![], down: false, strict: false };
                if d.name == "is_sorted" && !self.orders.contains(&by) {
                    self.orders.push(by);
                }
            }
            if let (false, true, true, Some(_)) = (d.is_std, deep < 3, d.c.is_none(), &d.body) {
                let id = self.p.callee(b, *fid, targs);
                if let Some(c) = body_of(self.p, id) {
                    let mut own = BTreeMap::new();
                    for ((_, l), (_, a)) in c.params.iter().zip(args) {
                        let mut a = a;
                        while let XK::Deref(i) | XK::AddrOf(i) | XK::ToView(i) = &a.k {
                            a = i;
                        }
                        if let XK::Local(v) = a.k {
                            if let Some(v) = names.get(&v) {
                                own.insert(*l, *v);
                            }
                        }
                    }
                    // Lo que pide habrá que tenerlo al llamarla.
                    for x in c.requires.iter().chain([&c.root]) {
                        self.find_models(&c, x, &own, deep + 1, out);
                    }
                }
            }
        }
        let mut kids_ = vec![];
        kids(x, &mut |k| kids_.push(k));
        for k in kids_ {
            self.find_models(b, k, names, deep, out);
        }
    }
    /// Listas de números (o de struct con números) que hay en las variables que cambia el bucle.
    fn seqs(&mut self, l: u32, v: &V, t: Ty, path: &mut Vec<u32>, out: &mut Vec<(Place, Ty, u32, Poly)>) {
        let t = self.strip(t);
        match (v, self.k(t)) {
            (V::Seq(id, n), k) => {
                let e = match k {
                    K::Slice(e) => e,
                    K::Adt(_, a) if self.is_list(t) => a[0],
                    _ => return,
                };
                out.push((Place(l, path.clone()), e, *id, n.clone()));
            }
            (V::Make(0, fs), K::Tuple(_) | K::Adt(..)) => {
                let ts = self.p.cx.fields(t).first().cloned().unwrap_or_default();
                for (i, (f, t)) in fs.iter().zip(ts).enumerate() {
                    path.push(i as u32);
                    self.seqs(l, f, t, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
    /// Lo que afirma `g` cuando las variables valen `vars`; None si ahí no se puede decir. `sub` da
    /// el valor de cada número.
    pub(super) fn guess(&mut self, g: &Guess, sub: &mut dyn FnMut(&mut Self, &Poly) -> Option<Poly>, vars: &BTreeMap<u32, V>) -> Option<F> {
        Some(match g {
            Guess::Code(i, map, lo, hi, some) => {
                let m = self.models1[*i].clone();
                let env: BTreeMap<u32, V> = map.iter().map(|(a, b)| Some((*a, vars.get(b)?.clone()))).collect::<Option<_>>()?;
                let p = parts(&m.run);
                let each = match p.over {
                    Ok(_) => None,
                    Err(l) => match self.value(&m.body, l, &env)? {
                        V::Seq(id, _) => Some((id, self.elem_type(&m.body, l))),
                        _ => return None,
                    },
                };
                let (lo, hi) = (sub(self, lo)?, sub(self, hi)?);
                // De un `any` a medias se afirma lo contrario: que aún no ha aparecido.
                let f = self.claim(Kind::Code { body: m.body.clone(), test: Test::Run(m.run.clone()), neg: true, defined: false, var: p.var, each, env }, &lo, &hi);
                if *some { f.not() } else { f }
            }
            Guess::Bound { at, t, path, low, v, lo, hi } => {
                let (id, v, lo, hi) = (at.seq(vars)?, sub(self, v)?, sub(self, lo)?, sub(self, hi)?);
                self.claim(Kind::Bound { id, t: *t, path: path.clone(), low: *low, v }, &lo, &hi)
            }
            Guess::Pair { a, b, t, by, alo, ahi, lo, hi, apart, skip } => {
                let (a, b, alo, ahi, lo, hi) = (a.seq(vars)?, b.seq(vars)?, sub(self, alo)?, sub(self, ahi)?, sub(self, lo)?, sub(self, hi)?);
                let skip = match skip {
                    Some(s) => Some(sub(self, s)?),
                    None => None,
                };
                self.claim(Kind::Pair { a, b, t: *t, by: by.clone(), lo, hi, apart: *apart, skip }, &alo, &ahi)
            }
            Guess::Equal { at, id, t, lo, hi } => {
                let (a, lo, hi) = (at.seq(vars)?, sub(self, lo)?, sub(self, hi)?);
                self.claim(Kind::Equal { a, b: *id, t: *t }, &lo, &hi)
            }
            Guess::Bag { at, id } => {
                let a = at.seq(vars)?;
                F::eq(&self.bag(a), &self.bag(*id))
            }
        })
    }
    pub(super) fn elem_type(&mut self, b: &Rc<Body>, x: &X) -> Ty {
        let t = b.t(&mut self.p.cx, x.ty);
        let t = self.strip(t);
        match self.k(t) {
            K::Slice(e) => e,
            K::Adt(_, a) if !a.is_empty() => a[0],
            _ => t,
        }
    }
    /// Valor de una expresión de un contrato, si es uno solo.
    pub(super) fn value(&mut self, b: &Rc<Body>, x: &X, vars: &BTreeMap<u32, V>) -> Option<V> {
        let was = std::mem::replace(&mut self.body, b.clone());
        self.spec += 1;
        let r = self.eval(x, St { vars: vars.clone(), facts: vec![] });
        self.spec -= 1;
        self.body = was;
        // Con más de un camino no hay un solo valor.
        match r.ok()?.as_slice() {
            [(_, Fl::Val(v))] => Some(v.clone()),
            _ => None,
        }
    }
    /// Un `all` o `any` escrito en el programa.
    pub(super) fn quantifier(&mut self, any_: bool, run: &Rc<X>, st: St) -> M<Vec<Out>> {
        let p = parts(run);
        let b = self.body.clone();
        let xs: Vec<&X> = match p.over {
            Ok((lo, hi, _)) => vec![lo, hi],
            Err(l) => vec![l],
        };
        let elem = p.over.err().map(|l| self.elem_type(&b, l));
        self.each(&xs, st, &mut |s, mut st, v| {
            let (lo, hi, each) = match (&p.over, v.as_slice()) {
                (Ok((_, _, incl)), [V::Int(lo), V::Int(hi)]) => (lo.clone(), hi.plus_int(*incl as i128), None),
                (Err(_), [V::Seq(id, n)]) => (Poly::int(0), n.clone(), Some((*id, elem.unwrap()))),
                _ => return Err("recorre algo que no sigo"),
            };
            if s.spec == 0 {
                // Qué podría pararlo: una vez con una posición cualquiera vale por todas.
                let i = Poly::atom(s.atom());
                let mut one = st.clone();
                one.facts.extend([F::ge(&i, &lo), F::lt(&i, &hi)]);
                let v = match each {
                    Some((id, t)) => s.read(id, &i, t),
                    None => V::Int(i),
                };
                one.vars.insert(p.var, v);
                s.eval(p.test, one)?;
            }
            let f = s.over(Test::Run(run.clone()), true, p.var, each, &mut st, &lo, &hi).ok_or("un all o un any cambia algo")?;
            Ok(val(st, V::Bool(if any_ { f.not() } else { f })))
        })
    }
    /// «Todos cumplen `test`» (o ninguno, con `neg`), con las variables de ahora. None si al
    /// calcularlo cambia algo.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn over(&mut self, test: Test, neg: bool, var: u32, each: Option<(u32, Ty)>, st: &mut St, lo: &Poly, hi: &Poly) -> Option<F> {
        let body = self.body.clone();
        let x = match &test {
            Test::Run(x) => parts(x).test,
            Test::Closure(i) => &body.closures[*i].body,
        };
        let mut touched = BTreeSet::new();
        assigned(&body, x, &mut touched);
        if touched.iter().any(|l| st.vars.contains_key(l)) || any(x, &mut |x| matches!(x.k, XK::Return(_))) {
            return None;
        }
        let env: BTreeMap<u32, V> = used(&body, x).into_iter().filter(|l| *l != var).filter_map(|l| Some((l, st.vars.get(&l)?.clone()))).collect();
        if self.defined {
            let f = self.claim(Kind::Code { body: body.clone(), test: test.clone(), neg: false, defined: true, var, each, env: env.clone() }, lo, hi);
            st.facts.push(f);
        }
        Some(self.claim(Kind::Code { body, test, neg, defined: false, var, each, env }, lo, hi))
    }

    /// Afirmaciones sobre todos los elementos que merece la pena probar en este bucle.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn guesses(&mut self, l: &Lp, body: &X, st: &St, mid: &St, k: &Poly, live: &[(u32, String, Poly)], bounds: &[Poly], shapes: &[(u32, V)]) -> Vec<Guess> {
        let mut out = vec![];
        // Dentro de otra función, solo si se sigue como si estuviera escrita en la que se demuestra.
        let guided = matches!((self.frames.as_slice(), self.nested.len()), ([_], 2));
        if self.inside || self.nested.len() > 1 && !guided {
            return out;
        }
        let top = self.frames.last().map_or(self.body.clone(), |f| f.body.clone());
        let out_of = if guided { OUTER } else { 0 };
        let zero = Poly::int(0);
        // Sitios por los que podría ir el bucle.
        let at = match l {
            Lp::Range(_, lo, ..) => Some(lo.add(k)),
            Lp::Each(..) => Some(k.clone()),
            _ => None,
        };
        let mut spots: Vec<Poly> = vec![];
        let add = |p: Poly, v: &mut Vec<Poly>| {
            if !v.contains(&p) {
                v.push(p)
            }
        };
        let ints: Vec<Poly> = live.iter().filter(|l| !l.1.ends_with(".len()")).map(|l| Poly::atom(l.0)).collect();
        for p in at.iter().chain(ints.iter().take(4)) {
            add(p.clone(), &mut spots);
            add(p.plus_int(1), &mut spots);
        }
        // Una lista que se va llenando, hasta donde llega.
        if let Lp::While(..) | Lp::Loop(_) = l {
            for (v, _) in shapes {
                if let Some(V::Seq(_, n)) = mid.vars.get(v) {
                    add(n.clone(), &mut spots);
                }
            }
        }
        let moving = spots.clone();
        // Y los límites que escribe el propio programa.
        let (b, mut written, mut vars) = (self.body.clone(), vec![], mid.vars.clone());
        if let (Lp::Range(v, ..), Some(at)) = (l, &at) {
            vars.insert(*v, V::Int(at.clone()));
        }
        any(body, &mut |x| {
            let mut one = |x: &X| {
                if let Some(V::Int(p)) = self.value(&b, x, &vars) {
                    written.push(p);
                }
            };
            match &x.k {
                XK::ForRange { lo, hi, .. } => [lo, hi].into_iter().for_each(|x| one(x)),
                XK::SliceRange(_, lo, hi, _) => lo.iter().chain(hi).for_each(|x| one(x)),
                _ => {}
            }
            false
        });
        if let Lp::Range(_, lo, hi, _) = l {
            written.extend([hi.clone(), lo.clone()]);
        }
        for p in written.iter().filter(|p| p.constant().is_none()).take(6) {
            add(p.clone(), &mut spots);
            add(p.plus_int(1), &mut spots);
        }
        for p in bounds.iter().skip(1).take(4) {
            add(p.clone(), &mut spots);
            add(p.plus_int(1), &mut spots);
        }
        // Tramos entre dos sitios que se mueven.
        let stops: Vec<&Poly> = at.iter().chain(ints.iter().take(3)).collect();
        let mut spans: Vec<(Poly, Poly)> = vec![];
        for a in &stops {
            for b in stops.iter().filter(|b| *b != a) {
                spans.extend([((*a).clone(), (*b).clone()), ((*a).clone(), b.plus_int(1))]);
            }
        }
        // Lo que se promete, a medio hacer.
        for i in 0..self.models1.len().min(6) {
            let m = self.models1[i].clone();
            let p = parts(&m.run);
            let mut maps: Vec<Vec<(u32, u32)>> = vec![vec![]];
            for v in used(&m.body, &m.run) {
                // Algo que aquí no tiene nombre.
                let Some(main) = m.names.get(&v).copied() else {
                    maps.clear();
                    break;
                };
                let who: Vec<u32> = if Some(main) == top.result {
                    let t = self.strip(top.locals[main as usize].ty);
                    let of = |s: &Self, l: u32| s.strip(s.body.locals[l as usize].ty);
                    mid.vars.range(..OUTER).map(|v| *v.0).filter(|l| of(self, *l) == t).collect()
                } else if mid.vars.contains_key(&(main + out_of)) {
                    vec![main + out_of]
                } else {
                    vec![]
                };
                maps = maps.iter().flat_map(|m| who.iter().map(move |w| [m.clone(), vec![(v, *w)]].concat())).take(6).collect();
            }
            for map in maps {
                let env: BTreeMap<u32, V> = map.iter().map(|(a, b)| (*a, mid.vars[b].clone())).collect();
                let (lo, hi) = match p.over {
                    Ok((lo, hi, incl)) => match (self.value(&m.body, lo, &env), self.value(&m.body, hi, &env)) {
                        (Some(V::Int(l)), Some(V::Int(h))) => (l, h.plus_int(incl as i128)),
                        _ => continue,
                    },
                    Err(x) => match self.value(&m.body, x, &env) {
                        Some(V::Seq(_, n)) => (zero.clone(), n),
                        _ => continue,
                    },
                };
                let moves = map.iter().any(|(_, b)| shapes.iter().any(|s| s.0 == *b));
                for some in [false, true].into_iter().take(1 + m.any as usize) {
                    if moves {
                        out.push(Guess::Code(i, map.clone(), lo.clone(), hi.clone(), some));
                    }
                    for s in if moves { &spots } else { &moving } {
                        out.push(Guess::Code(i, map.clone(), lo.clone(), s.clone(), some));
                        out.push(Guess::Code(i, map.clone(), s.clone(), hi.clone(), some));
                    }
                    for (a, b) in spans.iter().filter(|_| !some) {
                        out.push(Guess::Code(i, map.clone(), a.clone(), b.clone(), false));
                    }
                }
            }
        }
        // Las listas que cambian.
        let mut lists = vec![];
        for (v, _) in shapes {
            if let Some(x) = mid.vars.get(v).cloned() {
                self.seqs(*v, &x, self.body.locals[*v as usize].ty, &mut vec![], &mut lists);
            }
        }
        let ask = !self.models1.is_empty() || self.mixed;
        let mut still = vec![];
        if !self.orders.is_empty() || !lists.is_empty() {
            for (v, x) in mid.vars.range(..OUTER) {
                if !shapes.iter().any(|s| s.0 == *v) && !self.body.locals[*v as usize].name.starts_with('$') {
                    self.seqs(*v, x, self.body.locals[*v as usize].ty, &mut vec![], &mut still);
                }
            }
        }
        // El menor (o el mayor) de los vistos: el bucle solo guarda en qué posición está.
        let still_too: Vec<_> = lists.iter().chain(&still).cloned().collect();
        for (place, t, id, n) in &still_too {
            let mut nums = vec![];
            let sample = self.read(*id, k, *t);
            numbers_in(&sample, &mut vec![], &mut nums);
            for by in self.orders.iter().filter(|by| nums.iter().any(|x| x.0 == by.path)) {
                // Hasta dónde llegan los que van antes que un valor suelto.
                for v in bounds.iter().skip(1).take(4) {
                    for h in ints.iter().take(2) {
                        let bound = |low: bool, lo: &Poly, hi: &Poly| Guess::Bound { at: place.clone(), t: *t, path: by.path.clone(), low, v: v.clone(), lo: lo.clone(), hi: hi.clone() };
                        out.extend([bound(by.down, &zero, h), bound(!by.down, h, n), bound(!by.down, &h.plus_int(1), n)]);
                    }
                }
                for h in &ints {
                    let one = h.plus_int(1);
                    let pair = |alo: &Poly, ahi: &Poly, lo: &Poly, hi: &Poly| Guess::Pair {
                        a: place.clone(),
                        b: place.clone(),
                        t: *t,
                        by: by.clone(),
                        alo: alo.clone(),
                        ahi: ahi.clone(),
                        lo: lo.clone(),
                        hi: hi.clone(),
                        apart: false,
                        skip: None,
                    };
                    // Empezar donde acaba una lista no diría nada.
                    let end = |s: &Poly| still_too.iter().any(|l| s.sub(&l.3).as_int().is_some());
                    for s in at.iter().chain(&ints).filter(|s| *s != h) {
                        for from in [&zero].into_iter().chain(spots.iter().filter(|s| !moving.contains(s) && !end(s)).take(4)) {
                            out.push(pair(h, &one, from, s));
                            out.push(pair(from, s, h, &one));
                        }
                    }
                }
            }
        }
        for (place, t, id, n) in &lists {
            let now = place.seq(&st.vars);
            if let (Some(old), true) = (now, ask) {
                if self.mixed {
                    out.push(Guess::Bag { at: place.clone(), id: old });
                }
                // Lo que el bucle aún no ha tocado, o ya no toca.
                for s in &moving {
                    out.push(Guess::Equal { at: place.clone(), id: old, t: *t, lo: s.clone(), hi: n.clone() });
                    out.push(Guess::Equal { at: place.clone(), id: old, t: *t, lo: zero.clone(), hi: s.clone() });
                }
                for (a, b) in &spans {
                    out.push(Guess::Equal { at: place.clone(), id: old, t: *t, lo: a.clone(), hi: b.clone() });
                }
            }
            // Una copia a medias de otra.
            for (_, _, other, _) in still.iter().filter(|o| o.1 == *t).take(3) {
                out.push(Guess::Equal { at: place.clone(), id: *other, t: *t, lo: zero.clone(), hi: n.clone() });
            }
            let sample = self.read(*id, k, *t);
            let mut nums = vec![];
            numbers_in(&sample, &mut vec![], &mut nums);
            // Entre qué valores están sus números.
            if self.reads {
                for (path, _) in nums.iter().take(2) {
                    let mut one = |low: bool, v: Poly| out.push(Guess::Bound { at: place.clone(), t: *t, path: path.clone(), low, v, lo: zero.clone(), hi: n.clone() });
                    one(true, zero.clone());
                    for b in bounds.iter().take(4) {
                        one(false, b.clone());
                        one(false, b.plus_int(-1));
                    }
                }
            }
            for by in self.orders.clone() {
                if !nums.iter().any(|x| x.0 == by.path) {
                    continue;
                }
                let pair = |alo: &Poly, ahi: &Poly, lo: &Poly, hi: &Poly, apart: bool, skip: Option<Poly>| Guess::Pair {
                    a: place.clone(),
                    b: place.clone(),
                    t: *t,
                    by: by.clone(),
                    alo: alo.clone(),
                    ahi: ahi.clone(),
                    lo: lo.clone(),
                    hi: hi.clone(),
                    apart,
                    skip,
                };
                out.push(pair(&zero, n, &zero, n, true, None));
                for s in &spots {
                    out.push(pair(&zero, s, &zero, s, true, None));
                    out.push(pair(&zero, s, s, n, false, None));
                    out.push(pair(s, n, s, n, true, None));
                }
                for h in &ints {
                    // Todo en orden menos uno, que está buscando su sitio.
                    for s in spots.iter().chain([n]).filter(|s| !moving.contains(s)) {
                        out.push(pair(&zero, s, &zero, s, true, Some(h.clone())));
                    }
                }
                if let Some(j) = &at {
                    // El que se va llevando hacia el final.
                    out.push(pair(&zero, j, j, &j.plus_int(1), false, None));
                }
                // Un valor suelto que irá en el hueco.
                for v in bounds.iter().skip(1).take(5) {
                    for h in &ints {
                        for s in spots.iter().filter(|s| !moving.contains(s)) {
                            out.push(Guess::Bound { at: place.clone(), t: *t, path: by.path.clone(), low: !by.down, v: v.clone(), lo: h.plus_int(1), hi: s.clone() });
                        }
                    }
                }
                // Al mezclar: todo lo puesto va antes que lo que queda en las otras.
                for (other, _, _, m) in still.iter().filter(|o| o.1 == *t).take(3) {
                    for s in ints.iter().chain(bounds.iter().take(6)).filter(|s| *s != m) {
                        out.push(Guess::Pair { a: place.clone(), b: other.clone(), t: *t, by: by.clone(), alo: zero.clone(), ahi: n.clone(), lo: s.clone(), hi: m.clone(), apart: false, skip: None });
                    }
                }
            }
        }
        out
    }
}
