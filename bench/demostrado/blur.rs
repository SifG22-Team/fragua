fn blur(a: &[i32], out: &mut [i32]) {
    assert!(a.len() == out.len());
    for i in 1..a.len() - 1 {
        out[i] = (a[i - 1] + 2 * a[i] + a[i + 1]) / 4;
    }
}
fn main() {
    let n = 100000;
    let mut p = vec![0i32; n];
    let mut q = vec![0i32; n];
    for i in 0..n {
        p[i] = (i % 251) as i32;
    }
    for k in 0..5000 {
        p[k] = (k % 200) as i32;
        blur(&p, &mut q);
    }
    println!("{} {}", q[500], q[7000]);
}
