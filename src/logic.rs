//! Las matemáticas de `fragua prove`: polinomios exactos y un buscador de contradicciones.
//!
//! Para demostrar algo se supone lo contrario y se busca un absurdo. `refute` solo dice
//! «sí» cuando lo ha encontrado; ante la duda (o si un número se hace enorme) dice «no».
//! Todos los átomos son números enteros sin límite de tamaño.
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    /// El último punto que cumplía todas las desigualdades a la vez.
    static POINT: std::cell::RefCell<Vec<(u32, i128)>> = const { std::cell::RefCell::new(vec![]) };
    /// Algún cálculo no ha cabido: lo que salga de él no vale.
    static LOST: Cell<bool> = const { Cell::new(false) };
}
fn keep(v: Option<i128>) -> i128 {
    v.unwrap_or_else(|| {
        LOST.set(true);
        0
    })
}
/// Ejecuta `f`; None si algún número no ha cabido.
pub fn exact<T>(f: impl FnOnce() -> T) -> Option<T> {
    let was = LOST.replace(false);
    let r = f();
    let bad = LOST.replace(was);
    (!bad).then_some(r)
}
fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.unsigned_abs(), b.unsigned_abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    keep(i128::try_from(a).ok())
}

/// Fracción reducida, con denominador positivo.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub struct Q {
    pub n: i128,
    pub d: i128,
}
impl Q {
    pub const ZERO: Q = Q { n: 0, d: 1 };
    pub const ONE: Q = Q { n: 1, d: 1 };
    pub fn new(n: i128, d: i128) -> Q {
        let g = gcd(n, d).max(1) * if d < 0 { -1 } else { 1 };
        Q { n: n / g, d: (d / g).max(1) }
    }
    pub fn add(self, o: Q) -> Q {
        if self.d == 1 && o.d == 1 {
            return Q { n: keep(self.n.checked_add(o.n)), d: 1 };
        }
        let a = keep(self.n.checked_mul(o.d));
        let b = keep(o.n.checked_mul(self.d));
        Q::new(keep(a.checked_add(b)), keep(self.d.checked_mul(o.d)))
    }
    pub fn neg(self) -> Q {
        Q { n: keep(self.n.checked_neg()), d: self.d }
    }
    pub fn mul(self, o: Q) -> Q {
        if self.d == 1 && o.d == 1 {
            return Q { n: keep(self.n.checked_mul(o.n)), d: 1 };
        }
        // Reducir antes en cruz evita números enormes.
        let (g, h) = (gcd(self.n, o.d).max(1), gcd(o.n, self.d).max(1));
        Q { n: keep((self.n / g).checked_mul(o.n / h)), d: keep((self.d / h).checked_mul(o.d / g)).max(1) }
    }
    pub fn inv(self) -> Q {
        if self.n < 0 { Q { n: -self.d, d: keep(self.n.checked_neg()) } } else { Q { n: self.d, d: self.n } }
    }
}

