//! Ghost car (ADR-0002): your own car (body style, paint, plate), see-through, drawn at a
//! recorded lap position.

use drivesim::{CarLook, Sim, LOOK_CLASSIC, LOOK_RETRO, LOOK_SEDAN, MODE_ARCADE, SEG_LEN};

const W: usize = 320;
const H: usize = 180;

fn sim() -> Sim {
    let mut s = Sim::new(W, H);
    s.set_mode(MODE_ARCADE);
    s.traffic.clear();
    s.step(1.0 / 60.0, 0.0, 0.0, 0.0, 0.0);
    s
}

fn frame(s: &mut Sim, ghost: Option<(f32, f32)>) -> Vec<u8> {
    s.ghost = ghost;
    s.render();
    s.fb.clone()
}

/// Pixels that changed, and how many of those moved toward orange (the default paint #ff5500:
/// blending it over the road raises red much more than green).
fn diff(a: &[u8], b: &[u8], x0: usize, x1: usize) -> (usize, usize) {
    let (mut changed, mut orange) = (0, 0);
    for y in 0..H {
        for x in x0..x1 {
            let i = (y * W + x) * 4;
            if a[i..i + 3] != b[i..i + 3] {
                changed += 1;
                let dr = b[i] as i32 - a[i] as i32;
                let dg = b[i + 1] as i32 - a[i + 1] as i32;
                if dr > dg + 15 {
                    orange += 1;
                }
            }
        }
    }
    (changed, orange)
}

fn ahead(s: &Sim, segs: f32) -> f32 {
    ((s.player_world_z() + segs * SEG_LEN) / s.track_len).rem_euclid(1.0)
}

fn look(style: u8, color: [u8; 3], plate: &[u8]) -> CarLook {
    let mut p = *b"        ";
    p[..plate.len()].copy_from_slice(plate);
    CarLook { style, color, plate: p, plate_len: plate.len() }
}

/// Only the ghost's pixels: (index, colour) where the frame with the ghost differs from the
/// frame without it.
fn ghost_pixels(s: &mut Sim) -> Vec<(usize, [u8; 3])> {
    let base = frame(s, None);
    let at = ahead(s, 7.0);
    let g = frame(s, Some((at, 0.6)));
    (0..W * H)
        .filter(|&k| g[k * 4..k * 4 + 3] != base[k * 4..k * 4 + 3])
        .map(|k| (k, [g[k * 4], g[k * 4 + 1], g[k * 4 + 2]]))
        .collect()
}

#[test]
fn ghost_ahead_changes_pixels_in_its_lane() {
    let mut s = sim();
    let base = frame(&mut s, None);
    // Ghost 8 segments ahead, on the right of the road.
    let at = ahead(&s, 8.0);
    let g = frame(&mut s, Some((at, 0.6)));
    let (right, orange) = diff(&base, &g, W / 2, W);
    let (left, _) = diff(&base, &g, 0, W / 2 - W / 10);
    assert!(right > 100, "ghost should change the right half, changed {right}");
    assert!(orange > 50, "ghost should carry the car's orange paint, {orange} orange pixels");
    assert!(left < right / 10, "ghost on the right should barely touch the left ({left} vs {right})");
}

#[test]
fn ghost_is_translucent() {
    let mut s = sim();
    let base = frame(&mut s, None);
    let at = ahead(&s, 6.0);
    let g = frame(&mut s, Some((at, 0.0)));
    // A translucent ghost never paints a pure body-colour pixel over a darker road.
    let c = s.look.color;
    let ghost_only: Vec<usize> = (0..W * H).filter(|&k| g[k * 4..k * 4 + 3] != base[k * 4..k * 4 + 3]).collect();
    let pure = ghost_only.iter().filter(|&&k| g[k * 4] == c[0] && g[k * 4 + 1] == c[1] && g[k * 4 + 2] == c[2]).count();
    assert_eq!(pure, 0, "ghost must blend, found {pure} opaque pixels");
    assert_ne!(base, g);
}

#[test]
fn ghost_behind_the_camera_or_off_is_not_drawn() {
    let mut s = sim();
    let base = frame(&mut s, None);
    let behind = ((s.position - 5.0 * SEG_LEN) / s.track_len).rem_euclid(1.0);
    assert_eq!(frame(&mut s, Some((behind, 0.0))), base, "ghost behind the camera must not draw");
    let far = ahead(&s, 400.0);
    assert_eq!(frame(&mut s, Some((far, 0.0))), base, "ghost past the draw distance must not draw");
}

