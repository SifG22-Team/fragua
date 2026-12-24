#[derive(Clone, Copy)]
struct Body { x: f64, y: f64, z: f64, vx: f64, vy: f64, vz: f64, m: f64 }
const DAYS: f64 = 365.24;
const SOLAR: f64 = 4.0 * std::f64::consts::PI * std::f64::consts::PI;
fn bodies() -> Vec<Body> {
    vec![
        Body { x: 0.0, y: 0.0, z: 0.0, vx: 0.0, vy: 0.0, vz: 0.0, m: SOLAR },
        Body { x: 4.84143144246472090, y: -1.16032004402742839, z: -0.103622044471123109, vx: 0.00166007664274403694 * DAYS, vy: 0.00769901118419740425 * DAYS, vz: -0.0000690460016972063023 * DAYS, m: 0.000954791938424326609 * SOLAR },
        Body { x: 8.34336671824457987, y: 4.12479856412430479, z: -0.403523417114321381, vx: -0.00276742510726411831 * DAYS, vy: 0.00499852801234917238 * DAYS, vz: 0.0000230417297573763929 * DAYS, m: 0.000285885980666130812 * SOLAR },
        Body { x: 12.8943695621391310, y: -15.1111514016986312, z: -0.223307578892655734, vx: 0.00296460137564761618 * DAYS, vy: 0.00237847173959480950 * DAYS, vz: -0.0000296589568540237556 * DAYS, m: 0.0000436624404335156298 * SOLAR },
        Body { x: 15.3796971148509165, y: -25.9193146099879641, z: 0.179258772950371181, vx: 0.00268067772490389322 * DAYS, vy: 0.00162824170038242295 * DAYS, vz: -0.0000951592254519715870 * DAYS, m: 0.0000515138902046611451 * SOLAR },
    ]
}
fn energy(b: &[Body]) -> f64 {
    let mut e = 0.0;
    for i in 0..b.len() {
        let p = &b[i];
        e += 0.5 * p.m * (p.vx * p.vx + p.vy * p.vy + p.vz * p.vz);
        for q in &b[i + 1..] {
            let (dx, dy, dz) = (p.x - q.x, p.y - q.y, p.z - q.z);
            e -= p.m * q.m / (dx * dx + dy * dy + dz * dz).sqrt();
        }
    }
    e
}
fn advance(b: &mut [Body], dt: f64) {
    let n = b.len();
    for i in 0..n {
        for j in i + 1..n {
            let (dx, dy, dz) = (b[i].x - b[j].x, b[i].y - b[j].y, b[i].z - b[j].z);
            let d2 = dx * dx + dy * dy + dz * dz;
            let mag = dt / (d2 * d2.sqrt());
            let (mj, mi) = (b[j].m * mag, b[i].m * mag);
            b[i].vx -= dx * mj; b[i].vy -= dy * mj; b[i].vz -= dz * mj;
            b[j].vx += dx * mi; b[j].vy += dy * mi; b[j].vz += dz * mi;
        }
    }
    for p in b { p.x += dt * p.vx; p.y += dt * p.vy; p.z += dt * p.vz; }
}
fn main() {
    let mut b = bodies();
    let (mut px, mut py, mut pz) = (0.0, 0.0, 0.0);
    for p in &b { px += p.vx * p.m; py += p.vy * p.m; pz += p.vz * p.m; }
    b[0].vx = -px / SOLAR; b[0].vy = -py / SOLAR; b[0].vz = -pz / SOLAR;
    println!("{:.9}", energy(&b));
    for _ in 0..2500000 { advance(&mut b, 0.01); }
    println!("{:.9}", energy(&b));
}
