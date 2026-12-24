// Con hilos de la biblioteca estándar y reparto dinámico, como hace Fragua.
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
fn row(y: usize, n: usize) -> i64 {
    let mut total = 0;
    for x in 0..n {
        let cr = 2.0 * (x as f64) / (n as f64) - 1.5;
        let ci = 2.0 * (y as f64) / (n as f64) - 1.0;
        let (mut a, mut b, mut i) = (0.0f64, 0.0f64, 0);
        while i < 200 && a * a + b * b < 4.0 {
            let t = a * a - b * b + cr;
            b = 2.0 * a * b + ci;
            a = t;
            i += 1;
        }
        total += i;
    }
    total
}
fn main() {
    let n = 3000;
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let total: i64 = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads).map(|_| s.spawn(|| {
            let mut sum = 0;
            loop {
                let y = next.fetch_add(16, Relaxed);
                if y >= n { return sum; }
                for y in y..(y + 16).min(n) { sum += row(y, n); }
            }
        })).collect();
        hs.into_iter().map(|h| h.join().unwrap()).sum()
    });
    println!("{total}");
}
