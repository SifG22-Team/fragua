fn dot(a: &[i64], b: &[i64]) -> i64 {
    assert!(a.len() == b.len() && a.len() <= 1000000);
    let mut s = 0;
    for i in 0..a.len() {
        s += a[i] * b[i];
    }
    s
}
fn main() {
    let n = 100000;
    let mut a = vec![0i64; n];
    let mut b = vec![0i64; n];
    for i in 0..n {
        a[i] = i as i64 % 100;
        b[i] = i as i64 % 77;
    }
    let mut t = 0;
    for k in 0..5000 {
        a[k] = k as i64 % 90;
        t += dot(&a, &b);
    }
    println!("{t}");
}
