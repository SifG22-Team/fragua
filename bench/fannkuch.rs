fn fannkuch(n: usize) -> (i64, i64) {
    let mut p: Vec<usize> = (0..n).collect();
    let mut q = vec![0usize; n];
    let mut count = vec![0i64; n];
    let (mut best, mut sum, mut sign, mut r) = (0i64, 0i64, 1i64, n);
    loop {
        while r != 1 { count[r - 1] = r as i64; r -= 1; }
        for i in 0..n { q[i] = p[i]; }
        let mut flips = 0;
        loop {
            let k = q[0];
            if k == 0 { break; }
            let (mut i, mut j) = (0, k);
            while i < j { q.swap(i, j); i += 1; j -= 1; }
            flips += 1;
        }
        if flips > best { best = flips; }
        sum += sign * flips;
        loop {
            if r == n { return (sum, best); }
            let first = p[0];
            for i in 0..r { p[i] = p[i + 1]; }
            p[r] = first;
            count[r] -= 1;
            if count[r] > 0 { break; }
            r += 1;
        }
        sign = -sign;
    }
}
fn main() { let (s, m) = fannkuch(10); println!("{s} {m}"); }