pub type Span = (Option<Q>, Option<Q>);
/// Producto de átomos, en orden; vacío es la parte sin letras.
pub type Mono = Vec<u32>;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Default, Hash)]
pub struct Poly(pub BTreeMap<Mono, Q>);
impl Poly {
    pub fn int(n: i128) -> Poly {
        Poly::term(vec![], Q { n, d: 1 })
    }
    pub fn atom(a: u32) -> Poly {
        Poly::term(vec![a], Q::ONE)
    }
    pub fn term(m: Mono, c: Q) -> Poly {
        let mut p = Poly::default();
        p.put(m, c);
        p
    }
    fn put(&mut self, m: Mono, c: Q) {
        use std::collections::btree_map::Entry::*;
        if c.n == 0 {
            return;
        }
        match self.0.entry(m) {
            Vacant(e) => {
                e.insert(c);
            }
            Occupied(mut e) => {
                let s = e.get().add(c);
                if s.n == 0 {
                    e.remove();
                } else {
                    *e.get_mut() = s;
                }
            }
        }
    }
    pub fn plus(&self, o: &Poly, k: Q) -> Poly {
        let mut r = self.clone();
        for (m, c) in &o.0 {
            r.put(m.clone(), c.mul(k));
        }
        r
    }
    pub fn add(&self, o: &Poly) -> Poly {
        self.plus(o, Q::ONE)
    }
    pub fn sub(&self, o: &Poly) -> Poly {
        self.plus(o, Q::ONE.neg())
    }
    pub fn plus_int(&self, n: i128) -> Poly {
        self.add(&Poly::int(n))
    }
    pub fn scale(&self, k: Q) -> Poly {
        Poly::default().plus(self, k)
    }
    pub fn mul(&self, o: &Poly) -> Poly {
        let mut r = Poly::default();
        for (m, c) in &self.0 {
            for (n, d) in &o.0 {
                let mut x = m.clone();
                x.extend(n);
                x.sort_unstable();
                r.put(x, c.mul(*d));
            }
        }
        r
    }
    pub fn constant(&self) -> Option<Q> {
        match self.0.len() {
            0 => Some(Q::ZERO),
            1 => self.0.get(&vec![]).copied(),
            _ => None,
        }
    }
    pub fn as_int(&self) -> Option<i128> {
        self.constant().filter(|c| c.d == 1).map(|c| c.n)
    }
    pub fn atoms(&self, out: &mut BTreeSet<u32>) {
        self.0.keys().for_each(|m| out.extend(m));
    }
    pub fn has(&self, a: u32) -> bool {
        self.0.keys().any(|m| m.contains(&a))
    }
    /// Entre qué valores está si cada letra está entre los suyos. None: sin límite.
    pub fn span(&self, of: &dyn Fn(u32) -> Span) -> Span {
        let times = |a: Span, b: Span| -> Span {
            // Solo hace falta lo que tiene los dos extremos o no baja de cero.
            match (a, b) {
                ((Some(a), Some(b)), (Some(c), Some(d))) => {
                    let v = [a.mul(c), a.mul(d), b.mul(c), b.mul(d)];
                    let less = |x: &Q, y: &Q| if x.add(y.neg()).n < 0 { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater };
                    (v.into_iter().min_by(less), v.into_iter().max_by(less))
                }
                ((Some(a), _), (Some(c), _)) if a.n >= 0 && c.n >= 0 => (Some(a.mul(c)), None),
                _ => (None, None),
            }
        };
        let mut r = (Some(Q::ZERO), Some(Q::ZERO));
        for (m, c) in &self.0 {
            let mut t = (Some(Q::ONE), Some(Q::ONE));
            let mut i = 0;
            while i < m.len() {
                let e = m[i..].iter().take_while(|a| **a == m[i]).count();
                let one = of(m[i]);
                let mut p = one;
                (1..e).for_each(|_| p = times(p, one));
                if e % 2 == 0 && p.0.is_none_or(|l| l.n < 0) {
                    p.0 = Some(Q::ZERO);
                }
                t = times(t, p);
                i += e;
            }
            let (l, h) = if c.n < 0 { (t.1, t.0) } else { t };
            r = (r.0.zip(l).map(|(a, b)| a.add(b.mul(*c))), r.1.zip(h).map(|(a, b)| a.add(b.mul(*c))));
        }
        r
    }
    fn degree(&self) -> usize {
        self.0.keys().map(|m| m.len()).max().unwrap_or(0)
    }
    /// Sustituye varios átomos a la vez.
    pub fn subst(&self, f: &dyn Fn(u32) -> Option<Poly>) -> Poly {
        let mut r = Poly::default();
        for (m, c) in &self.0 {
            let mut left = vec![];
            let mut t = Poly::term(vec![], *c);
            for a in m {
                match f(*a) {
                    Some(p) => t = t.mul(&p),
                    None => left.push(*a),
                }
            }
            r = r.add(&if left.is_empty() { t } else { t.mul(&Poly::term(left, Q::ONE)) });
        }
        r
    }
    /// Coeficientes enteros sin divisor común. Devuelve también si la parte sin letras
    /// ha dejado de ser entera al dividir (y la redondea hacia abajo).
    fn primitive(&self) -> (Poly, bool) {
        let mut l = 1i128;
        for c in self.0.values() {
            l = keep((l / gcd(l, c.d).max(1)).checked_mul(c.d)).max(1);
        }
        let mut g = 0;
        for (m, c) in &self.0 {
            if !m.is_empty() {
                g = gcd(g, keep(c.n.checked_mul(l / c.d)));
            }
        }
        let g = g.max(1);
        let mut frac = false;
        let mut r = Poly::default();
        for (m, c) in &self.0 {
            let n = keep(c.n.checked_mul(l / c.d));
            frac |= n % g != 0;
            r.put(m.clone(), Q { n: n.div_euclid(g), d: 1 });
        }
        (r, frac)
    }
}