#[test]
fn nearer_traffic_covers_the_ghost() {
    use drivesim::Traffic;
    let mut s = sim();
    let z = s.player_world_z();
    // Ghost 12 segments ahead; an opaque car 6 ahead in the same lane hides part of it.
    let g = (ahead(&s, 12.0), 0.0);
    let alone = frame(&mut s, Some(g));
    s.traffic = vec![Traffic { z: z + 6.0 * SEG_LEN, lane: 0.0, speed: 0.0, color: [0xf5, 0xc4, 0x00] }];
    let with_car = frame(&mut s, Some(g));
    let car_only = frame(&mut s, None);
    // Inside the near car's outline the ghost (drawn first, farther away) barely shows.
    let px = |f: &[u8], k: usize| [f[k * 4], f[k * 4 + 1], f[k * 4 + 2]];
    s.traffic.clear();
    let empty = frame(&mut s, None);
    let car_mask: Vec<usize> = (0..W * H).filter(|&k| px(&car_only, k) != px(&empty, k)).collect();
    let leaks = car_mask.iter().filter(|&&k| px(&with_car, k) != px(&car_only, k)).count();
    assert!(car_mask.len() > 200, "near car should be visible ({} px)", car_mask.len());
    assert!(leaks * 10 < car_mask.len(), "ghost shows through the nearer car: {leaks} of {} px", car_mask.len());
    let ghost_alone = (0..W * H).filter(|&k| px(&alone, k) != px(&empty, k)).count();
    let ghost_with = (0..W * H).filter(|&k| px(&with_car, k) != px(&car_only, k)).count();
    assert!(ghost_with < ghost_alone, "the near car should hide part of the ghost ({ghost_with} vs {ghost_alone})");
}

#[test]
fn ghost_follows_the_players_car_look() {
    // Green sedan, then blue retro car: the ghost changes with the car you drive.
    let mut s = sim();
    s.look = look(LOOK_SEDAN, [0x20, 0xd0, 0x40], b"GREEN");
    let green = ghost_pixels(&mut s);
    s.look = look(LOOK_RETRO, [0x20, 0x40, 0xf0], b"BLUE");
    let blue = ghost_pixels(&mut s);
    let avg = |px: &[(usize, [u8; 3])], c: usize| px.iter().map(|p| p.1[c] as f32).sum::<f32>() / px.len().max(1) as f32;
    assert!(green.len() > 100 && blue.len() > 100, "ghost visible ({} / {} px)", green.len(), blue.len());
    assert!(avg(&green, 1) > avg(&blue, 1) + 8.0, "green car → greener ghost ({:.0} vs {:.0})", avg(&green, 1), avg(&blue, 1));
    assert!(avg(&blue, 2) > avg(&green, 2) + 8.0, "blue car → bluer ghost ({:.0} vs {:.0})", avg(&blue, 2), avg(&green, 2));
    // A different body style changes the outline, not only the colour.
    let mask = |px: &[(usize, [u8; 3])]| px.iter().map(|p| p.0).collect::<std::collections::BTreeSet<_>>();
    assert_ne!(mask(&green), mask(&blue), "the retro body must not have the sedan's outline");
}

#[test]
fn ghost_uses_the_player_paint() {
    // A red classic car: most ghost pixels lean to red, none to the old cyan ghost tint.
    let mut s = sim();
    s.look = look(LOOK_CLASSIC, [0xe5, 0x48, 0x4d], b"ME");
    let px = ghost_pixels(&mut s);
    assert!(px.len() > 100);
    let red = px.iter().filter(|p| p.1[0] as i32 > p.1[2] as i32 + 10).count();
    let cyan = px.iter().filter(|p| p.1[2] as i32 > p.1[0] as i32 + 20 && p.1[1] as i32 > p.1[0] as i32).count();
    assert!(red * 2 > px.len(), "most ghost pixels lean to the car's red paint ({red} of {})", px.len());
    assert!(cyan * 20 < px.len(), "no cyan ghost tint any more ({cyan} of {})", px.len());
}

// ---- 🎯 Perfect-lap ghost, slot 1 (ADR-0039) ----

fn frame2(s: &mut Sim, best: Option<(f32, f32)>, perfect: Option<(f32, f32)>) -> Vec<u8> {
    s.ghost = best;
    s.ghost2 = perfect;
    s.render();
    s.fb.clone()
}

#[test]
fn perfect_ghost_is_drawn_gold_and_see_through() {
    let mut s = sim();
    let at = ahead(&s, 7.0);
    let base = frame2(&mut s, None, None);
    let g = frame2(&mut s, None, Some((at, -0.6)));
    let px: Vec<[u8; 3]> = (0..W * H).filter(|&k| g[k * 4..k * 4 + 3] != base[k * 4..k * 4 + 3]).map(|k| [g[k * 4], g[k * 4 + 1], g[k * 4 + 2]]).collect();
    assert!(px.len() > 30, "🎯 ghost drew {} pixels", px.len());
    // Gold over the road: red and green both rise, blue stays low.
    let goldish = px.iter().filter(|c| c[0] as i32 > c[2] as i32 + 30 && c[1] as i32 > c[2] as i32 + 10).count();
    assert!(goldish * 2 > px.len(), "only {goldish}/{} pixels look gold", px.len());
    // See-through: no pixel is the pure body colour.
    assert!(!px.iter().any(|c| *c == drivesim::PERFECT_GOLD), "🎯 ghost is opaque");
}

