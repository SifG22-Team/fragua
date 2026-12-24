fn main() {
    let n = 500usize;
    let (mut a, mut b): (Vec<f64>, Vec<f64>) = (vec![], vec![]);
    for i in 0..n * n { a.push((i % 7) as f64); b.push((i % 5) as f64); }
    let mut c = vec![0.0f64; n * n];
    for _ in 0..4 {
        for i in 0..n {
            for k in 0..n {
                let x = a[i * n + k];
                for j in 0..n { c[i * n + j] += x * b[k * n + j]; }
            }
        }
    }
    println!("{:?}", c.iter().sum::<f64>());
}