/// Una afirmación. No hay «no es igual»: se escribe como «mayor o menor».
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Debug, Hash)]
pub enum F {
    True,
    False,
    /// El polinomio es >= 0.
    Ge(Poly),
    /// El polinomio es 0.
    Eq(Poly),
    And(Vec<F>),
    Or(Vec<F>),
}
impl F {
    pub fn ge(a: &Poly, b: &Poly) -> F {
        F::ge0(&a.sub(b))
    }
    pub fn lt(a: &Poly, b: &Poly) -> F {
        F::ge0(&b.sub(a).plus_int(-1))
    }
    pub fn ge0(p: &Poly) -> F {
        let p = p.primitive().0;
        match p.constant() {
            Some(c) if c.n >= 0 => F::True,
            Some(_) => F::False,
            None => F::Ge(p),
        }
    }
    pub fn eq0(p: &Poly) -> F {
        let (p, frac) = p.primitive();
        match p.constant() {
            _ if frac => F::False,
            Some(c) if c.n == 0 => F::True,
            Some(_) => F::False,
            None => F::Eq(p),
        }
    }
    pub fn eq(a: &Poly, b: &Poly) -> F {
        F::eq0(&a.sub(b))
    }
    pub fn all(v: impl IntoIterator<Item = F>) -> F {
        let mut r = vec![];
        for f in v {
            match f {
                F::True => {}
                F::False => return F::False,
                F::And(w) => r.extend(w),
                f => r.push(f),
            }
        }
        match r.len() {
            0 => F::True,
            1 => r.pop().unwrap(),
            _ => F::And(r),
        }
    }
    pub fn any(v: impl IntoIterator<Item = F>) -> F {
        let mut r: Vec<F> = vec![];
        for f in v {
            match f {
                F::False => {}
                F::True => return F::True,
                F::Or(w) => r.extend(w),
                f => r.push(f),
            }
        }
        r.dedup();
        match r.len() {
            0 => F::False,
            1 => r.pop().unwrap(),
            _ => F::Or(r),
        }
    }
    pub fn not(&self) -> F {
        match self {
            F::True => F::False,
            F::False => F::True,
            F::Ge(p) => F::ge0(&p.scale(Q::ONE.neg()).plus_int(-1)),
            F::Eq(p) => F::any([F::ge0(&p.plus_int(-1)), F::ge0(&p.scale(Q::ONE.neg()).plus_int(-1))]),
            F::And(v) => F::any(v.iter().map(F::not)),
            F::Or(v) => F::all(v.iter().map(F::not)),
        }
    }
    pub fn subst(&self, f: &dyn Fn(u32) -> Option<Poly>) -> F {
        match self {
            F::Ge(p) => F::ge0(&p.subst(f)),
            F::Eq(p) => F::eq0(&p.subst(f)),
            F::And(v) => F::all(v.iter().map(|x| x.subst(f))),
            F::Or(v) => F::any(v.iter().map(|x| x.subst(f))),
            f => f.clone(),
        }
    }
    /// Cambia los nombres de las letras sin cambiar su orden.
    pub fn rename(&self, to: &std::collections::HashMap<u32, u32>) -> F {
        let poly = |p: &Poly| Poly(p.0.iter().map(|(m, c)| (m.iter().map(|a| to[a]).collect(), *c)).collect());
        match self {
            F::Ge(p) => F::Ge(poly(p)),
            F::Eq(p) => F::Eq(poly(p)),
            F::And(v) => F::And(v.iter().map(|f| f.rename(to)).collect()),
            F::Or(v) => F::Or(v.iter().map(|f| f.rename(to)).collect()),
            f => f.clone(),
        }
    }
    pub fn atoms(&self, out: &mut BTreeSet<u32>) {
        match self {
            F::Ge(p) | F::Eq(p) => p.atoms(out),
            F::And(v) | F::Or(v) => v.iter().for_each(|f| f.atoms(out)),
            _ => {}
        }
    }
}

