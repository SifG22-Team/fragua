struct Random { state: u64 }
impl Random {
    fn next(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ z >> 30).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ z >> 27).wrapping_mul(0x94D049BB133111EB);
        z ^ z >> 31
    }
}
fn main() {
    let mut r = Random { state: 9 };
    for _ in 0..3 {
        let mut l: Vec<i64> = vec![];
        for _ in 0..5000000 { l.push((r.next() >> 1) as i64); }
        l.sort_unstable();
        println!("{} {} {}", l[0], l[2500000], l[4999999]);
    }
}
