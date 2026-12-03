//! Render frames to PPM for visual checks: `cargo run --release --example snapshot -- <out_dir>`.
use drivesim::env::{ENV_COUNT, ENV_NAMES};
use drivesim::{Sim, Traffic, CAM_COUNT, MODE_ARCADE, MODE_TRAINER, SEG_LEN};
use std::io::Write;

fn save(s: &Sim, path: &str) {
    let mut f = std::fs::File::create(path).unwrap();
    write!(f, "P6\n{} {}\n255\n", s.w, s.h).unwrap();
    let rgb: Vec<u8> = s.fb.chunks(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
    f.write_all(&rgb).unwrap();
}

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| ".".into());
    for (name, mode, secs, steer) in [("arcade_start", MODE_ARCADE, 0.5, 0.0), ("arcade_fast", MODE_ARCADE, 14.0, 0.15), ("trainer", MODE_TRAINER, 0.0, 0.0)] {
        let mut s = Sim::new(640, 360);
        s.set_mode(mode);
        s.show_line = mode == MODE_ARCADE;
        let n = (secs * 60.0) as usize;
        for i in 0..n.max(1) {
            let wiggle = if i % 120 < 60 { steer } else { -steer };
            s.step(1.0 / 60.0, wiggle, 1.0, 0.0, 0.0);
        }
        s.render();
        save(&s, &format!("{out}/{name}.ppm"));
    }
    let mut s = Sim::new(640, 360);
    s.set_mode(MODE_ARCADE);
    s.step(1.0 / 60.0, 0.0, 0.0, 0.0, 0.0);
    let me = s.position + 1000.0 * 0.84;
    s.traffic = vec![
        Traffic { z: me + SEG_LEN * 6.0, lane: -0.66, speed: 0.0, color: [0x2f, 0x7d, 0xe1] },
        Traffic { z: me + SEG_LEN * 14.0, lane: 0.66, speed: 0.0, color: [0xf5, 0xc4, 0x00] },
        Traffic { z: me + SEG_LEN * 30.0, lane: 0.0, speed: 0.0, color: [0x9b, 0x5d, 0xe5] },
    ];
    s.render();
    save(&s, &format!("{out}/arcade_traffic.ppm"));

    let mut s = Sim::new(640, 360);
    s.set_mode(MODE_ARCADE);
    s.traffic.clear();
    s.show_line = true;
    let hard = s.segs.iter().position(|g| g.curve.abs() > 5.5).unwrap_or(0);
    s.position = (hard as f32 - 30.0) * SEG_LEN;
    let me = ((s.position + 840.0) / SEG_LEN) as usize % s.segs.len();
    s.player_x = s.line.x[me];
    s.speed = s.line.p[me] * drivesim::MAX_SPEED;
    s.render();
    save(&s, &format!("{out}/arcade_line.ppm"));

    // Braking boards (ADR-0003): stand ~120 m before the first braking cue.
    let mut s = Sim::new(640, 360);
    s.set_mode(MODE_ARCADE);
    s.traffic.clear();
    s.show_cues = true;
    let q = *s.cues.iter().find(|q| q.kind == drivesim::cues::CUE_BRAKE).unwrap();
    let back = (120.0 / (SEG_LEN * drivesim::cues::M_PER_UNIT)) as usize;
    s.position = ((q.seg + s.segs.len() - back) as f32 * SEG_LEN - 840.0).rem_euclid(s.track_len);
    s.speed = 0.6 * drivesim::MAX_SPEED;
    s.render();
    save(&s, &format!("{out}/arcade_boards.ppm"));

    // Ghost car (ADR-0002): your best lap ~5 segments ahead on the right.
    let mut s = Sim::new(640, 360);
    s.set_mode(MODE_ARCADE);
    s.traffic.clear();
    s.step(1.0 / 60.0, 0.0, 0.0, 0.0, 0.0);
    s.ghost = Some((((s.player_world_z() + 5.0 * SEG_LEN) / s.track_len).rem_euclid(1.0), 0.5));
    s.render();
    save(&s, &format!("{out}/arcade_ghost.ppm"));

    // Camera presets (ADR-0012): the same moment from chase, close chase and cockpit.
    for cam in 0..CAM_COUNT {
        for (tag, secs, wheel) in [("drive", 9.0, 35.0), ("curve", 16.0, -120.0)] {
            let mut s = Sim::new(640, 360);
            s.set_mode(MODE_ARCADE);
            s.camera = cam;
            s.wheel_deg = Some(wheel);
            for i in 0..(secs * 60.0) as usize {
                s.step(1.0 / 60.0, if i % 120 < 60 { 0.1 } else { -0.1 }, 1.0, 0.0, 0.0);
            }
            let me = s.player_world_z();
            s.traffic.push(Traffic { z: me + SEG_LEN * 8.0, lane: 0.66, speed: 0.0, color: [0x2f, 0x7d, 0xe1] });
            s.render();
            save(&s, &format!("{out}/camera{cam}_{tag}.ppm"));
        }
    }

    // Weather and time of day (ADR-0008): the lamp-lined start straight and a bend with
    // traffic ahead, from the chase and cockpit cameras, in every preset.
    for e in 0..ENV_COUNT {
        let name = ENV_NAMES[e as usize];
        for (tag, cam, secs) in [("start", 0, 3.0), ("bend", 0, 16.0), ("cockpit", 2, 9.0)] {
            let mut s = Sim::new(640, 360);
            s.set_mode(MODE_ARCADE);
            s.set_env(e);
            s.camera = cam;
            s.traffic.clear();
            for i in 0..(secs * 60.0) as usize {
                s.step(1.0 / 60.0, if i % 120 < 60 { 0.1 } else { -0.1 }, 1.0, 0.0, 0.0);
            }
            let me = s.player_world_z();
            s.traffic.push(Traffic { z: me + SEG_LEN * 7.0, lane: 0.66, speed: 0.0, color: [0x2f, 0x7d, 0xe1] });
            s.traffic.push(Traffic { z: me + SEG_LEN * 22.0, lane: -0.66, speed: 0.0, color: [0xf5, 0xc4, 0x00] });
            s.render();
            save(&s, &format!("{out}/env_{name}_{tag}.ppm"));
        }
    }
}