/// Lo que se sabe en un punto de la búsqueda.
#[derive(Clone, Default)]
struct Node {
    ges: Vec<Poly>,
    eqs: Vec<Poly>,
    ors: Vec<Vec<F>>,
    /// Letras quitadas y lo que valen, en orden.
    gone: Vec<(u32, Poly)>,
}
impl Node {
    /// Añade algo sabido; true si es absurdo.
    fn know(&mut self, f: F) -> bool {
        match f {
            F::True => false,
            F::False => true,
            F::Ge(p) => {
                self.ges.push(p);
                false
            }
            F::Eq(p) => {
                self.eqs.push(p);
                false
            }
            F::And(v) => v.into_iter().any(|f| self.know(f)),
            F::Or(v) => {
                self.ors.push(v);
                false
            }
        }
    }
    fn replace(&mut self, f: &dyn Fn(&Poly) -> Poly) -> bool {
        fn go(x: F, f: &dyn Fn(&Poly) -> Poly) -> F {
            match x {
                F::Ge(p) => F::ge0(&f(&p)),
                F::Eq(p) => F::eq0(&f(&p)),
                F::And(v) => F::all(v.into_iter().map(|x| go(x, f))),
                F::Or(v) => F::any(v.into_iter().map(|x| go(x, f))),
                x => x,
            }
        }
        let old = std::mem::take(self);
        self.gone = old.gone;
        old.ges.into_iter().any(|p| self.know(F::ge0(&f(&p))))
            || old.eqs.into_iter().any(|p| self.know(F::eq0(&f(&p))))
            || old.ors.into_iter().any(|v| self.know(go(F::Or(v), f)))
    }
    /// Usa las igualdades para quitar letras. True si aparece un absurdo.
    fn reduce(&mut self) -> bool {
        loop {
            // Una letra suelta con coeficiente 1: se despeja y se sustituye en todo.
            let unit = |c: &Q| c.d == 1 && c.n.abs() == 1;
            let single = self.eqs.iter().enumerate().find_map(|(i, p)| {
                let m = p.0.iter().rev().find(|(m, c)| m.len() == 1 && unit(c) && p.0.keys().filter(|k| k.contains(&m[0])).count() == 1)?;
                Some((i, m.0.clone(), *m.1))
            });
            if let Some((i, m, c)) = single {
                let p = self.eqs.swap_remove(i);
                let v = Poly::term(m.clone(), Q::ONE).plus(&p, c.neg());
                self.gone.push((m[0], v.clone()));
                if self.replace(&|q| if q.has(m[0]) { q.subst(&|a| (a == m[0]).then(|| v.clone())) } else { q.clone() }) {
                    return true;
                }
                continue;
            }
            // Un producto de letras: se sustituye donde aparezca tal cual.
            let product = self.eqs.iter().enumerate().find_map(|(i, p)| {
                let m = p.0.iter().rev().find(|(m, c)| m.len() > 1 && unit(c))?;
                Some((i, m.0.clone(), *m.1))
            });
            if let Some((i, m, c)) = product {
                let p = self.eqs.swap_remove(i);
                if self.replace(&|q| match q.0.get(&m) {
                    Some(k) => q.plus(&p, k.mul(c).neg()),
                    None => q.clone(),
                }) {
                    return true;
                }
                continue;
            }
            // De cada dirección se guarda solo el límite más estricto; dos límites
            // opuestos que se tocan son una igualdad.
            let mut best: BTreeMap<Poly, i128> = BTreeMap::new();
            for p in self.ges.drain(..) {
                let c = p.0.get(&vec![]).map_or(0, |c| c.n);
                let dir = p.plus_int(-c);
                best.entry(dir).and_modify(|x| *x = c.min(*x)).or_insert(c);
            }
            let mut found = None;
            for (d, c) in &best {
                if let Some(o) = best.get(&d.scale(Q::ONE.neg())) {
                    let sum = keep(c.checked_add(*o));
                    if sum < 0 {
                        return true;
                    }
                    if sum == 0 && !self.eqs.iter().any(|e| *e == d.plus_int(*c) || *e == d.plus_int(*c).scale(Q::ONE.neg())) {
                        found = Some((d.clone(), *c));
                        break;
                    }
                }
            }
            if let Some((d, c)) = &found {
                best.remove(d);
                best.remove(&d.scale(Q::ONE.neg()));
                self.eqs.push(d.plus_int(*c));
            }
            self.ges = best.into_iter().map(|(d, c)| d.plus_int(c)).collect();
            if found.is_none() {
                return false;
            }
        }
    }
    /// Después de `reduce`: ¿son incompatibles las desigualdades?
    fn closed(&self) -> bool {
        let mut rows = self.ges.clone();
        for e in &self.eqs {
            rows.push(e.clone());
            rows.push(e.scale(Q::ONE.neg()));
        }
        // Los límites de los tipos (2^63) rara vez hacen falta y dan números enormes.
        let small: Vec<Poly> = rows.iter().filter(|p| p.0.get(&vec![]).is_none_or(|c| c.n.abs() < 1 << 40)).cloned().collect();
        let try_ = |r: &[Poly]| exact(|| simplex(r)).unwrap_or(false);
        if try_(&small) || small.len() < rows.len() && try_(&rows) {
            return true;
        }
        let point = POINT.take();
        let r = self.closed_by_products(&rows, &small);
        POINT.set(point);
        r
    }
    fn closed_by_products(&self, rows: &[Poly], small: &[Poly]) -> bool {
        let try_ = |r: &[Poly]| exact(|| simplex(r)).unwrap_or(false);
        let mixed = |r: &[Poly]| {
            let more = products(r);
            !more.is_empty() && try_(&[r, &more].concat())
        };
        if mixed(small) || mixed(rows) {
            return true;
        }
        // Demostrar que algo cabe en 64 bits: un solo límite enorme y todo lo demás pequeño.
        let big: Vec<&Poly> = rows.iter().filter(|p| !small.contains(p)).collect();
        big.len() <= 12 && big.iter().any(|b| mixed(&[small, &[(*b).clone()]].concat()))
    }
}

