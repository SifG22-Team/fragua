struct Tree { left: Option<Box<Tree>>, right: Option<Box<Tree>> }
fn build(d: i64) -> Tree {
    if d == 0 { return Tree { left: None, right: None }; }
    Tree { left: Some(Box::new(build(d - 1))), right: Some(Box::new(build(d - 1))) }
}
fn count(t: &Tree) -> i64 {
    let mut n = 1;
    if let Some(l) = &t.left { n += count(l); }
    if let Some(r) = &t.right { n += count(r); }
    n
}
fn main() {
    let long = build(17);
    let mut d = 4;
    while d <= 16 {
        let times = 1 << (16 - d + 4);
        let mut n = 0;
        for _ in 0..times { n += count(&build(d)); }
        println!("{times} {d} {n}");
        d += 4;
    }
    println!("{}", count(&long));
}
