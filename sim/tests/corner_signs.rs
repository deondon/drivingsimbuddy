//! 🚦 Corner signs coloured by the driver's history (static/cornersigns.js): the page tints a
//! corner's T-number sign, 3·2·1 boards and landmark green / yellow / red with
//! `sim_set_corner_tint`; −1 gives the signs their own colours back.

use drivesim::{ink_on, PropKind, Sim, MODE_ARCADE, SEG_LEN};

const W: usize = 320;
const H: usize = 180;
const GREEN: [u8; 3] = [0x4c, 0xc4, 0x6a];

/// Pixels that read as the tint green (any light level: green well above red and blue).
fn greenish(s: &Sim) -> usize {
    s.fb.chunks(4).filter(|p| p[1] as i32 > p[0] as i32 + 45 && p[1] as i32 > p[2] as i32 + 25).count()
}

/// Park the car `segs_before` segments before segment `i`.
fn park_before(s: &mut Sim, i: usize, segs_before: usize) {
    let n = s.segs.len();
    s.position = ((i + n - segs_before) % n) as f32 * SEG_LEN;
    s.speed = 0.0;
}

fn real_sim() -> Sim {
    let mut s = Sim::new(W, H);
    s.set_mode(MODE_ARCADE);
    s.set_real(Some(0));
    s
}

#[test]
fn every_corner_sign_knows_its_corner() {
    let s = real_sim();
    for (i, p) in s.marks.iter().enumerate() {
        match p.kind {
            PropKind::TurnSign(k) => assert_eq!(p.corner, k, "turn sign T{k} at seg {i}"),
            PropKind::Landmark(_) | PropKind::Board(_) => {
                assert!(p.corner >= 1 && p.corner as usize <= s.corners.len(), "seg {i}: corner {}", p.corner)
            }
            PropKind::SectorSign(_) => assert_eq!(p.corner, 0),
            _ => {}
        }
    }
    // Boards belong to the corner they warn about: that corner's braking cue is at most
    // 300 m (the first board) ahead of them.
    let n = s.segs.len();
    let max_back = (300.0 / (SEG_LEN * drivesim::cues::M_PER_UNIT)).ceil() as usize + 1;
    for (i, p) in s.marks.iter().enumerate().filter(|(_, p)| matches!(p.kind, PropKind::Board(_))) {
        let ahead = s.cues.iter().filter(|q| q.kind == drivesim::cues::CUE_BRAKE && q.corner == p.corner as usize).map(|q| (q.seg + n - i) % n).min();
        assert!(ahead.is_some_and(|d| d <= max_back), "board at seg {i} (T{}): cue {ahead:?} segs ahead", p.corner);
    }
}

#[test]
fn a_tinted_turn_sign_turns_green_and_back() {
    let mut s = real_sim();
    // A turn sign whose corner's own colour is not green (T3's default is green).
    let (seg, id) = s
        .marks
        .iter()
        .enumerate()
        .find_map(|(i, p)| match p.kind {
            PropKind::TurnSign(k) if (k as usize - 1) % 6 != 2 => Some((i, k as usize)),
            _ => None,
        })
        .unwrap();
    park_before(&mut s, seg, 6);
    s.render();
    let plain = s.fb.clone();
    let g0 = greenish(&s);
    assert!(s.set_corner_tint(id, Some(GREEN)));
    s.render();
    let g1 = greenish(&s);
    assert!(g1 > g0 + 40, "T{id} tinted: {g0} → {g1} green pixels");
    // Off again = exactly the old frame.
    s.set_corner_tint(id, None);
    s.render();
    assert_eq!(s.fb, plain, "clearing the tint must restore the sign");
}

#[test]
fn tinted_brake_boards_on_the_arcade_track() {
    let mut s = Sim::new(W, H);
    s.set_mode(MODE_ARCADE);
    s.show_cues = true;
    let (seg, id) = s.boards.iter().enumerate().find(|(_, p)| p.off != 0.0).map(|(i, p)| (i, p.corner as usize)).unwrap();
    assert!(id >= 1, "arcade boards carry their corner");
    park_before(&mut s, seg, 5);
    s.render();
    let g0 = greenish(&s);
    s.set_corner_tint(id, Some(GREEN));
    s.render();
    assert!(greenish(&s) > g0 + 20, "board face should turn green");
}

#[test]
fn tint_ids_are_checked_and_survive_a_mode_switch() {
    let mut s = real_sim();
    let n = s.corners.len();
    assert!(!s.set_corner_tint(0, Some(GREEN)), "id 0 = no corner");
    assert!(s.set_corner_tint(1, Some(GREEN)));
    assert!(s.set_corner_tint(n, Some(GREEN)), "last corner");
    assert!(!s.set_corner_tint(n + 1, Some(GREEN)), "past the last corner");
    // Re-solving the line for another grip keeps the same corners and their tints.
    s.set_mode(drivesim::MODE_TRAINER);
    s.set_mode(MODE_ARCADE);
    if s.corners.len() == n {
        assert_eq!(s.corner_tint[0], Some(GREEN));
    }
    // Another track with a different corner count starts clean.
    s.set_real(Some(1));
    if s.corners.len() != n {
        assert!(s.corner_tint.iter().all(|t| t.is_none()));
    }
}

#[test]
fn corner_windows_cover_the_lap_and_name_each_corner() {
    let s = real_sim();
    let n = s.segs.len();
    let ids: Vec<usize> = (0..n).map(|i| s.corner_at_seg(i)).collect();
    for c in &s.corners {
        assert_eq!(ids[c.apex % n], c.id, "apex of T{} is in its own window", c.id);
    }
    assert!(ids.iter().filter(|&&k| k == 0).count() < n / 4, "most of the lap belongs to a corner");
}

#[test]
fn sign_text_stays_readable_on_every_tint() {
    assert_eq!(ink_on([0x4c, 0xc4, 0x6a]), [0x12, 0x12, 0x12], "green → dark text");
    assert_eq!(ink_on([0xf5, 0xb4, 0x00]), [0x12, 0x12, 0x12], "yellow → dark text");
    assert_eq!(ink_on([0xe5, 0x48, 0x4d]), [0xf2, 0xf2, 0xf2], "red → light text");
    assert_eq!(ink_on([0xff, 0x55, 0x00]), [0x12, 0x12, 0x12], "orange → dark text");
}
