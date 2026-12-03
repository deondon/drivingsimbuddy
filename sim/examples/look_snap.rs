//! 🚘 Car looks + plates: `cargo run --release --example look_snap -- <dir>` (close camera, Arcade).
use drivesim::{CarLook, Sim, CAM_CLOSE, LOOK_CLASSIC, LOOK_HATCH, LOOK_RETRO, LOOK_SEDAN, LOOK_SPORT, MODE_ARCADE};
use std::io::Write;
fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    let looks: [(&str, u8, [u8; 3], &[u8]); 5] = [
        ("corolla", LOOK_SEDAN, [0xc0, 0xc6, 0xd0], b"COROLLA"),
        ("viewt", LOOK_RETRO, [0xe8, 0xdc, 0xbc], b"VIEWT"),
        ("astral", LOOK_SPORT, [0x2f, 0x6d, 0xd8], b"ASTRAL"),
        ("classic", LOOK_CLASSIC, [0xff, 0x55, 0x00], b"CLASSIC"),
        ("hatch", LOOK_HATCH, [0x4c, 0xa0, 0x5a], b"MY CAR"),
    ];
    for (name, style, color, plate) in looks {
        let mut s = Sim::new(640, 360);
        s.set_mode(MODE_ARCADE);
        s.traffic.clear();
        s.camera = CAM_CLOSE;
        let mut p = [b' '; 8];
        p[..plate.len()].copy_from_slice(plate);
        s.look = CarLook { style, color, plate: p, plate_len: plate.len() };
        s.render();
        let mut f = std::fs::File::create(format!("{out}/look_{name}.ppm")).unwrap();
        write!(f, "P6\n640 360\n255\n").unwrap();
        let rgb: Vec<u8> = s.fb.chunks(4).flat_map(|q| [q[0], q[1], q[2]]).collect();
        f.write_all(&rgb).unwrap();
    }
}
