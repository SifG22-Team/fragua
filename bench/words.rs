use std::collections::HashMap;
use std::fmt::Write;
struct Random { state: u64 }
impl Random {
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ z >> 30).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D049BB133111EB);
        z ^ z >> 31
    }
    fn range(&mut self, lo: i64, hi: i64) -> i64 { lo + (self.next() % (hi - lo) as u64) as i64 }
}
fn main() {
    let mut r = Random { state: 42 };
    let mut text = String::new();
    for _ in 0..3000000 {
        let (a, b) = (r.range(0, 300), r.range(0, 300));
        write!(text, "w{} ", a * b / 7).unwrap();
    }
    let mut counts: HashMap<String, i64> = HashMap::new();
    for w in text.split_ascii_whitespace() {
        if let Some(n) = counts.get_mut(w) { *n += 1; } else { counts.insert(w.to_string(), 1); }
    }
    let mut all: Vec<(i64, &str)> = counts.iter().map(|(w, n)| (*n, w.as_str())).collect();
    all.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(b.1)));
    println!("{}", counts.len());
    for (n, w) in &all[..10] { println!("{w} {n}"); }
}
