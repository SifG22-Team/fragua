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
struct Sale { price: i64, shop: i64, units: i32 }
fn main() {
    let mut r = Random { state: 1 };
    let mut l: Vec<Sale> = vec![];
    for _ in 0..2000000 { l.push(Sale { price: r.range(0, 1000000), shop: r.range(0, 500), units: r.range(1, 20) as i32 }); }
    l.sort_unstable_by_key(|s| s.price);
    println!("{} {} {}", l[0].price, l[1000000].price, l[1999999].price);
    let prices: Vec<i64> = l.iter().map(|s| s.price).collect();
    let mut t = 0;
    for i in 0..200 { t += prices[i..].iter().sum::<i64>() % 1000; }
    println!("{t}");
    let mut by = std::collections::HashMap::new();
    for s in &l { *by.entry(s.shop).or_insert(0) += s.price * s.units as i64; }
    let mut top: Vec<(i64, i64)> = by.into_iter().map(|(k, v)| (v, k)).collect();
    top.sort_unstable();
    println!("{:?} {:?}", top[0], top[499]);
}
