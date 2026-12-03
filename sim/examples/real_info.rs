//! Facts per real track (built-in + local): `cargo run --release --example real_info`.
use drivesim::{real_tracks::TRACKS, sim_real_info, REAL_INFO_N};
fn main() {
    for (i, t) in TRACKS.iter().enumerate() {
        let mut v = [0f32; REAL_INFO_N];
        sim_real_info(i as u32, v.as_mut_ptr());
        println!("{i:2} {:34} {:>6.0} m (official {:>5.0}) · {:>2} corners (official {:>2}) · line lap {:5.1} s · elevation {:4.1} m", t.name, v[1], v[0], v[3], v[2], v[5], v[6]);
    }
}