#[test]
fn both_ghosts_draw_at_once_and_slot_0_is_unchanged() {
    let mut s = sim();
    let at = ahead(&s, 7.0);
    let only_best = frame2(&mut s, Some((at, 0.6)), None);
    let both = frame2(&mut s, Some((at, 0.6)), Some((at, -0.6)));
    let only_perfect = frame2(&mut s, None, Some((at, -0.6)));
    assert_ne!(only_best, both, "🎯 adds pixels next to 👻");
    assert_ne!(only_perfect, both, "👻 adds pixels next to 🎯");
    // The C ABI: sim_set_ghost still drives slot 0, sim_set_ghost_n(1) drives slot 1.
    let p: *mut Sim = &mut s;
    drivesim::sim_set_ghost(p, at, 0.6, 1);
    drivesim::sim_set_ghost_n(p, 1, at, -0.6, 1);
    assert_eq!(s.ghost, Some((at, 0.6)));
    assert_eq!(s.ghost2, Some((at, -0.6)));
    drivesim::sim_set_ghost_n(p, 1, at, -0.6, 0);
    drivesim::sim_set_ghost_n(p, 7, at, 0.0, 1); // unknown slot: ignored
    assert_eq!((s.ghost, s.ghost2), (Some((at, 0.6)), None));
}

#[test]
fn corner_windows_tile_the_lap_and_the_line_time_integrates() {
    for real in [None, Some(drivesim::real_tracks::by_key("real-brands-indy").unwrap())] {
        let mut s = sim();
        s.set_real(real);
        let p: *mut Sim = &mut s;
        let n = s.segs.len();
        let k = drivesim::sim_corner_count(p) as usize;
        assert!(k >= 3);
        let mut w = vec![0f32; k * 2];
        drivesim::sim_corner_windows(p, w.as_mut_ptr());
        // Each window starts where the one before ends; together they cover every segment once.
        let mut covered = 0usize;
        for i in 0..k {
            let (from, to) = (w[i * 2] as usize, w[i * 2 + 1] as usize);
            assert_eq!(from, w[((i + k - 1) % k) * 2 + 1] as usize, "window {i} starts where {} ends", (i + k - 1) % k);
            covered += (to + n - from) % n;
        }
        assert_eq!(covered, n, "windows tile the lap");
        // A 🧮 line piece is SEG time 1 / (60 p) per segment: summed over the lap it is the line time.
        let t: f32 = s.line.p.iter().map(|&v| 1.0 / (60.0 * v.max(0.02))).sum();
        assert!((t / s.line.lap_time - 1.0).abs() < 0.01, "{t} vs {}", s.line.lap_time);
    }
}

// ---- 🤝 Friend ghost, slot 2 (ADR-0046) ----

#[test]
fn friend_ghost_is_drawn_purple_see_through_and_in_the_pose() {
    let mut s = sim();
    let at = ahead(&s, 7.0);
    s.ghost3 = None;
    let base = frame2(&mut s, None, None);
    s.ghost3 = Some((at, 0.0));
    s.render();
    let g = s.fb.clone();
    let px: Vec<[u8; 3]> = (0..W * H).filter(|&k| g[k * 4..k * 4 + 3] != base[k * 4..k * 4 + 3]).map(|k| [g[k * 4], g[k * 4 + 1], g[k * 4 + 2]]).collect();
    assert!(px.len() > 30, "🤝 ghost drew {} pixels", px.len());
    // Purple over the road: blue and red above green.
    let purple = px.iter().filter(|c| c[2] as i32 > c[1] as i32 + 20 && c[0] as i32 > c[1] as i32).count();
    assert!(purple * 2 > px.len(), "only {purple}/{} pixels look purple", px.len());
    assert!(!px.iter().any(|c| *c == drivesim::FRIEND_PURPLE), "🤝 ghost is opaque");
    // The C ABI: slot 2 drives ghost3 and leaves slots 0 and 1 alone; the pose carries it for 3D.
    let p: *mut Sim = &mut s;
    drivesim::sim_set_ghost_n(p, 0, 0.0, 0.0, 0);
    drivesim::sim_set_ghost_n(p, 1, 0.0, 0.0, 0);
    drivesim::sim_set_ghost_n(p, 2, at, -0.4, 1);
    assert_eq!((s.ghost, s.ghost2, s.ghost3), (None, None, Some((at, -0.4))));
    let mut pose = [0f32; drivesim::world3d::POSE_LEN];
    drivesim::sim_pose(p, pose.as_mut_ptr());
    assert_eq!(pose[19], 1.0);
    assert!((pose[21] + 0.4).abs() < 1e-6);
    assert_eq!(pose[16], 0.0, "🎯 stays off");
    drivesim::sim_set_ghost_n(p, 2, at, f32::NAN, 1); // bad numbers hide it
    assert_eq!(s.ghost3, None);
}