/// Consecuencias que mezclan productos: si a >= 0 y b >= 0, entonces a·b >= 0; y todo
/// cuadrado es >= 0. Solo las que hablan de productos que ya aparecen.
fn products(rows: &[Poly]) -> Vec<Poly> {
    let there: BTreeSet<&Mono> = rows.iter().flat_map(|p| p.0.keys()).filter(|m| m.len() > 1).collect();
    let Some(top) = there.iter().map(|m| m.len()).max() else {
        return vec![];
    };
    let mut r = vec![];
    let square = |m: &Mono| m.len() % 2 == 0 && m.chunks(2).all(|c| c[0] == c[1]);
    for m in &there {
        if square(m) {
            let half = Poly::term(m.iter().step_by(2).copied().collect(), Q::ONE);
            let whole = Poly::term((*m).clone(), Q::ONE);
            r.extend([whole.sub(&half), whole.add(&half)]);
        } else if m.len() == 2 {
            let (a, b) = (Poly::atom(m[0]), Poly::atom(m[1]));
            if there.contains(&vec![m[0], m[0]]) && there.contains(&vec![m[1], m[1]]) {
                r.extend([a.add(&b), a.sub(&b)].map(|s| s.mul(&s)));
            }
        }
    }
    for (i, a) in rows.iter().enumerate() {
        for b in &rows[i..] {
            if r.len() > 90 {
                return r;
            }
            if a.degree() + b.degree() > top {
                continue;
            }
            if let Some(p) = exact(|| a.mul(b)) {
                if p.0.keys().all(|m| m.len() < 2 || there.contains(m)) {
                    r.push(p);
                }
            }
        }
    }
    r
}

