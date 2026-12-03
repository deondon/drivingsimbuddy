//! Print the optimal line as a 128-dim vector (64 speed + 64 lateral samples) in JSON.
fn main() {
    let s = drivesim::Sim::new(64, 36);
    let l = &s.line;
    let n = l.p.len();
    let mut v = Vec::with_capacity(128);
    for k in 0..64 { v.push(l.p[k * n / 64]); }
    for k in 0..64 { v.push((l.x[k * n / 64] + 1.0) / 2.0); }
    let brake = l.pedal.iter().filter(|&&q| q < 0).count();
    eprintln!("lap {:.2}s segments {n} brake {brake}", l.lap_time);
    println!("{}", serde_like(&v));
}
fn serde_like(v: &[f32]) -> String {
    format!("[{}]", v.iter().map(|x| format!("{:.4}", x)).collect::<Vec<_>>().join(","))
}
