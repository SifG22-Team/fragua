//! Reparte los casos de las disyunciones sin probarlos todos.
//!
//! Cada desigualdad es algo que puede ser cierto o no. Se elige un caso, se saca lo que obliga y
//! se pregunta al símplex si cabe todo a la vez. Si no cabe, él mismo dice qué pocas desigualdades
//! chocan: esa combinación queda prohibida para siempre, y se vuelve atrás hasta donde haga falta.
use super::*;
use std::collections::HashMap;

/// Dos veces el número de la afirmación, más 1 si es la contraria.
type Lit = u32;
type Point = BTreeMap<Mono, Q>;

/// Qué quiere decir una afirmación.
enum Means {
    /// `±dir + c >= 0`; la contraria también es una desigualdad.
    Row { dir: usize, up: bool, c: i128, yes: Poly, no: Poly },
    /// Todas estas a la vez, o alguna. La contraria no dice nada.
    Every(Vec<Lit>),
    Some(Vec<Lit>),
}
#[derive(Default)]
struct Cases {
    means: Vec<Means>,
    lits: HashMap<Poly, Lit>,
    dirs: HashMap<Poly, usize>,
    clauses: Vec<Vec<Lit>>,
    /// Cuántas de ellas son de la pregunta; las demás se han aprendido.
    own: usize,
    watch: Vec<Vec<usize>>,
    val: Vec<Option<bool>>,
    level: Vec<usize>,
    why: Vec<Option<usize>>,
    trail: Vec<Lit>,
    head: usize,
    /// Dónde empieza cada decisión.
    starts: Vec<usize>,
    point: Point,
}

/// ¿Es imposible? `n` ya está reducido. Si no lo es, deja en `POINT` un ejemplo.
pub(super) fn split(n: &Node, fuel: &mut usize) -> bool {
    let mut s = Cases::default();
    let mut units = vec![];
    for p in &n.ges {
        units.push(s.row(p));
    }
    for p in &n.eqs {
        units.extend([s.row(p), s.row(&p.scale(Q::ONE.neg()))]);
    }
    for or in &n.ors {
        let c = or.iter().map(|f| s.lit(f)).collect();
        s.clause(c);
    }
    s.own = s.clauses.len();
    // d >= 5 obliga a d >= 3.
    let mut by: BTreeMap<usize, Vec<(i128, Lit)>> = BTreeMap::new();
    for (i, m) in s.means.iter().enumerate() {
        if let Means::Row { dir, up, c, .. } = m {
            // Escrito siempre como dir >= t.
            let i = i as Lit * 2;
            by.entry(*dir).or_default().push(if *up { (-c, i) } else { (c + 1, i + 1) });
        }
    }
    for mut v in by.into_values() {
        v.sort_unstable();
        v.windows(2).for_each(|w| s.clause(vec![w[1].1 ^ 1, w[0].1]));
    }
    !units.into_iter().all(|l| s.set(l, None)) || s.run(n, fuel)
}