/// ¿Es imposible que todas las filas sean >= 0 a la vez? Símplex con fracciones exactas y
/// la regla de Bland, que siempre termina.
fn simplex(rows: &[Poly]) -> bool {
    let monos: Vec<&Mono> = rows.iter().flat_map(|p| p.0.keys()).filter(|m| !m.is_empty()).collect::<BTreeSet<_>>().into_iter().collect();
    let (m, n) = (rows.len(), monos.len());
    let col: BTreeMap<&Mono, usize> = monos.iter().enumerate().map(|(i, m)| (*m, i)).collect();
    let mut t = vec![vec![Q::ZERO; n]; m];
    let mut low = vec![Q::ZERO; m];
    for (i, p) in rows.iter().enumerate() {
        for (k, c) in &p.0 {
            if k.is_empty() { low[i] = c.neg() } else { t[i][col[k]] = *c }
        }
    }
    // Variables 0..n: las letras, libres. n..n+m: el valor de cada fila, con mínimo.
    let mut basic: Vec<usize> = (n..n + m).collect();
    let mut other: Vec<usize> = (0..n).collect();
    let mut val = vec![Q::ZERO; n + m];
    let below = |v: usize, val: &[Q]| v >= n && val[v].add(low[v - n].neg()).n < 0;
    for _ in 0..400 {
        if LOST.get() {
            return false;
        }
        let Some(i) = (0..m).filter(|i| below(basic[*i], &val)).min_by_key(|i| basic[*i]) else {
            POINT.with_borrow_mut(|p| {
                p.clear();
                p.extend(monos.iter().enumerate().filter(|(_, m)| m.len() == 1).map(|(i, m)| (m[0], val[i].n.div_euclid(val[i].d))));
            });
            return false;
        };
        let can = |j: usize| {
            let c = t[i][j].n;
            c > 0 || c < 0 && (other[j] < n || val[other[j]].add(low[other[j] - n].neg()).n > 0)
        };
        let Some(j) = (0..n).filter(|j| can(*j)).min_by_key(|j| other[*j]) else {
            return true;
        };
        let (b, o) = (basic[i], other[j]);
        let inv = t[i][j].inv();
        let step = low[b - n].add(val[b].neg()).mul(inv);
        val[b] = low[b - n];
        val[o] = val[o].add(step);
        for k in 0..m {
            if k != i && t[k][j].n != 0 {
                val[basic[k]] = val[basic[k]].add(t[k][j].mul(step));
            }
        }
        basic[i] = o;
        other[j] = b;
        for (c, x) in t[i].iter_mut().enumerate() {
            *x = if c == j { inv } else { x.mul(inv).neg() };
        }
        let row = t[i].clone();
        for (k, r) in t.iter_mut().enumerate() {
            let f = r[j];
            if k == i || f.n == 0 {
                continue;
            }
            for (c, x) in r.iter_mut().enumerate() {
                *x = if c == j { f.mul(inv) } else if row[c].n == 0 { *x } else { x.add(f.mul(row[c])) };
            }
        }
    }
    false
}

