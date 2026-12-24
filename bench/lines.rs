use std::fmt::Write;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join(format!("rust-lineas-{}.txt", std::process::id()));
    let mut text = String::new();
    for i in 0..1000000i64 { writeln!(text, "{i} {}", i * 7 % 1000)?; }
    std::fs::write(&path, text)?;
    let back = std::fs::read_to_string(&path)?;
    std::fs::remove_file(&path)?;
    let mut total = 0i64;
    for line in back.lines() {
        for w in line.split_whitespace() { total += w.parse::<i64>()?; }
    }
    for i in 0..300000 { println!("{i}: {total}"); }
    Ok(())
}