impl Cases {
    fn new(&mut self, m: Means) -> Lit {
        self.means.push(m);
        self.val.push(None);
        self.level.push(0);
        self.why.push(None);
        self.watch.extend([vec![], vec![]]);
        (self.means.len() as Lit - 1) * 2
    }
    fn row(&mut self, p: &Poly) -> Lit {
        if let Some(l) = self.lits.get(p) {
            return *l;
        }
        let no = p.scale(Q::ONE.neg()).plus_int(-1);
        let c = p.0.get(&vec![]).map_or(0, |c| c.n);
        let d = p.plus_int(-c);
        let up = d.0.values().next().is_some_and(|c| c.n > 0);
        let d = if up { d } else { d.scale(Q::ONE.neg()) };
        let next = self.dirs.len();
        let dir = *self.dirs.entry(d).or_insert(next);
        let l = self.new(Means::Row { dir, up, c, yes: p.clone(), no: no.clone() });
        self.lits.insert(p.clone(), l);
        self.lits.insert(no, l + 1);
        l
    }
    fn lit(&mut self, f: &F) -> Lit {
        match f {
            F::Ge(p) => self.row(p),
            F::Eq(p) => {
                let v = vec![self.row(p), self.row(&p.scale(Q::ONE.neg()))];
                self.every(v)
            }
            F::And(v) => {
                let v = v.iter().map(|f| self.lit(f)).collect();
                self.every(v)
            }
            F::Or(v) => {
                let v: Vec<Lit> = v.iter().map(|f| self.lit(f)).collect();
                let l = self.new(Means::Some(v.clone()));
                self.clause([vec![l + 1], v].concat());
                l
            }
            F::True => self.every(vec![]),
            F::False => {
                let l = self.every(vec![]);
                self.set(l + 1, None);
                l
            }
        }
    }
    fn every(&mut self, v: Vec<Lit>) -> Lit {
        let l = self.new(Means::Every(v.clone()));
        v.into_iter().for_each(|x| self.clause(vec![l + 1, x]));
        l
    }
    fn is(&self, l: Lit) -> Option<bool> {
        self.val[l as usize / 2].map(|v| v == (l & 1 == 0))
    }
    /// Las dos primeras de cada una son las vigiladas: solo se mira la cláusula si una cae.
    fn clause(&mut self, mut c: Vec<Lit>) {
        c.sort_unstable();
        c.dedup();
        if c.windows(2).any(|w| w[0] ^ 1 == w[1]) {
            return;
        }
        if c.len() == 1 {
            // Si ya se sabía lo contrario, saltará al propagarlo.
            self.set(c[0], None);
            c.push(c[0]);
        }
        let i = self.clauses.len();
        self.watch[c[0] as usize].push(i);
        self.watch[c[1] as usize].push(i);
        self.clauses.push(c);
    }
    /// False si ya se sabía lo contrario.
    fn set(&mut self, l: Lit, why: Option<usize>) -> bool {
        if let Some(v) = self.is(l) {
            return v;
        }
        let v = l as usize / 2;
        (self.val[v], self.level[v], self.why[v]) = (Some(l & 1 == 0), self.starts.len(), why);
        self.trail.push(l);
        true
    }
    /// Saca lo que obliga lo decidido. Err: una cláusula que no se puede cumplir.
    fn spread(&mut self) -> Result<(), usize> {
        while self.head < self.trail.len() {
            let off = self.trail[self.head] ^ 1;
            self.head += 1;
            let list = std::mem::take(&mut self.watch[off as usize]);
            let mut left = vec![];
            let mut bad = None;
            for (n, &i) in list.iter().enumerate() {
                if self.clauses[i][0] == off {
                    self.clauses[i].swap(0, 1);
                }
                let first = self.clauses[i][0];
                if self.is(first) == Some(true) {
                    left.push(i);
                    continue;
                }
                match (2..self.clauses[i].len()).find(|k| self.is(self.clauses[i][*k]) != Some(false)) {
                    Some(k) => {
                        self.clauses[i].swap(1, k);
                        let l = self.clauses[i][1];
                        self.watch[l as usize].push(i);
                    }
                    None => {
                        left.push(i);
                        if !self.set(first, Some(i)) {
                            left.extend(&list[n + 1..]);
                            bad = Some(i);
                            break;
                        }
                    }
                }
            }
            self.watch[off as usize].extend(left);
            if let Some(i) = bad {
                return Err(i);
            }
        }
        Ok(())
    }
    fn back(&mut self, level: usize) {
        if level < self.starts.len() {
            let at = self.starts[level];
            for l in self.trail.drain(at..) {
                self.val[l as usize / 2] = None;
            }
            self.starts.truncate(level);
            self.head = at;
        }
    }
    /// Aprende de un choque: `c` son afirmaciones que no pueden ser todas falsas, y lo son. False si
    /// no depende de ninguna decisión: entonces todo es absurdo.
    fn learn(&mut self, mut c: Vec<Lit>) -> bool {
        let deep = |s: &Self, l: &Lit| s.level[*l as usize / 2];
        let top = c.iter().map(|l| deep(self, l)).max().unwrap_or(0);
        if top == 0 {
            return false;
        }
        self.back(top);
        // Se cambia cada una por lo que la obligó hasta que de este nivel solo queda una.
        let mut seen = vec![false; self.means.len()];
        let mut out: Vec<Lit> = vec![];
        let (mut here, mut at) = (0, self.trail.len());
        let last = loop {
            for l in c.drain(..) {
                let v = l as usize / 2;
                if !seen[v] && self.level[v] > 0 {
                    seen[v] = true;
                    if self.level[v] == top { here += 1 } else { out.push(l) }
                }
            }
            loop {
                at -= 1;
                if seen[self.trail[at] as usize / 2] {
                    break;
                }
            }
            let l = self.trail[at];
            here -= 1;
            if here == 0 {
                break l ^ 1;
            }
            // Una decisión solo puede ser la última que quede.
            c = self.clauses[self.why[l as usize / 2].unwrap()].iter().copied().filter(|x| *x != l).collect();
        };
        let to = out.iter().map(|l| deep(self, l)).max().unwrap_or(0);
        self.back(to);
        if out.is_empty() {
            return self.set(last, None);
        }
        // La segunda vigilada, la última en caer al volver atrás.
        let k = (0..out.len()).max_by_key(|i| deep(self, &out[*i])).unwrap();
        out.swap(0, k);
        let i = self.clauses.len();
        out.insert(0, last);
        self.watch[out[0] as usize].push(i);
        self.watch[out[1] as usize].push(i);
        self.clauses.push(out);
        self.set(last, Some(i))
    }
    fn poly(&self, l: Lit) -> Option<&Poly> {
        match &self.means[l as usize / 2] {
            Means::Row { yes, no, .. } => Some(if l & 1 == 0 { yes } else { no }),
            _ => None,
        }
    }
    /// ¿Se cumple en el último ejemplo del símplex?
    fn fits(&self, l: Lit) -> bool {
        match &self.means[l as usize / 2] {
            Means::Row { .. } => value(self.poly(l).unwrap(), &self.point).is_some_and(|v| v.n >= 0),
            Means::Every(v) => l & 1 == 1 || v.iter().all(|l| self.fits(*l)),
            Means::Some(v) => l & 1 == 1 || v.iter().any(|l| self.fits(*l)),
        }
    }
    /// Las desigualdades ciertas ahora; de cada dirección, la más estricta.
    fn rows(&self) -> Vec<(Lit, Poly)> {
        let mut best: BTreeMap<(usize, bool), (i128, Lit)> = BTreeMap::new();
        for l in &self.trail {
            if let Means::Row { dir, up, c, .. } = &self.means[*l as usize / 2] {
                let (up, c) = if l & 1 == 0 { (*up, *c) } else { (!*up, -*c - 1) };
                let e = best.entry((*dir, up)).or_insert((c, *l));
                if c < e.0 {
                    *e = (c, *l);
                }
            }
        }
        best.into_values().map(|(_, l)| (l, self.poly(l).unwrap().clone())).collect()
    }
    /// ¿Caben a la vez? Err: las que chocan.
    fn check(&mut self, rows: &[(Lit, Poly)], fuel: &mut usize) -> Result<(), Vec<Lit>> {
        let huge = |p: &Poly| p.0.get(&vec![]).is_some_and(|c| c.n.abs() >= 1 << 40);
        // Los límites de los tipos (2^63) rara vez hacen falta y dan números enormes.
        for all in [false, true] {
            let some: Vec<&(Lit, Poly)> = rows.iter().filter(|r| all || !huge(&r.1)).collect();
            if some.iter().all(|r| value(&r.1, &self.point).is_some_and(|v| v.n >= 0)) {
                continue;
            }
            *fuel = fuel.saturating_sub(1);
            let polys: Vec<&Poly> = some.iter().map(|r| &r.1).collect();
            match exact(|| simplex(&polys)) {
                Some(Fit::No(v)) => return Err(v.into_iter().map(|i| some[i].0 ^ 1).collect()),
                Some(Fit::Yes(p)) => self.point = p,
                // Números demasiado grandes: aquí no se aprende nada.
                _ => {}
            }
        }
        Ok(())
    }
    /// Lo mismo, contando con que las letras se multiplican.
    fn check_products(&mut self, rows: &[(Lit, Poly)], fuel: &mut usize) -> Result<(), Vec<Lit>> {
        if rows.iter().all(|r| r.1.0.keys().all(|m| m.len() < 2)) {
            return Ok(());
        }
        let mut all: Vec<(Vec<usize>, Poly)> = rows.iter().enumerate().map(|(i, r)| (vec![i], r.1.clone())).collect();
        // Si x = y, también x·x = x·y.
        let mut monos: Vec<Mono> = rows.iter().flat_map(|r| r.1.0.keys()).filter(|m| m.len() > 1).cloned().collect::<BTreeSet<_>>().into_iter().collect();
        let same: Vec<(usize, usize)> = (0..rows.len())
            .filter_map(|i| {
                let back = rows[i].1.scale(Q::ONE.neg());
                let j = (i + 1..rows.len()).find(|j| rows[*j].1 == back)?;
                Some((i, j))
            })
            .collect();
        let mut done = BTreeSet::new();
        let mut at = 0;
        while at < monos.len() && all.len() < rows.len() + 60 {
            let m = monos[at].clone();
            at += 1;
            for (i, j) in &same {
                for x in m.iter().collect::<BTreeSet<_>>() {
                    if !rows[*i].1.has(*x) {
                        continue;
                    }
                    let mut rest = m.clone();
                    rest.remove(rest.iter().position(|y| y == x).unwrap());
                    if !done.insert((*i, rest.clone())) {
                        continue;
                    }
                    let Some(p) = exact(|| rows[*i].1.mul(&Poly::term(rest, Q::ONE))) else { continue };
                    for m in p.0.keys().filter(|m| m.len() > 1) {
                        if !monos.contains(m) {
                            monos.push(m.clone());
                        }
                    }
                    all.push((vec![*i, *j], p.scale(Q::ONE.neg())));
                    all.push((vec![*i, *j], p));
                }
            }
        }
        let polys: Vec<Poly> = all.iter().map(|r| r.1.clone()).collect();
        for (from, p) in products(&polys) {
            let mut v: Vec<usize> = from.iter().flat_map(|i| all[*i].0.clone()).collect();
            v.dedup();
            all.push((v, p));
        }
        *fuel = fuel.saturating_sub(2);
        let polys: Vec<&Poly> = all.iter().map(|r| &r.1).collect();
        match exact(|| simplex(&polys)) {
            Some(Fit::No(v)) => Err(v.into_iter().flat_map(|i| all[i].0.iter().map(|i| rows[*i].0 ^ 1)).collect()),
            _ => Ok(()),
        }
    }
    /// True si todo es absurdo.
    fn run(&mut self, base: &Node, fuel: &mut usize) -> bool {
        loop {
            let clash = match self.spread() {
                Err(i) => self.clauses[i].clone(),
                Ok(()) => {
                    if *fuel == 0 {
                        return false;
                    }
                    let rows = self.rows();
                    match self.check(&rows, fuel) {
                        Err(v) => v,
                        Ok(()) => match self.choose() {
                            Some(l) => {
                                self.starts.push(self.trail.len());
                                self.set(l, None);
                                continue;
                            }
                            None => match self.check_products(&rows, fuel) {
                                Err(v) => v,
                                Ok(()) => {
                                    // Todo elegido. Falta contar con que son enteros.
                                    *fuel = fuel.saturating_sub(3);
                                    let mut n = Node { ges: rows.into_iter().map(|r| r.1).collect(), ..Node::default() };
                                    let no = match exact(|| n.reduce()) {
                                        Some(true) => true,
                                        None => false,
                                        _ => n.closed(),
                                    };
                                    if !no {
                                        n.gone.splice(0..0, base.gone.iter().cloned());
                                        n.example(&self.point);
                                        return false;
                                    }
                                    self.starts.iter().map(|i| self.trail[*i] ^ 1).collect()
                                }
                            },
                        },
                    }
                }
            };
            if !self.learn(clash) {
                return true;
            }
        }
    }
    /// Un caso de alguna disyunción que aún no se cumple; mejor si el último ejemplo ya lo cumple.
    fn choose(&self) -> Option<Lit> {
        let mut best: Option<(usize, Lit)> = None;
        for c in &self.clauses[..self.own] {
            // Una afirmación compuesta que no hace falta se puede dejar sin decidir.
            let idle = |l: Lit| l & 1 == 1 && self.poly(l).is_none() && self.is(l).is_none();
            if c.iter().any(|l| self.is(*l) == Some(true) || idle(*l)) {
                continue;
            }
            let free: Vec<Lit> = c.iter().copied().filter(|l| self.is(*l).is_none()).collect();
            if best.is_none_or(|b| free.len() < b.0) {
                best = Some((free.len(), *free.iter().find(|l| self.fits(**l)).unwrap_or(&free[0])));
            }
        }
        best.map(|b| b.1)
    }
}
fn value(p: &Poly, at: &Point) -> Option<Q> {
    exact(|| p.0.iter().fold(Q::ZERO, |s, (m, c)| if m.is_empty() { s.add(*c) } else { at.get(m).map_or(s, |v| s.add(v.mul(*c))) }))
}