pub type Model = BTreeMap<u32, i128>;
impl Poly {
    /// Su valor en un ejemplo; las letras que no salen en él valen cero.
    fn at(&self, m: &Model) -> Option<Q> {
        exact(|| self.0.iter().fold(Q::ZERO, |s, (k, c)| s.add(k.iter().fold(*c, |p, a| p.mul(Q { n: m.get(a).copied().unwrap_or(0), d: 1 })))))
    }
}
impl F {
    /// ¿Es verdad en este ejemplo?
    pub fn holds(&self, m: &Model) -> bool {
        match self {
            F::True => true,
            F::False => false,
            F::Ge(p) => p.at(m).is_some_and(|v| v.n >= 0),
            F::Eq(p) => p.at(m).is_some_and(|v| v.n == 0),
            F::And(v) => v.iter().all(|f| f.holds(m)),
            F::Or(v) => v.iter().any(|f| f.holds(m)),
        }
    }
}
/// Tras un «no» de `refute`: un ejemplo en el que todo es verdad, si se encuentra. Con él se sabe
/// seguro que no había demostración.
pub fn model(facts: &[F]) -> Option<Model> {
    let m: Model = POINT.with_borrow(|p| p.iter().copied().collect());
    facts.iter().all(|f| f.holds(&m)).then_some(m)
}

/// ¿Es imposible que todo esto sea verdad a la vez? `fuel` limita el trabajo.
pub fn refute(facts: Vec<F>, fuel: &mut usize) -> bool {
    POINT.with_borrow_mut(|p| p.clear());
    let mut n = Node::default();
    if facts.into_iter().any(|f| n.know(f)) {
        return true;
    }
    search(n, fuel)
}
fn search(mut n: Node, fuel: &mut usize) -> bool {
    loop {
        match exact(|| n.reduce()) {
            Some(true) => return true,
            None => return false,
            _ => {}
        }
        if *fuel == 0 {
            return false;
        }
        *fuel -= 1;
        if n.closed() {
            return true;
        }
        // Descarta las ramas imposibles; si de alguna disyunción queda una sola, ya se sabe.
        let mut sure = vec![];
        let mut ors = std::mem::take(&mut n.ors);
        for or in &mut ors {
            or.retain(|f| {
                if *fuel == 0 {
                    return true;
                }
                *fuel -= 1;
                let mut t = Node { ges: n.ges.clone(), eqs: n.eqs.clone(), ..Node::default() };
                if t.know(f.clone()) {
                    return false;
                }
                t.ors.clear();
                match exact(|| t.reduce()) {
                    Some(true) => false,
                    None => true,
                    _ => !t.closed(),
                }
            });
            if or.is_empty() {
                return true;
            }
            if or.len() == 1 {
                sure.push(or.pop().unwrap());
            }
        }
        ors.retain(|o| !o.is_empty());
        n.ors = ors;
        if sure.is_empty() {
            break;
        }
        if sure.into_iter().any(|f| n.know(f)) {
            return true;
        }
    }
    let Some(i) = (0..n.ors.len()).min_by_key(|i| n.ors[*i].len()) else {
        // Aquí cabe todo: el último punto, con las letras que se fueron quitando.
        let mut m: Model = POINT.with_borrow(|p| p.iter().copied().collect());
        for (a, p) in n.gone.iter().rev() {
            m.insert(*a, p.at(&m).map_or(0, |v| v.n.div_euclid(v.d)));
        }
        POINT.set(m.into_iter().collect());
        return false;
    };
    let or = n.ors.swap_remove(i);
    or.into_iter().all(|f| {
        let mut m = n.clone();
        *fuel > 0 && (m.know(f) || search(m, fuel))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn proves(facts: &[F], goal: F) -> bool {
        let mut v = facts.to_vec();
        v.push(goal.not());
        refute(v, &mut 500)
    }
    #[test]
    fn basics() {
        let (x, y, z) = (&Poly::atom(0), &Poly::atom(1), &Poly::atom(2));
        assert!(proves(&[F::lt(x, y), F::lt(y, z)], F::ge(z, &x.plus_int(2))));
        assert!(!proves(&[F::lt(x, y), F::lt(y, z)], F::ge(z, &x.plus_int(3))));
        // Enteros: 2x = 2y + 1 es imposible, y 0 < 2x < 2 también.
        let two = Q { n: 2, d: 1 };
        assert!(refute(vec![F::eq(&x.scale(two), &y.scale(two).plus_int(1))], &mut 9));
        assert!(refute(vec![F::lt(&Poly::int(0), &x.scale(two)), F::lt(&x.scale(two), &Poly::int(2))], &mut 9));
        assert!(proves(&[], F::ge0(&x.mul(x))));
        assert!(proves(&[], F::ge0(&x.mul(x).plus(&x.mul(y), two).add(&y.mul(y)))));
        assert!(!proves(&[], F::ge0(&x.mul(y))));
        assert!(proves(&[F::ge0(x), F::ge0(y)], F::ge0(&x.mul(y))));
        assert!(!proves(&[F::ge0(x)], F::eq0(x)));
        assert!(proves(&[F::any([F::eq(x, &Poly::int(1)), F::eq(x, &Poly::int(2))])], F::ge(&Poly::int(2), x)));
        assert!(!proves(&[F::any([F::eq(x, &Poly::int(1)), F::eq(x, &Poly::int(2))])], F::eq(x, &Poly::int(2))));
    }
    /// Fórmulas al azar: si hay valores que cumplen todo, `refute` no puede decir que sí.
    #[test]
    fn never_lies() {
        let mut s = 7u64;
        let mut rnd = |n: i128| {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (s >> 33) as i128 % n
        };
        let mut refuted = 0;
        for _ in 0..4000 {
            let vals: Vec<i128> = (0..4).map(|_| rnd(13) - 6).collect();
            let at = |p: &Poly| p.0.iter().fold(Q::ZERO, |t, (m, c)| t.add(m.iter().fold(*c, |t, a| t.mul(Q { n: vals[*a as usize], d: 1 }))));
            let holds = |f: &F| match f {
                F::Ge(p) => at(p).n >= 0,
                F::Eq(p) => at(p).n == 0,
                F::True => true,
                _ => false,
            };
            let mut one = |fix: bool| loop {
                let mut p = Poly::int(rnd(19) - 9);
                for _ in 0..=rnd(3) {
                    let mut m: Mono = (0..=rnd(2)).map(|_| rnd(4) as u32).collect();
                    m.sort_unstable();
                    p = p.add(&Poly::term(m, Q::new(rnd(9) - 4, 1 + rnd(2))));
                }
                let f = if rnd(3) == 0 { F::eq0(&if fix { p.sub(&Poly::term(vec![], at(&p))) } else { p }) } else { F::ge0(&p) };
                if !fix || holds(&f) {
                    return f;
                }
            };
            let mut v = vec![];
            for i in 0..5 {
                let good = one(true);
                let or = if i % 2 == 0 { F::any([one(false), good, one(false)]) } else { good };
                v.push(or);
            }
            assert!(!refute(v.clone(), &mut 300), "{vals:?} cumple {v:?}");
            // Y sin garantías, para comprobar que además encuentra absurdos.
            refuted += refute((0..6).map(|_| one(false)).collect(), &mut 300) as u32;
        }
        assert!(refuted > 200, "{refuted}");
    }
}
