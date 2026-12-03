//! Driving sim core: Arcade (plug and play) car physics, tracks and one pseudo-3D road
//! renderer that draws into an RGBA frame.
//! Exposed to the browser as a plain C ABI over wasm32 (no bindgen).

// Cargo features: `arcade` is the Arcade game. Other features add more modes on the same core.
pub mod car;
pub mod car_state;
pub mod corners;
pub mod cues;
pub mod env;
pub mod racing_line;
pub mod real_tracks;
pub mod track_gen;
pub mod tyre_spec;
pub mod world3d;

use car_state::{rpm_to_rad, CarState as Drivetrain};
use corners::{Corner, CornerAcc, CornerStats};
use racing_line::RacingLine;
use track_gen::TrackSpec;
use env::Env;
use std::f32::consts::PI;

pub const SEG_LEN: f32 = 200.0;
const RUMBLE_LEN: usize = 3;
/// World scale: 180 units = 1 m (see UNITS_PER_M). Road half-width 6.1 m = 3 lanes of ~4 m.
const ROAD_W: f32 = 1100.0;
const LANES: usize = 3;
/// Chase camera: 2.3 m above the road, 6 m behind the car, 90° field of view.
const CAM_H: f32 = 414.0;
const CAM_BEHIND: f32 = 1080.0;
const FOV_DEG: f32 = 90.0;
/// 👓 Calm camera (ADR-0048): the field of view is this much narrower.
pub const CALM_FOV_CUT: f32 = 10.0;

/// Camera presets (ADR-0012). Render-only: physics, laps, stats and replays never read them.
pub const CAM_CHASE: u32 = 0;
pub const CAM_CLOSE: u32 = 1;
pub const CAM_COCKPIT: u32 = 2;
pub const CAM_COUNT: u32 = 3;

/// Eye height, eye distance behind the car's reference point, horizon row (fraction of the
/// screen height) and whether the player's car sprite is drawn.
#[derive(Clone, Copy)]
struct CamPreset {
    h: f32,
    behind: f32,
    horizon: f32,
    sprite: bool,
}

const CAMS: [CamPreset; CAM_COUNT as usize] = [
    // Chase: 2.3 m up, 6 m behind.
    CamPreset { h: CAM_H, behind: CAM_BEHIND, horizon: 0.5, sprite: true },
    // Close chase: 1.6 m up, 4 m behind.
    CamPreset { h: 288.0, behind: 720.0, horizon: 0.5, sprite: true },
    // Cockpit: driver's eye 1.1 m up at the car; horizon raised so the road shows above the dash.
    CamPreset { h: 198.0, behind: 0.0, horizon: 0.44, sprite: false },
];
/// 330 m of road ahead.
const DRAW_DIST: usize = 300;
/// Segments (~90 m) over which the drawn line eases from the car into the optimal line.
const LINE_BLEND: usize = 80;
/// Car width 1.9 m in world units.
const CAR_W: f32 = 342.0;
/// Barriers stand just outside the kerb (road half-width = 1); the car stops against them.
const WALL_X: f32 = 1.2;
const WALL_LIMIT: f32 = 1.12;
/// Grass: fraction of tyre grip left, and drag in speed fractions per second (~1.1 g).
const OFFROAD_GRIP: f32 = 0.55;
const OFFROAD_DRAG: f32 = 0.16;
/// Time constant of the car's yaw response to steering (s).
const STEER_LAG: f32 = 0.12;
pub const MAX_SPEED: f32 = SEG_LEN * 60.0;
/// Road units per metre: MAX_SPEED units/s is 240 km/h.
pub(crate) const UNITS_PER_M: f32 = MAX_SPEED / (240.0 / 3.6);
/// Lateral load per unit of segment curve at top speed, in units of g:
/// bend radius R = SEG_LEN_m / (MAP_TURN · curve) ≈ 317 m / curve and v_max = 66.7 m/s,
/// so v²/(R·g) = (speed fraction)² · curve · 1.43.
pub const LAT_G_PER_CURVE: f32 = 1.43;
/// Tyre grip in g: real sports-car grip for Clutch School and Dynamic Track, forgiving in Arcade.
pub const GRIP_REAL: f32 = 1.0;
pub const GRIP_ARCADE: f32 = 1.8;
/// ⏱️ A lap with all four wheels off the road for longer than this (s) does not count.
pub const LIMITS_S: f32 = 0.5;
/// Segment under the car when the camera position wraps (CAM_BEHIND / SEG_LEN).
pub const START_SEG: usize = 5;
/// Arcade physics, in speed fractions per second: a sports car (0–100 km/h ≈ 4.5 s,
/// braking ≈ 1.3 g, engine braking + aero drag when coasting).
pub(crate) const ARCADE_ACCEL: f32 = 1.0 / 9.0;
pub(crate) const ARCADE_ACCEL_FADE: f32 = 0.6;
pub(crate) const ARCADE_BRAKE: f32 = 0.2;
pub(crate) const ARCADE_COAST: f32 = 0.03;
pub(crate) const ARCADE_DRAG: f32 = 0.04;
pub const MODE_TRAINER: u32 = 0;
pub const MODE_ARCADE: u32 = 1;
/// 🚦 Daily Drive (ADR-0013): the town in `city.rs`.
pub const MODE_DAILY: u32 = 2;
pub const EV_CRASH: u32 = 16;
const START_MODE: u32 = MODE_ARCADE;
const TRAFFIC_N: usize = 24;
const TRAFFIC_LANES: [f32; 3] = [-0.66, 0.0, 0.66];
/// Sprite-list index of 🏎️ rival 0 (ADR-0044); traffic uses 0.., the ghosts usize::MAX and MAX − 1.
const RIVAL_IDX: usize = usize::MAX - 64;
/// Arcade gear bands as a fraction of MAX_SPEED (upper bound of gear n).
const ARCADE_BANDS: [f32; 6] = [0.16, 0.3, 0.45, 0.6, 0.78, 1.01];

type Rgb = [u8; 3];
const RUMBLE: [Rgb; 2] = [[0xf0, 0xf0, 0xf0], [0xff, 0x55, 0x00]];
const LANE: Rgb = [0xd8, 0xd8, 0xd8];
const WHITE: Rgb = [0xf2, 0xf2, 0xf2];
/// Ghost car (ADR-0002): cool cyan, drawn translucent.
pub const GHOST_ALPHA: f32 = 0.45;
/// 🎯 Perfect-lap ghost body colour (warning amber of the fleet palette, #f5b400).
pub const PERFECT_GOLD: Rgb = [245, 180, 0];
/// 🤝 Friend ghost body colour (ADR-0046): purple, so it never looks like 👻 or 🎯.
pub const FRIEND_PURPLE: Rgb = [169, 112, 255];
const BLACK: Rgb = [0x0a, 0x0a, 0x0c];
// Cockpit (ADR-0012).
pub const DASH: Rgb = [0x16, 0x16, 0x1a];
const DASH_LIP: Rgb = [0x34, 0x34, 0x3a];
const PILLAR: Rgb = [0x0e, 0x0e, 0x11];
const PILLAR_EDGE: Rgb = [0x2c, 0x2c, 0x33];
const DIAL: Rgb = [0x08, 0x08, 0x0a];
const DIAL_RIM: Rgb = [0x5a, 0x5a, 0x62];
const RIM: Rgb = [0x22, 0x22, 0x27];
const SPOKE: Rgb = [0x2a, 0x2a, 0x30];
const HUB: Rgb = [0x1a, 0x1a, 0x1e];

/// Write `v` in decimal into `out` (no leading zeros); returns the number of digits.
fn format_num(v: u32, out: &mut [u8]) -> usize {
    let s = v.to_string();
    let k = s.len().min(out.len());
    out[..k].copy_from_slice(&s.as_bytes()[..k]);
    k
}

/// 3×5 dot pattern, row-major from the top-left bit (bit 14).
fn glyph(c: u8) -> u16 {
    let rows: [u8; 5] = match c {
        b'0' => [7, 5, 5, 5, 7],
        b'1' => [2, 6, 2, 2, 7],
        b'2' => [7, 1, 7, 4, 7],
        b'3' => [7, 1, 7, 1, 7],
        b'4' => [5, 5, 7, 1, 1],
        b'5' => [7, 4, 7, 1, 7],
        b'6' => [7, 4, 7, 5, 7],
        b'7' => [7, 1, 1, 2, 2],
        b'8' => [7, 5, 7, 5, 7],
        b'9' => [7, 5, 7, 1, 7],
        b'N' => [5, 7, 7, 5, 5],
        b'R' => [6, 5, 6, 5, 5],
        b'D' => [6, 5, 5, 5, 6],
        b'A' => [2, 5, 7, 5, 5],
        b'B' => [6, 5, 6, 5, 6],
        b'C' => [3, 4, 4, 4, 3],
        b'E' => [7, 4, 6, 4, 7],
        b'F' => [7, 4, 6, 4, 4],
        b'G' => [3, 4, 5, 5, 3],
        b'H' => [5, 5, 7, 5, 5],
        b'I' => [7, 2, 2, 2, 7],
        b'J' => [1, 1, 1, 5, 2],
        b'K' => [5, 5, 6, 5, 5],
        b'L' => [4, 4, 4, 4, 7],
        b'M' => [5, 7, 7, 5, 5],
        b'O' => [2, 5, 5, 5, 2],
        b'P' => [6, 5, 6, 4, 4],
        b'Q' => [2, 5, 5, 6, 3],
        b'S' => [3, 4, 2, 1, 6],
        b'T' => [7, 2, 2, 2, 2],
        b'U' => [5, 5, 5, 5, 7],
        b'V' => [5, 5, 5, 5, 2],
        b'W' => [5, 5, 7, 7, 5],
        b'X' => [5, 5, 2, 5, 5],
        b'Y' => [5, 5, 2, 2, 2],
        b'Z' => [7, 1, 2, 4, 7],
        b'-' => [0, 0, 7, 0, 0],
        _ => [0; 5],
    };
    rows.iter().fold(0u16, |acc, &r| (acc << 3) | r as u16)
}
const TRAFFIC_COLORS: [Rgb; 6] = [
    [0x2f, 0x7d, 0xe1],
    [0x2f, 0xc4, 0xb2],
    [0xf5, 0xc4, 0x00],
    [0xe8, 0xe8, 0xee],
    [0x9b, 0x5d, 0xe5],
    [0x4c, 0xc4, 0x6a],
];

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum PropKind {
    #[default]
    Pine,
    /// Roadside reflector post (every ~9 m): the main cue for speed.
    Post,
    Palm,
    Lamp,
    Billboard,
    /// Braking board (ADR-0003): white board with this many black bars (3, 2, 1).
    Board(u8),
    /// 🏁 Real tracks (ADR-0016): corner number sign ("T3"), black with a white number.
    TurnSign(u8),
    /// 🏁 A landmark that makes this corner look different: style = corner id % LANDMARKS.
    Landmark(u8),
    /// 🏁 Sector line board ("S2", "S3"): yellow.
    SectorSign(u8),
}

/// 🏁 Brake board size in world units (panel = the top 60 %).
pub const BOARD_W: f32 = 900.0;
pub const BOARD_H: f32 = 1500.0;
/// Turn signs are drawn at this multiple of the base sign size.
pub const SIGN_SCALE: f32 = 2.0;
/// Turn-sign colours (background, text) by turn number: text on orange / amber is dark.
const TURN_COLORS: [(Rgb, Rgb); 6] = [
    ([0xff, 0x55, 0x00], [0x12, 0x12, 0x12]),
    ([0x2f, 0x7d, 0xe1], [0xf2, 0xf2, 0xf2]),
    ([0x2e, 0x9e, 0x4f], [0xf2, 0xf2, 0xf2]),
    ([0x9b, 0x5d, 0xe5], [0xf2, 0xf2, 0xf2]),
    ([0xf5, 0xb4, 0x00], [0x12, 0x12, 0x12]),
    ([0xe5, 0x48, 0x4d], [0xf2, 0xf2, 0xf2]),
];

/// Height on screen (px) of a roadside panel `panel_units` tall, `dist_m` ahead, on a screen
/// `screen_w` px wide (the props' projection: u = (w / 2) / distance in units).
pub fn mark_panel_px(panel_units: f32, dist_m: f32, screen_w: f32) -> f32 {
    panel_units * (screen_w / 2.0) / (dist_m * UNITS_PER_M).max(1.0)
}

/// Landmark styles (ADR-0016): grandstand, bridge over the road, water tower, big coloured
/// billboard, flag poles, marshal tower.
pub const LANDMARKS: u8 = 6;

#[derive(Clone, Copy, Default)]
pub struct Prop {
    /// Offset in road half-widths from centre; 0 = empty slot.
    pub off: f32,
    pub kind: PropKind,
    /// 🚦 Corner this sign belongs to (1-based id; 0 = none): its face takes the corner's
    /// `corner_tint` (green / yellow / red from the driver's history, static/cornersigns.js).
    pub corner: u8,
}

#[derive(Clone, Copy)]
pub struct Segment {
    pub curve: f32,
    pub y1: f32,
    pub y2: f32,
    pub props: [Prop; 2],
    /// 📏 Road half-width here, metres (ADR-0040). The default lap and generated laps keep
    /// `ROAD_HALF_M`; real tracks carry their own. `player_x` stays −1..1 of THIS width.
    pub half_w: f32,
    /// 📏 Kerbs (ADR-0040): `KERB_L` / `KERB_R` bits, plus `KERB_KNOWN` when the track says where
    /// its kerbs are. 0 = the old look: rumble strips on both edges, no kerb in track limits.
    pub kerb: u8,
}

impl Default for Segment {
    fn default() -> Segment {
        Segment { curve: 0.0, y1: 0.0, y2: 0.0, props: [Prop::default(); 2], half_w: ROAD_HALF_M, kerb: 0 }
    }
}

/// 📏 Road half-width of the default lap in metres (6.1 m).
pub const ROAD_HALF_M: f32 = ROAD_W / UNITS_PER_M;
/// 📏 Kerb bits in `Segment::kerb`: left (x < 0), right (x > 0), and "this track's kerbs are known".
pub const KERB_L: u8 = 1;
pub const KERB_R: u8 = 2;
pub const KERB_KNOWN: u8 = 0x80;
/// 📏 Kerb width outside the road edge (m): legal to drive on, it rumbles.
pub const KERB_M: f32 = 1.0;

impl Segment {
    /// Width scale against the default lap (exactly 1.0 there, so old laps and replays are unchanged).
    pub fn ws(&self) -> f32 {
        self.half_w / ROAD_HALF_M
    }

    /// Kerb on the side of `x` (sign), as a fraction of this half-width (0 if none).
    pub fn kerb_rel(&self, x: f32) -> f32 {
        let bit = if x < 0.0 { KERB_L } else { KERB_R };
        if self.kerb & bit != 0 {
            KERB_M / self.half_w
        } else {
            0.0
        }
    }

    /// ⏱️ Track limits: |x| past this on the side of `x` = all four wheels off (road edge +
    /// kerb + half the car).
    pub fn limit_x(&self, x: f32) -> f32 {
        1.0 + CAR_W / (ROAD_W * self.ws()) / 2.0 + self.kerb_rel(x)
    }
}

#[derive(Clone, Copy)]
pub struct Traffic {
    pub z: f32,
    pub lane: f32,
    pub speed: f32,
    pub color: [u8; 3],
}

#[derive(Clone, Copy, Default)]
struct Proj {
    x: f32,
    y: f32,
    w: f32,
    scale: f32,
    cam_z: f32,
    /// 📏 Road width scale here (ADR-0040): `w` already includes it; sprites placed in
    /// half-widths multiply by it.
    ws: f32,
}

/// 🚘 How the player's car looks (render only): body style, paint and licence plate.
#[derive(Clone, Copy, Debug)]
pub struct CarLook {
    /// LOOK_* style.
    pub style: u8,
    pub color: Rgb,
    pub plate: [u8; 8],
    pub plate_len: usize,
}
pub const LOOK_SEDAN: u8 = 0;
pub const LOOK_RETRO: u8 = 1;
pub const LOOK_SPORT: u8 = 2;
pub const LOOK_CLASSIC: u8 = 3;
pub const LOOK_HATCH: u8 = 4;
impl Default for CarLook {
    fn default() -> Self {
        CarLook { style: LOOK_CLASSIC, color: [0xff, 0x55, 0x00], plate: *b"DRIVE   ", plate_len: 5 }
    }
}

pub struct Sim {
    pub w: usize,
    pub h: usize,
    pub fb: Vec<u8>,
    pub segs: Vec<Segment>,
    /// 📏 Replays recorded before ADR-0040 (no `width=` in the header) drive every track at the
    /// old fixed width with no kerbs. Survives `reset`.
    pub fixed_width: bool,
    pub track_len: f32,
    pub position: f32,
    /// Road units per second.
    pub speed: f32,
    pub player_x: f32,
    pub lap_time: f32,
    pub last_lap: f32,
    pub laps: u32,
    pub car: Drivetrain,
    pub mode: u32,
    pub traffic: Vec<Traffic>,
    /// Practice options (persist across resets): walls at the road edge, and other cars on/off.
    pub barriers: bool,
    pub traffic_on: bool,
    wall_touch: bool,
    pub overtakes: u32,
    pub map: Vec<f32>,
    pub line: RacingLine,
    /// (x, target speed fraction, pedal) per segment, for the browser and RuVector.
    pub line_flat: Vec<f32>,
    pub show_line: bool,
    /// Per segment: segments until the next braking zone on the line (0 = braking here,
    /// u16::MAX = none in range). Drives the brake pre-warning stripes on the line.
    brake_ahead: Vec<u16>,
    /// The drawn line starts under the car: (segment where it starts, car's lateral x there).
    /// Over the next LINE_BLEND segments it eases into the optimal line. Display only.
    line_blend: Option<(usize, f32)>,
    /// Dynamic Track spec; None = the fixed default lap.
    pub spec: Option<TrackSpec>,
    /// 🏁 Real track (ADR-0016): index into `real_tracks::TRACKS`; wins over `spec`.
    pub real: Option<usize>,
    /// 🏁 Real-track landmarks per segment (300/200/100 boards, turn signs, landmarks,
    /// sector boards); always drawn on a real track. Empty on other laps.
    pub marks: Vec<Prop>,
    /// ⏱️ Sector lines (segments): sector 1 ends at [0], sector 2 at [1], sector 3 at the line.
    pub sector_marks: [usize; 2],
    /// Sector lines passed in order this lap (0..=2); a lap counts only if both were passed.
    next_sector: u8,
    /// Lap time when each sector line was passed this lap.
    sector_t: [f32; 2],
    /// Sector times of the last finished lap (s).
    pub last_sectors: [f32; 3],
    /// Seconds with all four wheels off the road this lap (track limits).
    limits_t: f32,
    /// The last finished lap counts: both sector lines passed forwards and track limits kept.
    pub last_valid: bool,
    /// Why the last lap did not count: 0 ok, 1 sector line missed (e.g. reversed over the line), 2 track limits.
    pub last_invalid: u8,
    pub lap_stats: LapStats,
    pub last_stats: LapStats,
    /// Rolling lap vector: the most recent pass through each of the VEC_BINS track bins.
    lap_vec: [f32; LAPVEC_N],
    /// Snapshot of `lap_vec` when the last lap finished (zeros before the first lap).
    pub last_vec: [f32; LAPVEC_N],
    vec_bin: usize,
    /// Numbered corners of the current track (ADR-0005).
    pub corners: Vec<Corner>,
    corner_acc: CornerAcc,
    /// Per-corner result of the last finished lap (empty before the first lap).
    pub last_corners: Vec<CornerStats>,
    /// Coaching cues of the current line, in lap order (ADR-0003).
    pub cues: Vec<cues::Cue>,
    /// Braking boards per segment (off = 0: none); drawn only while `show_cues`.
    pub boards: Vec<Prop>,
    /// 🚦 Sign tint per corner (index = id − 1; None = the sign's own colours). Set from the
    /// page (`sim_set_corner_tint`); kept while the corner count stays the same.
    pub corner_tint: Vec<Option<Rgb>>,
    pub show_cues: bool,
    /// Ghost car of the best lap (ADR-0002): (lap progress 0..1, lateral x like `player_x`).
    /// None = not drawn. The browser sets it every frame from the recorded best lap.
    /// 🎯 Perfect-lap ghost (ADR-0039), slot 1: progress 0..1 and lateral x. Drawn gold.
    pub ghost2: Option<(f32, f32)>,
    /// 🤝 Friend ghost (ADR-0046), slot 2: an imported `.dsghost` lap. Drawn purple.
    pub ghost3: Option<(f32, f32)>,
    pub ghost: Option<(f32, f32)>,
    /// Opacity applied to every span while drawing (1 = opaque; the ghost draws at GHOST_ALPHA).
    paint_a: f32,
    prev_steer: f32,
    /// Steering-input rate (1/s) for the steering damping in the force feedback.
    steer_rate: f32,
    crash_t: f32,
    /// 👓 Calm camera (ADR-0048): no shake, no rumble/bob, field of view −10°. Render-only.
    pub calm: bool,
    lap_pending: f32,
    started: bool,
    hill_offset: f32,
    cam_depth: f32,
    player_z: f32,
    steer_vis: f32,
    throttle: f32,
    brake: f32,
    t: f32,
    clip: Vec<f32>,
    /// 📏 Kerb bits of the segment drawn in each row (for the barriers).
    row_kerb: Vec<u8>,
    p1s: Vec<Proj>,
    p2s: Vec<Proj>,
    /// Car road height minus camera height, for drawing the player car in place.
    car_dy: f32,
    /// Camera preset (CAM_*), render-only.
    pub camera: u32,
    /// Real steering-wheel angle in degrees (+ = right) for the cockpit wheel; None = from the steer input.
    pub wheel_deg: Option<f32>,
    /// Horizon row of the current frame as a fraction of the height.
    horizon: f32,
    /// Lateral speed across the road (half-widths/s), lagging the steering.
    lat_v: f32,
    /// Traffic's current speeds (they slow for corners); `Traffic::speed` is the cruise.
    traffic_v: Vec<f32>,
    /// Weather / time of day preset (env::ENV_*, ADR-0008): grip, braking and palette.
    pub env: u32,
    /// 🚘 Player car's look (persists across resets).
    pub look: CarLook,
    /// 🎨 Draw the software frame in `sim_step` (off while the page's 3D view draws, ADR-0017).
    pub render_on: bool,
}

fn blank_vec() -> [f32; LAPVEC_N] {
    let mut v = [0.0; LAPVEC_N];
    v[VEC_BINS..].fill(0.5);
    v
}

/// Euclidean distance between two lap vectors.
pub fn vec_dist(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>().sqrt()
}

fn ease_in(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * p * p
}

fn ease_in_out(a: f32, b: f32, p: f32) -> f32 {
    a + (b - a) * (-(p * PI).cos() / 2.0 + 0.5)
}

/// Readable text colour on a sign face: dark on light faces (orange, green, yellow, red), light
/// on dark ones (red keeps white text, like TURN_COLORS). Weighted brightness > 0.42 = dark ink.
pub fn ink_on(bg: Rgb) -> Rgb {
    let l = (0.2126 * bg[0] as f32 + 0.7152 * bg[1] as f32 + 0.0722 * bg[2] as f32) / 255.0;
    if l > 0.42 { [0x12, 0x12, 0x12] } else { [0xf2, 0xf2, 0xf2] }
}

fn mix(c: Rgb, d: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        (c[0] as f32 + (d[0] as f32 - c[0] as f32) * t) as u8,
        (c[1] as f32 + (d[1] as f32 - c[1] as f32) * t) as u8,
        (c[2] as f32 + (d[2] as f32 - c[2] as f32) * t) as u8,
    ]
}

/// Scale a colour by an ambient light level (k >= 1 leaves it as is).
fn dim(c: Rgb, k: f32) -> Rgb {
    if k >= 1.0 {
        c
    } else {
        let k = k.max(0.0);
        [(c[0] as f32 * k) as u8, (c[1] as f32 * k) as u8, (c[2] as f32 * k) as u8]
    }
}

fn shade(c: Rgb, k: f32) -> Rgb {
    if k >= 0.0 {
        mix(c, [255, 255, 255], k)
    } else {
        mix(c, [0, 0, 0], -k)
    }
}

/// Deterministic 0..1 hash.
fn hash(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9e37_79b9) ^ 0x85eb_ca6b;
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    (x & 0xff_ffff) as f32 / 0x100_0000 as f32
}

/// 🎛️ Total steering-wheel torque, −1..1 (+ = pulls the wheel right), for any car in any mode:
/// - caster + kingpin centring: some even when parked (kingpin "jacking" lifts the car), strong
///   once rolling at turning speed, easing off at motorway speed where the tyres take over;
///   scaled by the car's weight (front-axle load);
/// - the front tyres' aligning torque (`aligning`): loads up in a bend, light at the limit;
/// - damping on the steering rate, so a released wheel comes back without swinging past centre.
/// `steer` = steering input −1..1 (full lock), `steer_rate` its rate (1/s).
pub fn steering_torque(steer: f32, steer_rate: f32, kmh: f32, mass: f32, grip_use: f32) -> f32 {
    let kmh = kmh.abs();
    let pct = (kmh / 240.0).min(1.0);
    let caster = caster_stiffness(kmh, mass);
    let tyre_gain = TYRE_FFB * (pct / 0.2).min(1.0);
    let s = steer.abs().max(grip_use);
    // Direction fades in over the first 5% of lock instead of `signum()`: with the road's grip
    // use setting the size, a sign flip at centre threw the whole force left/right every frame
    // as the steering jittered around straight ahead (playtest 2026-11-28: vibration over 100 km/h).
    let dir = (steer / TYRE_DIR_RAMP).clamp(-1.0, 1.0);
    let tyre = aligning(s) * -dir * tyre_gain;
    // Damping DERIVED from the centring stiffness near centre (caster + the tyre curve's slope at
    // zero slip) and the rim inertia: c = 2ζ√(kJ), slightly under-damped like a real rack.
    let k = caster + tyre_gain * ALIGN_SLOPE0;
    let damp = -steer_rate * 2.0 * STEER_ZETA * (k * STEER_J).sqrt();
    (-steer * caster + tyre + damp).clamp(-1.0, 1.0)
}

/// Caster + kingpin centring stiffness (torque per unit of steer): some when parked (kingpin
/// jacking), full once rolling at ~15 km/h, easing at motorway speed; × front-axle load.
pub fn caster_stiffness(kmh: f32, mass: f32) -> f32 {
    let load = (mass / 1160.0).clamp(0.5, 1.6);
    // Playtest (2026-11-24): the first version (1.2 at 15 km/h) returned too weakly through the G29's
    // gear friction; low-speed return doubled, motorway feel kept close to the tested one.
    load * (0.5 + 1.9 * (kmh / 15.0).min(1.0)) * (1.0 - 0.6 * ((kmh - 30.0) / 60.0).clamp(0.0, 1.0))
}

/// Tyre aligning-torque share of the wheel force.
const TYRE_FFB: f32 = 0.7;
/// Steer (fraction of full lock) over which the tyre torque's direction fades in from centre.
const TYRE_DIR_RAMP: f32 = 0.05;
/// Slope of `aligning` at zero slip: (1 + T_CASTER) / 0.2756.
const ALIGN_SLOPE0: f32 = 1.05 / 0.275_625;
/// Rim + motor inertia of a G29 in these normalised units (steer −1..1 = full lock).
pub const STEER_J: f32 = 0.04;
/// Damping ratio: a real rack is slightly under-damped.
pub const STEER_ZETA: f32 = 0.7;

/// Normalised aligning torque for lateral demand `s` (fraction of grip; > 1 = sliding): peak 1.0.
pub fn aligning(s: f32) -> f32 {
    const T_CASTER: f32 = 0.05; // mechanical trail, as a fraction of the pneumatic trail t0
    let s = s.max(0.0);
    let fy = s.min(1.0); // lateral force grows with demand up to the grip limit
    let trail = (1.0 - s).max(0.0) + T_CASTER;
    // Peak of s·(1 − s + 0.05) is at s = 0.525: 0.2756.
    fy * trail / 0.275_625
}

/// Blend `c` over one RGBA pixel with alpha `a8` in 0..=256 (integer maths).
#[inline]
fn blend_px(px: &mut [u8], c: Rgb, a8: u32) {
    let k = 256 - a8;
    px[0] = ((px[0] as u32 * k + c[0] as u32 * a8) >> 8) as u8;
    px[1] = ((px[1] as u32 * k + c[1] as u32 * a8) >> 8) as u8;
    px[2] = ((px[2] as u32 * k + c[2] as u32 * a8) >> 8) as u8;
    px[3] = 255;
}

/// Segments from each segment to the next braking segment of the line (wrapping), capped.
fn brake_ahead(pedal: &[i8]) -> Vec<u16> {
    let n = pedal.len();
    let mut out = vec![u16::MAX; n];
    if n == 0 {
        return out;
    }
    // Two passes backwards round the lap so the zones near the line wrap correctly.
    let mut d = u16::MAX;
    for k in (0..2 * n).rev() {
        let i = k % n;
        d = if pedal[i] == racing_line::PEDAL_BRAKE { 0 } else { d.saturating_add(1) };
        if k < n {
            out[i] = d;
        }
    }
    out
}

/// 📏 The old fixed road: default half-width, no kerbs (ADR-0040 replays of older logs).
pub fn flatten_width(segs: &mut [Segment]) {
    for g in segs.iter_mut() {
        g.half_w = ROAD_HALF_M;
        g.kerb = 0;
    }
}

pub(crate) fn add_road(segs: &mut Vec<Segment>, enter: usize, hold: usize, leave: usize, curve: f32, dy: f32) {
    let start_y = segs.last().map(|s| s.y2).unwrap_or(0.0);
    let end_y = start_y + dy * SEG_LEN;
    let total = (enter + hold + leave) as f32;
    for n in 0..(enter + hold + leave) {
        let c = if n < enter {
            ease_in(0.0, curve, n as f32 / enter as f32)
        } else if n < enter + hold {
            curve
        } else {
            ease_in_out(curve, 0.0, (n - enter - hold) as f32 / leave as f32)
        };
        let y1 = segs.last().map(|s| s.y2).unwrap_or(0.0);
        let y2 = ease_in_out(start_y, end_y, (n + 1) as f32 / total);
        segs.push(Segment { curve: c, y1, y2, ..Segment::default() });
    }
}

pub fn build_track() -> Vec<Segment> {
    let mut s = Vec::new();
    let r = &mut s;
    add_road(r, 25, 25, 25, 0.0, 0.0);
    add_road(r, 50, 50, 50, 0.0, 20.0);
    add_road(r, 50, 50, 50, 4.0, 0.0);
    add_road(r, 50, 50, 50, -3.0, -20.0);
    add_road(r, 25, 25, 25, 0.0, 10.0);
    add_road(r, 25, 25, 25, 0.0, -10.0);
    add_road(r, 50, 50, 50, -4.0, 0.0);
    add_road(r, 50, 50, 50, 4.0, 30.0);
    add_road(r, 50, 50, 50, 2.0, -20.0);
    add_road(r, 50, 50, 50, -2.0, 0.0);
    add_road(r, 50, 50, 50, 6.0, 0.0);
    add_road(r, 25, 25, 25, 0.0, 0.0);
    add_road(r, 100, 100, 100, -2.0, 40.0);
    let back = -s.last().unwrap().y2 / SEG_LEN;
    add_road(&mut s, 100, 100, 100, -2.0, back);
    add_road(&mut s, 25, 25, 25, 0.0, 0.0);
    decorate(&mut s);
    s
}

/// Roadside props: lamp pairs every 16 segments, palms/pines/billboards between.
pub(crate) fn decorate(s: &mut [Segment]) {
    let len = s.len();
    for i in 12..len {
        if i % 8 == 4 {
            // Reflector posts both sides, just off the kerb.
            s[i].props = [Prop { off: -1.2, kind: PropKind::Post, corner: 0 }, Prop { off: 1.2, kind: PropKind::Post, corner: 0 }];
            continue;
        }
        if i % 16 == 0 {
            s[i].props = [Prop { off: -1.3, kind: PropKind::Lamp, corner: 0 }, Prop { off: 1.3, kind: PropKind::Lamp, corner: 0 }];
            continue;
        }
        if i % 5 != 0 {
            continue;
        }
        let r = hash(i as u32);
        let side = if hash(i as u32 * 7 + 3) < 0.5 { -1.0 } else { 1.0 };
        // Palms on the coast half of the lap, pines inland, billboards near the straights.
        let coastal = i < len / 2;
        let (kind, off) = if r < 0.12 && s[i].curve.abs() < 0.5 {
            (PropKind::Billboard, 1.8 + r * 3.0)
        } else if coastal == (r < 0.7) {
            (PropKind::Palm, 1.5 + r * 1.6)
        } else {
            (PropKind::Pine, 1.6 + r * 1.8)
        };
        s[i].props[0] = Prop { off: side * off, kind, corner: 0 };
        if hash(i as u32 * 13 + 1) < 0.35 {
            s[i].props[1] = Prop { off: -side * (2.2 + r), kind: if coastal { PropKind::Palm } else { PropKind::Pine }, corner: 0 };
        }
    }
}

/// Per-lap driving stats for the Dynamic Track coach (see `LapStats::to_array`).
#[derive(Clone, Copy, Default, Debug)]
pub struct LapStats {
    pub time: f32,
    pub optimal: f32,
    pub offroad: f32,
    pub crashes: f32,
    pub overtakes: f32,
    dev_sum: f32,
    steer_sum: f32,
    ratio_sum: f32,
    pub max_x: f32,
    pub overspeed: f32,
    slow_sum: f32,
    slow_time: f32,
    exit_sum: f32,
    exit_time: f32,
}

pub const LAPSTATS_N: usize = 12;
/// Lap vector (ADR-0001): VEC_BINS speed fractions, then VEC_BINS lateral positions as (x+1)/2.
/// Same layout as the optimal-line vector in `data/racing-lines.rvf`.
pub const VEC_BINS: usize = 64;
pub const LAPVEC_N: usize = VEC_BINS * 2;

impl LapStats {
    /// [time, optimal, offroad_s, crashes, overtakes, line_dev, steer_rate, speed_ratio,
    ///  max_x, bend_overspeed_s, bend_shortfall, exit_ratio]
    pub fn to_array(&self) -> [f32; LAPSTATS_N] {
        let t = self.time.max(1e-3);
        [
            self.time,
            self.optimal,
            self.offroad,
            self.crashes,
            self.overtakes,
            self.dev_sum / t,
            self.steer_sum / t,
            self.ratio_sum / t,
            self.max_x,
            self.overspeed,
            if self.slow_time > 0.0 { self.slow_sum / self.slow_time } else { 0.0 },
            if self.exit_time > 0.0 { self.exit_sum / self.exit_time } else { 1.0 },
        ]
    }
}

/// Points per map vertex: one vertex every MAP_STEP segments.
pub const MAP_STEP: usize = 5;

/// Heading change per unit of segment curve on the bird's-eye map (tuned by eye:
/// the sharpest bends come out near 90° and the lap never crosses itself).
pub(crate) const MAP_TURN: f32 = 0.0035;

/// Bird's-eye layout of the track as (x, y, elevation) triplets in 0..1.
/// The pseudo-3D curves are not true geometry, so each bend keeps its direction
/// and relative size, a gentle bias makes the lap turn one full circle, and the
/// leftover gap is spread along the lap so the loop closes.
pub fn build_map(segs: &[Segment]) -> Vec<f32> {
    let total: f32 = segs.iter().map(|s| s.curve).sum();
    let target = if total < 0.0 { -2.0 * PI } else { 2.0 * PI };
    let bias = (target - MAP_TURN * total) / segs.len() as f32;
    let mut pts = Vec::with_capacity(segs.len() + 1);
    let (mut x, mut y, mut a) = (0.0f32, 0.0f32, 0.0f32);
    pts.push((x, y));
    for s in segs {
        a += s.curve * MAP_TURN + bias;
        x += a.sin();
        y -= a.cos();
        pts.push((x, y));
    }
    let n = pts.len() - 1;
    let (gx, gy) = (pts[n].0 - pts[0].0, pts[n].1 - pts[0].1);
    for (i, p) in pts.iter_mut().enumerate() {
        let f = i as f32 / n as f32;
        p.0 -= gx * f;
        p.1 -= gy * f;
    }
    let (mut x0, mut x1, mut y0, mut y1) = (f32::MAX, f32::MIN, f32::MAX, f32::MIN);
    for &(x, y) in &pts {
        x0 = x0.min(x);
        x1 = x1.max(x);
        y0 = y0.min(y);
        y1 = y1.max(y);
    }
    let span = (x1 - x0).max(y1 - y0).max(1e-3);
    let (ox, oy) = ((span - (x1 - x0)) / 2.0, (span - (y1 - y0)) / 2.0);
    let (e0, e1) = segs.iter().fold((f32::MAX, f32::MIN), |(lo, hi), s| (lo.min(s.y1), hi.max(s.y1)));
    let erange = (e1 - e0).max(1.0);
    let mut out = Vec::new();
    for i in (0..=n).step_by(MAP_STEP) {
        let (x, y) = pts[i];
        let e = segs[i.min(segs.len() - 1)].y1;
        out.extend_from_slice(&[(x - x0 + ox) / span, (y - y0 + oy) / span, (e - e0) / erange]);
    }
    out
}

fn spawn_traffic(track_len: f32, count: usize) -> Vec<Traffic> {
    (0..count)
        .map(|i| Traffic {
            // The first car sits a short way up the road so there is traffic from the start.
            z: SEG_LEN * 25.0 + i as f32 * track_len / count.max(1) as f32,
            lane: TRAFFIC_LANES[i % 3],
            speed: MAX_SPEED * (0.22 + 0.25 * hash(i as u32 + 99)),
            color: TRAFFIC_COLORS[i % TRAFFIC_COLORS.len()],
        })
        .collect()
}

/// Signed distance a→b along a looped track, in (-len/2, len/2].
fn wrap_diff(d: f32, len: f32) -> f32 {
    let d = d.rem_euclid(len);
    if d > len / 2.0 {
        d - len
    } else {
        d
    }
}

/// 🏎️ Rivals seam (ADR-0050 E0): the Arcade-only build has no rivals.
impl Sim {
    fn racing(&self) -> bool {
        false
    }
    fn rival_count(&self) -> usize {
        0
    }
    fn rival_z(&self, _k: usize) -> Option<f32> {
        None
    }
}

impl Sim {
    pub fn new(w: usize, h: usize) -> Sim {
        Sim::new_with(w, h, None, None)
    }

    /// Segments for a lap: a real track, a generated one, or the default lap.
    fn make_segs(spec: Option<TrackSpec>, real: Option<usize>) -> Vec<Segment> {
        match (real.and_then(|i| real_tracks::TRACKS.get(i)), spec) {
            (Some(t), _) => t.build(),
            (None, Some(sp)) => track_gen::generate(sp),
            (None, None) => build_track(),
        }
    }

    /// Traffic cars on the current lap: the coach decides on its laps; real tracks get the
    /// default lap's density (about 8 cars per km).
    fn traffic_count(&self) -> usize {
        if self.real.is_some() {
            // The default lap is 2175 segments (2.4 km) with TRAFFIC_N cars.
            return ((self.track_len / SEG_LEN) as usize * TRAFFIC_N / 2175).clamp(6, 50);
        }
        self.spec.map(|s| s.traffic()).unwrap_or(TRAFFIC_N)
    }

    fn new_with(w: usize, h: usize, spec: Option<TrackSpec>, real: Option<usize>) -> Sim {
        let real = real.filter(|&i| i < real_tracks::TRACKS.len());
        let spec = if real.is_some() { None } else { spec };
        let segs = Sim::make_segs(spec, real);
        let line = racing_line::solve(&segs, LAT_G_PER_CURVE / GRIP_REAL);
        let ahead = brake_ahead(&line.pedal);
        let map = build_map(&segs);
        let line_flat = (0..segs.len()).flat_map(|i| [line.x[i], line.p[i], line.pedal[i] as f32]).collect();
        let track_len = segs.len() as f32 * SEG_LEN;
        let n_segs = segs.len();
        let mut corners = if real.is_some() { corners::corners_real(&segs, corners::REAL_CORNERS) } else { corners::corners(&segs) };
        corners::fit_windows(&mut corners, &line.p);
        let cue_list = cues::cues(&corners, &line);
        let boards = cues::boards(&corners, &cue_list, segs.len());
        let corner_acc = CornerAcc::new(segs.len(), true);
        let cam_depth = 1.0 / ((FOV_DEG / 2.0) * PI / 180.0).tan();
        Sim {
            w,
            h,
            fb: vec![0; w * h * 4],
            segs,
            fixed_width: false,
            track_len,
            position: 0.0,
            speed: 0.0,
            player_x: 0.0,
            lap_time: 0.0,
            last_lap: 0.0,
            laps: 0,
            car: Drivetrain::default(),
            mode: START_MODE,
            traffic: Vec::new(),
            barriers: false,
            traffic_on: true,
            wall_touch: false,
            overtakes: 0,
            map,
            line,
            line_flat,
            show_line: false,
            brake_ahead: ahead,
            line_blend: Some((START_SEG, 0.0)),
            spec,
            real,
            marks: Vec::new(),
            sector_marks: [n_segs / 3, n_segs * 2 / 3],
            next_sector: 0,
            sector_t: [0.0; 2],
            last_sectors: [0.0; 3],
            limits_t: 0.0,
            last_valid: false,
            last_invalid: 0,
            lap_stats: LapStats::default(),
            last_stats: LapStats::default(),
            lap_vec: blank_vec(),
            last_vec: [0.0; LAPVEC_N],
            vec_bin: usize::MAX,
            corners,
            corner_acc,
            last_corners: Vec::new(),
            cues: cue_list,
            boards,
            corner_tint: Vec::new(),
            show_cues: false,
            prev_steer: 0.0,
            steer_rate: 0.0,
            crash_t: 0.0,
            calm: false,
            lap_pending: -1.0,
            started: false,
            hill_offset: 0.0,
            cam_depth,
            player_z: CAM_BEHIND,
            steer_vis: 0.0,
            throttle: 0.0,
            brake: 0.0,
            t: 0.0,
            clip: vec![0.0; DRAW_DIST],
            row_kerb: vec![0; DRAW_DIST],
            p1s: vec![Proj::default(); DRAW_DIST],
            p2s: vec![Proj::default(); DRAW_DIST],
            car_dy: -CAM_H,
            camera: CAM_CHASE,
            wheel_deg: None,
            horizon: 0.5,
            lat_v: 0.0,
            traffic_v: Vec::new(),
            ghost: None,
            ghost2: None,
            ghost3: None,
            paint_a: 1.0,
            env: env::ENV_SUNSET,
            look: CarLook::default(),
            render_on: true,
        }
    }

    /// 👓 Calm camera (ADR-0048): render-only, physics is unchanged (tests/comfort.rs).
    pub fn set_calm(&mut self, on: bool) {
        self.calm = on;
        self.cam_depth = 1.0 / ((self.fov_deg() / 2.0) * PI / 180.0).tan();
    }

    /// Horizontal field of view of the classic view in degrees (calm = 10° narrower).
    pub fn fov_deg(&self) -> f32 {
        if self.calm { FOV_DEG - CALM_FOV_CUT } else { FOV_DEG }
    }

    pub fn reset(&mut self) {
        let (w, h, mode, show, spec, cue) = (self.w, self.h, self.mode, self.show_line, self.spec, self.show_cues);
        let (camera, wheel, env) = (self.camera, self.wheel_deg, self.env);
        let (barriers, traffic_on, car_spec) = (self.barriers, self.traffic_on, self.car.spec.clone());
        let (look, real, calm, fixed_width) = (self.look, self.real, self.calm, self.fixed_width);
        *self = Sim::new_with(w, h, spec, real);
        self.set_calm(calm);
        self.fixed_width = fixed_width;
        if fixed_width {
            flatten_width(&mut self.segs);
        }
        self.look = look;
        self.barriers = barriers;
        self.traffic_on = traffic_on;
        self.car.spec = car_spec;
        self.env = env;
        self.camera = camera;
        self.wheel_deg = wheel;
        self.show_line = show;
        self.show_cues = cue;
        self.set_mode(mode);
    }

    pub fn set_mode(&mut self, mode: u32) {
        // 🕹️ The Arcade-only build has one mode.
        let mode = {
            let _ = mode;
            MODE_ARCADE
        };
        self.mode = mode;
        self.resolve_line();
        if mode == MODE_ARCADE {
            let n = self.traffic_count();
            self.traffic = if self.traffic_on { spawn_traffic(self.track_len, n) } else { Vec::new() };
            self.car.engine_on = true;
            self.car.gear = 1;
            return;
        }
    }



    /// Swap in a new lap while driving (the coach does this at the start line).
    /// Position, speed, lap count and lateral position carry over; `None` = default lap.
    pub fn set_track(&mut self, spec: Option<TrackSpec>) {
        let mut segs = Sim::make_segs(spec, None);
        if self.fixed_width {
            flatten_width(&mut segs);
        }
        self.real = None;
        self.map = build_map(&segs);
        self.track_len = segs.len() as f32 * SEG_LEN;
        self.segs = segs;
        self.spec = spec;
        self.resolve_line();
        self.position = self.position.rem_euclid(self.track_len);
        // A new track's line may start in another lane: draw it from under the car.
        self.line_blend = Some((self.player_seg(), self.player_x));
        if self.mode == MODE_ARCADE {
            let n = self.traffic_count();
            self.traffic = if self.traffic_on { spawn_traffic(self.track_len, n) } else { Vec::new() };
        }
        self.lap_stats = LapStats { optimal: self.line.lap_time, ..LapStats::default() };
        self.lap_vec = blank_vec();
        self.vec_bin = usize::MAX;
        self.corner_acc = CornerAcc::new(self.segs.len(), self.speed.abs() < MAX_SPEED * 0.05);
    }

    /// 🏁 Drive a real track (ADR-0016), or `None` = back to the default lap. The car goes
    /// back to the start line, stopped (the coach's generated laps are dropped).
    pub fn set_real(&mut self, real: Option<usize>) {
        self.real = real.filter(|&i| i < real_tracks::TRACKS.len());
        self.spec = None;
        self.reset();
    }

    /// Optimal-line vector for the current track (same layout as `last_vec`).
    pub fn line_vector(&self) -> [f32; LAPVEC_N] {
        let n = self.segs.len();
        let mut v = [0.0; LAPVEC_N];
        for k in 0..VEC_BINS {
            let i = k * n / VEC_BINS;
            v[k] = self.line.p[i].clamp(0.0, 1.5);
            v[VEC_BINS + k] = ((self.line.x[i] + 1.0) / 2.0).clamp(0.0, 1.5);
        }
        v
    }

    /// Record speed and lateral position on entry to each track bin (skipped bins are filled too).
    fn sample_vec(&mut self) {
        let n = self.segs.len();
        let bin = self.player_seg() * VEC_BINS / n;
        if bin == self.vec_bin {
            return;
        }
        let pct = (self.speed.abs() / MAX_SPEED).clamp(0.0, 1.5);
        let lat = ((self.player_x + 1.0) / 2.0).clamp(0.0, 1.5);
        // Fill forward from the previous bin (at most a few bins per frame).
        let mut k = if self.vec_bin == usize::MAX { bin } else { (self.vec_bin + 1) % VEC_BINS };
        for _ in 0..VEC_BINS {
            self.lap_vec[k] = pct;
            self.lap_vec[VEC_BINS + k] = lat;
            if k == bin {
                break;
            }
            k = (k + 1) % VEC_BINS;
        }
        self.vec_bin = bin;
    }


    /// Racing-line lateral x to DRAW at segment `idx`: the optimal line, eased in from the car's
    /// position after a track change or a reset (smoothstep over LINE_BLEND segments).
    pub fn line_x_drawn(&self, idx: usize) -> f32 {
        let x = self.line.x[idx];
        let Some((s0, x0)) = self.line_blend else { return x };
        let n = self.segs.len();
        let d = (idx + n - s0 % n) % n;
        if d >= LINE_BLEND {
            return x;
        }
        let t = d as f32 / LINE_BLEND as f32;
        let k = t * t * (3.0 - 2.0 * t);
        x0 + (x - x0) * k
    }

    /// 🎛️ Steering-wheel force from the front tyres' aligning torque (ADR-0015 I1), −1..1
    /// (+ = pulls the wheel right). Brush-model shape: Mz = Fy·(t(s) + t_caster), with the
    /// pneumatic trail t(s) = t0·(1 − s) falling to 0 at the grip limit (s = 1). So the wheel loads
    /// up in a bend, peaks at about half the grip, and goes light as the front tyres start to slide.
    /// `s` = lateral demand as a fraction of grip: what the driver asks (steer) or what the road
    /// forces (grip use above 1 = sliding). Fades out below walking pace (parking is friction).
    pub fn ffb_torque(&self) -> f32 {
        let pct = (self.speed.abs() / MAX_SPEED).min(1.0);
        let town: Option<f32> = None;
        let grip_use = match town {
            Some(g) => g,
            None => {
                let k = self.k_lat() / if self.offroad() { OFFROAD_GRIP } else { 1.0 };
                k * pct * pct * self.segs[self.seg_index(self.position + self.player_z)].curve.abs()
            }
        };
        steering_torque(self.steer_vis, self.steer_rate, self.speed_kmh(), self.car.spec.mass, grip_use)
    }

    /// Segment under the player's car (the camera sits `player_z` behind it).
    pub fn player_seg(&self) -> usize {
        self.seg_index(self.position + self.player_z)
    }

    /// World z of the player's car (compare with `Traffic::z`).
    pub fn player_world_z(&self) -> f32 {
        self.position + self.player_z
    }

    fn seg_index(&self, z: f32) -> usize {
        ((z.rem_euclid(self.track_len) / SEG_LEN).floor() as usize) % self.segs.len()
    }

    /// Grip in use for the current mode (g).
    pub fn grip(&self) -> f32 {
        // 🧑‍🏫 Arcade coach laps (FOCUS_LADDER) keep Arcade grip; the old skill drills use real grip.
        let arcade_lap = self.spec.map_or(true, |s| track_gen::is_ladder(s.focus));
        let dry = if self.mode == MODE_ARCADE && arcade_lap { GRIP_ARCADE } else { GRIP_REAL };
        dry * self.pal().grip
    }

    /// Current weather / time-of-day preset (ADR-0008).
    pub fn pal(&self) -> &'static Env {
        env::get(self.env)
    }

    /// Switch weather / time of day. Grip and braking change, so the line, cues and
    /// corner windows are solved again; the lap clock and position carry on.
    pub fn set_env(&mut self, id: u32) {
        let id = if id < env::ENV_COUNT { id } else { env::ENV_SUNSET };
        if id == self.env {
            return;
        }
        self.env = id;
        self.resolve_line();
        self.lap_stats.optimal = self.line.lap_time;
    }

    /// Fog fraction (0 = clear, 1 = only fog colour) at `n` segments from the camera.
    pub fn fog_at(&self, n: f32) -> f32 {
        1.0 - 1.0 / ((n / DRAW_DIST as f32).powi(2) * self.pal().fog_density).exp()
    }

    /// Cornering factor: steer needed per (speed fraction · curve) to hold a bend.
    pub fn k_lat(&self) -> f32 {
        LAT_G_PER_CURVE / self.grip()
    }

    fn resolve_line(&mut self) {
        self.line = racing_line::solve_with(&self.segs, self.k_lat(), self.pal().brake);
        if self.real.is_some() {
            racing_line::limit_crossings(&mut self.line.x);
        }
        self.line_flat = (0..self.segs.len()).flat_map(|i| [self.line.x[i], self.line.p[i], self.line.pedal[i] as f32]).collect();
        self.corners = if self.real.is_some() { corners::corners_real(&self.segs, corners::REAL_CORNERS) } else { corners::corners(&self.segs) };
        corners::fit_windows(&mut self.corners, &self.line.p);
        self.cues = cues::cues(&self.corners, &self.line);
        self.boards = cues::boards(&self.corners, &self.cues, self.segs.len());
        self.brake_ahead = brake_ahead(&self.line.pedal);
        let n = self.segs.len();
        self.sector_marks = [n / 3, n * 2 / 3];
        self.marks = if self.real.is_some() { self.real_marks() } else { Vec::new() };
        if self.corner_tint.len() != self.corners.len() {
            self.corner_tint = vec![None; self.corners.len()];
        }
    }

    /// 🚦 Tint the signs of corner `id` (1-based); None = their own colours. False = no such corner.
    pub fn set_corner_tint(&mut self, id: usize, rgb: Option<Rgb>) -> bool {
        if id == 0 || id > self.corners.len() {
            return false;
        }
        if self.corner_tint.len() != self.corners.len() {
            self.corner_tint = vec![None; self.corners.len()];
        }
        self.corner_tint[id - 1] = rgb;
        true
    }

    fn tint_of(&self, corner: u8) -> Option<Rgb> {
        if corner == 0 {
            return None;
        }
        self.corner_tint.get(corner as usize - 1).copied().flatten()
    }

    /// 🚦 Corner (1-based id) whose analysis window holds segment `i`; 0 = none.
    pub fn corner_at_seg(&self, i: usize) -> usize {
        self.corners
            .iter()
            .find(|c| if c.from <= c.to { i >= c.from && i < c.to } else { i >= c.from || i < c.to })
            .map_or(0, |c| c.id)
    }

    /// 🏁 Landmarks for a real track (ADR-0016), so every corner can be told apart and found
    /// again: 3 · 2 · 1 brake boards at 300 / 200 / 100 m, a turn-number sign just before each
    /// corner and a landmark on its outside at the apex (style by corner number), and sector
    /// boards at the two sector lines.
    /// Test hook: the real-track landmark props per segment.
    pub fn real_marks_for_test(&self) -> Vec<Prop> {
        self.real_marks()
    }

    fn real_marks(&self) -> Vec<Prop> {
        let n = self.segs.len();
        let mut out = cues::boards_at(&self.corners, &self.cues, n, &cues::REAL_BOARD_M);
        // First free segment at or before `i` (walking back up to 12 segments).
        let place = |out: &mut Vec<Prop>, i: usize, p: Prop| {
            for d in 0..12 {
                let j = (i + n - d) % n;
                if out[j].off == 0.0 {
                    out[j] = p;
                    return;
                }
            }
        };
        for c in &self.corners {
            let outside = -c.sign;
            place(&mut out, (c.start + n - 8) % n, Prop { off: outside * 1.45, kind: PropKind::TurnSign(c.id.min(255) as u8), corner: c.id.min(255) as u8 });
            place(&mut out, c.apex % n, Prop { off: outside * 2.6, kind: PropKind::Landmark(((c.id - 1) % LANDMARKS as usize) as u8), corner: c.id.min(255) as u8 });
        }
        for (k, &m) in self.sector_marks.iter().enumerate() {
            place(&mut out, m, Prop { off: 1.45, kind: PropKind::SectorSign(k as u8 + 2), corner: 0 });
        }
        out
    }

    /// Corner label for the co-driver and the HUD: "Turn 3 · Paddock Hill" on a real track
    /// (the OSM name of the road at the apex, if any), "Turn 3" elsewhere.
    pub fn corner_label(&self, id: usize) -> String {
        let Some(c) = self.corners.iter().find(|c| c.id == id) else { return String::new() };
        let name = self.real.and_then(|i| real_tracks::TRACKS.get(i)).map_or("", |t| t.name_at(c.apex as f32 / self.segs.len() as f32));
        if name.is_empty() {
            format!("Turn {id}")
        } else {
            format!("Turn {id} · {name}")
        }
    }

    /// Other cars on or off. Off clears them at once; on respawns them in Arcade.
    pub fn set_traffic(&mut self, on: bool) {
        self.traffic_on = on;
        if !on {
            self.traffic.clear();
            self.traffic_v.clear();
        } else if self.mode == MODE_ARCADE && self.traffic.is_empty() && !self.racing() {
            let n = self.traffic_count();
            self.traffic = spawn_traffic(self.track_len, n);
        }
    }

    /// Walls at the road edge: the car cannot leave the track; it scrapes and slows.
    fn wall_physics(&mut self, dt: f32) {
        if !self.barriers {
            self.wall_touch = false;
            return;
        }
        let side = self.player_x.signum();
        // 📏 A kerb (ADR-0040) moves the wall out by its width.
        let wall = WALL_LIMIT + self.segs[self.player_seg()].kerb_rel(self.player_x);
        if self.player_x.abs() <= wall {
            self.wall_touch = false;
            return;
        }
        let hit_speed = self.speed.abs() / MAX_SPEED;
        let outward = self.lat_v * side > 0.0;
        self.player_x = side * wall;
        if outward {
            self.lat_v = -self.lat_v * 0.15;
        }
        // Scraping the wall: a firm drag, and a real crash on the first hard hit.
        let scrub = (1.0 - 0.9 * dt).clamp(0.0, 1.0);
        self.speed *= scrub;
        self.car.v *= scrub;
        if !self.wall_touch && hit_speed > 0.2 && self.crash_t <= 0.0 {
            self.speed *= 0.75;
            self.car.v *= 0.75;
            self.crash_t = 0.6;
            self.car.events |= EV_CRASH;
        }
        self.wall_touch = true;
    }

    /// Off the paved road: past the edge and past the kerb when there is one (ADR-0040).
    pub fn offroad(&self) -> bool {
        self.player_x.abs() > 1.0 + self.segs[self.player_seg()].kerb_rel(self.player_x)
    }

    /// 📏 Road half-width under the car (m).
    pub fn half_w(&self) -> f32 {
        self.segs[self.player_seg()].half_w
    }

    pub fn speed_kmh(&self) -> f32 {
        self.car.v.abs() * 3.6
    }

    pub fn take_lap(&mut self) -> f32 {
        let l = self.lap_pending;
        self.lap_pending = -1.0;
        l
    }

    /// Plug-and-play physics: no clutch, automatic gears, cannot stall.
    fn arcade_step(&mut self, dt: f32, throttle: f32, brake: f32) {
        let pct = self.speed / MAX_SPEED;
        self.speed += throttle * ARCADE_ACCEL * (1.0 - ARCADE_ACCEL_FADE * pct) * MAX_SPEED * dt;
        self.speed -= brake * ARCADE_BRAKE * self.pal().brake * MAX_SPEED * dt;
        self.speed -= (1.0 - throttle) * (ARCADE_COAST + ARCADE_DRAG * pct * pct) * MAX_SPEED * dt;
        // Grass: heavy drag at any real speed (~1.1 g), so running wide always costs time.
        if self.offroad() && self.speed > MAX_SPEED * 0.12 {
            self.speed -= OFFROAD_DRAG * MAX_SPEED * dt;
        }
        self.speed = self.speed.clamp(0.0, MAX_SPEED);
        let pct = self.speed / MAX_SPEED;
        let g = ARCADE_BANDS.iter().position(|&b| pct < b).unwrap_or(5);
        let lo = if g == 0 { 0.0 } else { ARCADE_BANDS[g - 1] };
        let frac = ((pct - lo) / (ARCADE_BANDS[g] - lo)).clamp(0.0, 1.0);
        let rpm = if self.speed < 1.0 { 900.0 + throttle * 2500.0 } else { 1500.0 + 4800.0 * frac };
        let prev_v = self.car.v;
        self.car.v = self.speed / UNITS_PER_M;
        self.car.accel = if dt > 0.0 { (self.car.v - prev_v) / dt } else { 0.0 };
        self.car.w_e = rpm_to_rad(rpm);
        self.car.gear = g as i32 + 1;
        self.car.engine_on = true;
        self.car.throttle = throttle;
    }

    fn update_traffic(&mut self, dt: f32) {
        let me = self.position + self.player_z;
        let len = self.track_len;
        let n = self.segs.len();
        if self.traffic_v.len() != self.traffic.len() {
            self.traffic_v = self.traffic.iter().map(|c| c.speed).collect();
        }
        for i in 0..self.traffic.len() {
            let before = wrap_diff(self.traffic[i].z - me, len);
            // Traffic drives like people: cruise on straights, slow to a safe 80% of the
            // ideal corner speed (looking ~40 m ahead), with gentle accel and braking.
            let seg = ((self.traffic[i].z / SEG_LEN) as usize) % n;
            let ahead = (0..36).map(|k| self.line.p[(seg + k) % n]).fold(1.0f32, f32::min);
            let target = self.traffic[i].speed.min(ahead * 0.8 * MAX_SPEED);
            let v = &mut self.traffic_v[i];
            *v += (target - *v).clamp(-0.18 * MAX_SPEED * dt, 0.06 * MAX_SPEED * dt);
            let cur = *v;
            let c = &mut self.traffic[i];
            c.z = (c.z + cur * dt).rem_euclid(len);
            let after = wrap_diff(c.z - (me + self.speed * dt), len);
            if before > 0.0 && after <= 0.0 && before < SEG_LEN * 4.0 {
                self.overtakes += 1;
            }
            let near = after > -SEG_LEN * 0.3 && after < SEG_LEN * 0.9;
            let ws = self.segs[seg].ws();
            if near && (self.player_x - c.lane).abs() < CAR_W / (ROAD_W * ws) && self.speed > cur && self.crash_t <= 0.0 {
                self.speed = cur * 0.6;
                self.player_x += if self.player_x >= c.lane { 0.18 } else { -0.18 };
                self.crash_t = 0.6;
                self.car.events |= EV_CRASH;
            }
        }
        self.crash_t = (self.crash_t - dt).max(0.0);
    }

    pub fn step(&mut self, dt: f32, steer: f32, throttle: f32, brake: f32, clutch: f32) {
        let dt = dt.clamp(0.0, 0.05);
        let steer = steer.clamp(-1.0, 1.0);
        let throttle = throttle.clamp(0.0, 1.0);
        let brake = brake.clamp(0.0, 1.0);
        let seg = self.segs[self.seg_index(self.position + self.player_z)];
        // 🕹️ The Arcade-only build always drives Arcade physics (it has no clutch).
        let _ = clutch;
        if self.mode == MODE_ARCADE || true {
            self.arcade_step(dt, throttle, brake);
            self.update_traffic(dt);
        } else {
        }
        let pct = (self.speed.abs() / MAX_SPEED).min(1.0);
        let dx = dt * 2.0 * pct;

        if self.started || self.speed != 0.0 {
            self.accumulate_stats(dt, steer);
        }
        let z0 = self.position;
        self.position += dt * self.speed;
        // ⏱️ Track limits: all four wheels off the road (car half-width ≈ 0.16 half-widths),
        // past the kerb where there is one (ADR-0040).
        if self.started && self.player_x.abs() > seg.limit_x(self.player_x) {
            self.limits_t += dt;
        }
        if self.position >= self.track_len {
            self.position -= self.track_len;
            self.laps += 1;
            let s2 = self.sector_t[1];
            self.last_sectors = [self.sector_t[0], s2 - self.sector_t[0], self.lap_time - s2];
            self.last_invalid = if self.next_sector < 2 { 1 } else if self.limits_t > LIMITS_S { 2 } else { 0 };
            self.last_valid = self.last_invalid == 0;
            self.next_sector = 0;
            self.limits_t = 0.0;
            self.last_lap = self.lap_time;
            self.lap_pending = self.lap_time;
            self.lap_time = 0.0;
            self.last_stats = LapStats { time: self.last_lap, optimal: self.line.lap_time, ..self.lap_stats };
            self.lap_stats = LapStats { optimal: self.line.lap_time, ..LapStats::default() };
            self.last_vec = self.lap_vec;
            self.last_corners = self.corner_acc.finish(&self.corners, &self.line);
            self.corner_acc = CornerAcc::new(self.segs.len(), self.speed.abs() < MAX_SPEED * 0.05);
        } else if self.position < 0.0 {
            // Backwards over the line: this lap's sector lines have to be passed again.
            self.position += self.track_len;
            self.next_sector = 0;
        } else {
            for k in 0..2 {
                let mz = self.sector_marks[k] as f32 * SEG_LEN;
                if z0 < mz && self.position >= mz && self.next_sector as usize == k {
                    self.sector_t[k] = self.lap_time;
                    self.next_sector = k as u8 + 1;
                } else if z0 >= mz && self.position < mz && self.next_sector as usize > k {
                    self.next_sector = k as u8;
                }
            }
        }

        // Lateral motion per second: 2·pct·(steer − k_lat·pct²·curve): over the grip limit
        // the car slides wide. The car takes ~0.12 s to build up a turn (yaw response),
        // so sawing at the wheel is slower than one smooth input.
        // Off the road the tyres have ~55% of their grip: the car keeps sliding wide.
        let k = self.k_lat() / if self.offroad() { OFFROAD_GRIP } else { 1.0 };
        let target_rate = if dt > 0.0 { (dx / dt) * (steer - k * pct * pct * seg.curve) } else { 0.0 };
        self.lat_v += (target_rate - self.lat_v) * (dt / STEER_LAG).min(1.0);
        // 📏 lat_v is in default half-widths (6.1 m) per second, i.e. metres: on a narrow part
        // the same sideways speed uses more of the road (ADR-0040; ×1 on the default lap).
        self.player_x += self.lat_v * dt / seg.ws();
        self.player_x = self.player_x.clamp(-2.5, 2.5);
        self.wall_physics(dt);
        if self.started || self.speed != 0.0 {
            self.sample_vec();
        }

        if self.speed != 0.0 {
            self.started = true;
        }
        if let Some((s0, _)) = self.line_blend {
            let n = self.segs.len();
            let d = (self.player_seg() + n - s0 % n) % n;
            if d > LINE_BLEND && d < n / 2 {
                self.line_blend = None;
            }
        }
        if self.started {
            self.lap_time += dt;
        }
        self.hill_offset += seg.curve * pct * dt * 30.0;
        let sv = self.steer_vis + (steer - self.steer_vis) * (dt * 10.0).min(1.0);
        if dt > 0.0 {
            self.steer_rate = (sv - self.steer_vis) / dt;
        }
        self.steer_vis = sv;
        self.throttle = throttle;
        self.brake = brake;
        self.t += dt;
    }

    fn accumulate_stats(&mut self, dt: f32, steer: f32) {
        let n = self.segs.len();
        let i = self.seg_index(self.position + self.player_z);
        let off = self.offroad();
        let st = &mut self.lap_stats;
        let pct = self.speed.abs() / MAX_SPEED;
        let ideal = self.line.p[i].max(0.05);
        st.time += dt;
        if off {
            st.offroad += dt;
        }
        if self.car.events & EV_CRASH != 0 && self.crash_t > 0.59 {
            st.crashes += 1.0;
        }
        st.dev_sum += (self.player_x - self.line.x[i]).abs() * dt;
        if dt > 0.0 {
            st.steer_sum += ((steer - self.prev_steer) / dt).abs().min(20.0) * dt;
        }
        self.prev_steer = steer;
        st.ratio_sum += (pct / ideal).min(1.5) * dt;
        st.max_x = st.max_x.max(self.player_x.abs());
        let curve = self.segs[i].curve.abs();
        if curve > 2.0 {
            if pct > ideal * 1.05 {
                st.overspeed += dt;
            }
            st.slow_sum += ((ideal - pct) / ideal).max(0.0) * dt;
            st.slow_time += dt;
        } else {
            // "Exit" = the stretch just after a bend.
            let back = (i + n - 15) % n;
            if self.segs[back].curve.abs() > 2.0 {
                st.exit_sum += (pct / ideal).min(1.2) * dt;
                st.exit_time += dt;
            }
        }
        st.overtakes = self.overtakes as f32;
        self.corner_acc.add(i, dt, pct, self.player_x, self.line.x[i], self.line.p[i]);
    }

    fn project(&self, wz: f32, cam_x: f32, cam_y: f32, cam_z: f32, wy: f32) -> Proj {
        let cz = wz - cam_z;
        let scale = self.cam_depth / cz;
        let hw = self.w as f32 / 2.0;
        let hh = self.h as f32 * self.horizon;
        Proj {
            x: hw + scale * (-cam_x) * hw,
            // Square pixels: vertical uses the horizontal scale (16:9 → ~59° vertical FOV).
            y: hh - scale * (wy - cam_y) * hw,
            w: scale * ROAD_W * hw,
            scale,
            cam_z: cz,
            ws: 1.0,
        }
    }

    // ---- pixel helpers ----

    fn put(&mut self, x: usize, y: usize, c: Rgb) {
        let i = (y * self.w + x) * 4;
        if let Some(px) = self.fb.get_mut(i..i + 4) {
            px.copy_from_slice(&[c[0], c[1], c[2], 255]);
        }
    }

    fn blend(&mut self, x: usize, y: usize, c: Rgb, a: f32) {
        let i = (y * self.w + x) * 4;
        let a8 = (a.clamp(0.0, 1.0) * 256.0) as u32;
        if let Some(px) = self.fb.get_mut(i..i + 4) {
            blend_px(px, c, a8);
        }
    }

    fn hspan(&mut self, y: usize, x0: f32, x1: f32, c: Rgb, a: f32) {
        let a = a * self.paint_a;
        let xs = x0.round().max(0.0) as usize;
        let xe = x1.round().min(self.w as f32).max(0.0) as usize;
        if xs >= xe || y >= self.h {
            return;
        }
        let row = &mut self.fb[(y * self.w + xs) * 4..(y * self.w + xe) * 4];
        if a >= 0.999 {
            let px = [c[0], c[1], c[2], 255];
            for q in row.chunks_exact_mut(4) {
                q.copy_from_slice(&px);
            }
        } else if a > 0.002 {
            let a8 = (a * 256.0) as u32;
            for q in row.chunks_exact_mut(4) {
                blend_px(q, c, a8);
            }
        }
    }

    /// Fill a trapezoid between a top edge (y_t, xl_t..xr_t) and a bottom edge, rows < clip only.
    #[allow(clippy::too_many_arguments)]
    fn trap_a(&mut self, y_t: f32, xl_t: f32, xr_t: f32, y_b: f32, xl_b: f32, xr_b: f32, c: Rgb, clip: f32, a: f32) {
        if y_b <= y_t {
            return;
        }
        let ys = y_t.ceil().max(0.0) as usize;
        // Round the clip the same way the nearer segment rounds its top edge (ceil),
        // or a one-pixel seam of background shows between segments.
        let ye = y_b.ceil().min(clip.ceil()).min(self.h as f32).max(0.0) as usize;
        for y in ys..ye {
            let t = ((y as f32 + 0.5 - y_t) / (y_b - y_t)).clamp(0.0, 1.0);
            self.hspan(y, xl_t + (xl_b - xl_t) * t, xr_t + (xr_b - xr_t) * t, c, a);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn trap(&mut self, y_t: f32, xl_t: f32, xr_t: f32, y_b: f32, xl_b: f32, xr_b: f32, c: Rgb, clip: f32) {
        self.trap_a(y_t, xl_t, xr_t, y_b, xl_b, xr_b, c, clip, 1.0);
    }

    /// Fill a vertical-sided quad: near edge (xa, ya_t..ya_b) to far edge (xb, yb_t..yb_b), rows < clip only.
    #[allow(clippy::too_many_arguments)]
    fn vquad(&mut self, xa: f32, ya_t: f32, ya_b: f32, xb: f32, yb_t: f32, yb_b: f32, c: Rgb, clip: f32) {
        let (x0, x1) = if xa < xb { (xa, xb) } else { (xb, xa) };
        let xs = x0.floor().max(0.0) as usize;
        let xe = (x1.ceil() as usize).min(self.w);
        let ymax = clip.ceil().min(self.h as f32);
        for x in xs..xe {
            let t = if xb == xa { 0.0 } else { (((x as f32 + 0.5) - xa) / (xb - xa)).clamp(0.0, 1.0) };
            let top = (ya_t + (yb_t - ya_t) * t).ceil().max(0.0);
            let bot = (ya_b + (yb_b - ya_b) * t).ceil().min(ymax);
            let mut y = top;
            while y < bot {
                self.blend(x, y as usize, c, 1.0);
                y += 1.0;
            }
        }
    }

    fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Rgb, clip: f32) {
        self.trap(y0, x0, x1, y1, x0, x1, c, clip);
    }

    #[allow(clippy::too_many_arguments)]
    fn ellipse(&mut self, cx: f32, cy: f32, rx: f32, ry: f32, c: Rgb, a: f32, clip: f32) {
        if rx < 0.3 || ry < 0.3 {
            return;
        }
        let ys = (cy - ry).ceil().max(0.0) as usize;
        let ye = (cy + ry).ceil().min(clip).min(self.h as f32).max(0.0) as usize;
        for y in ys..ye {
            let dy = (y as f32 + 0.5 - cy) / ry;
            let half = rx * (1.0 - dy * dy).max(0.0).sqrt();
            self.hspan(y, cx - half, cx + half, c, a);
        }
    }

    /// Triangle with a horizontal-ish base, drawn as a trapezoid from apex to base.
    #[allow(clippy::too_many_arguments)]
    fn tri(&mut self, ax: f32, ay: f32, bx: f32, by: f32, cx: f32, cy: f32, col: Rgb, clip: f32) {
        // Sort by y and fill the two halves.
        let mut p = [(ax, ay), (bx, by), (cx, cy)];
        p.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        let [(x0, y0), (x1, y1), (x2, y2)] = p;
        let edge = |ya: f32, xa: f32, yb: f32, xb: f32, y: f32| if (yb - ya).abs() < 1e-4 { xa } else { xa + (xb - xa) * (y - ya) / (yb - ya) };
        let xm = edge(y0, x0, y2, x2, y1);
        let (l1, r1) = if xm < x1 { (xm, x1) } else { (x1, xm) };
        self.trap(y0, x0, x0, y1, l1, r1, col, clip);
        self.trap(y1, l1, r1, y2, x2, x2, col, clip);
    }

    // ---- scene ----

    fn background(&mut self) {
        let (w, h) = (self.w, self.h);
        let wf = w as f32;
        let e = self.pal();
        let [sky_top, sky_mid, sky_low] = e.sky;
        // The horizon sits at the road's vanishing point (camera pitch is level).
        let horizon = h as f32 * self.horizon;
        for y in 0..h {
            let yf = y as f32;
            let c = if yf < horizon {
                let t = yf / horizon;
                if t < 0.55 {
                    mix(sky_top, sky_mid, t / 0.55)
                } else {
                    mix(sky_mid, sky_low, ((t - 0.55) / 0.45).powf(1.4))
                }
            } else {
                // Distant ground: whatever the road does not cover (e.g. land behind a
                // crest) reads as far-off fields fading into haze, never as a hole.
                let t = ((yf - horizon) / (h as f32 - horizon)).clamp(0.0, 1.0);
                // Thicker fog keeps the far fields in the haze longer.
                mix(e.fog, e.grass[1], t.powf(0.35 * (e.fog_density / 5.0).sqrt()))
            };
            self.hspan(y, 0.0, wf, c, 1.0);
        }
        // Stars in the upper sky, slow twinkle.
        for i in 0..e.star_n {
            let x = (hash(i * 3 + 1) * wf + self.hill_offset * 2.0).rem_euclid(wf);
            let y = hash(i * 5 + 2) * horizon * 0.45;
            let tw = (0.35 + 0.35 * (self.t * (1.0 + hash(i) * 2.0) + i as f32).sin()) * e.stars;
            self.blend(x as usize, y as usize, WHITE, tw.clamp(0.0, 1.0) * (1.0 - y / (horizon * 0.45)));
        }
        if e.moon {
            // Moon: soft halo, pale disc, two darker maria.
            let (mx, my, mr) = ((wf * 0.74 - self.hill_offset * 1.5).rem_euclid(wf * 1.2) - wf * 0.1, horizon * 0.3, h as f32 * 0.045);
            self.ellipse(mx, my, mr * 4.0, mr * 4.0, [0x50, 0x60, 0x90], 0.1, horizon);
            self.ellipse(mx, my, mr * 2.0, mr * 2.0, [0x90, 0xa0, 0xc8], 0.12, horizon);
            self.ellipse(mx, my, mr, mr, [0xe6, 0xea, 0xf2], 1.0, horizon);
            self.ellipse(mx - mr * 0.3, my - mr * 0.2, mr * 0.3, mr * 0.25, [0xc4, 0xc8, 0xd2], 0.8, horizon);
            self.ellipse(mx + mr * 0.25, my + mr * 0.3, mr * 0.22, mr * 0.18, [0xc4, 0xc8, 0xd2], 0.8, horizon);
        }
        if let Some(sun) = e.sun {
            // Sun with a soft glow and retro stripes.
            let (scx, scy, sr) = (wf * 0.5 - self.hill_offset * 3.0, h as f32 * 0.43, h as f32 * 0.13);
            self.ellipse(scx, scy, sr * 2.6, sr * 2.0, sky_low, 0.12, horizon);
            self.ellipse(scx, scy, sr * 1.6, sr * 1.4, sun, 0.14, horizon);
            let y0 = (scy - sr).max(0.0) as usize;
            let y1 = (scy + sr).min(horizon) as usize;
            for y in y0..y1 {
                let dy = y as f32 - scy;
                let half = (sr * sr - dy * dy).max(0.0).sqrt();
                let band = ((dy + sr) / (2.0 * sr) * 9.0) as i32;
                if dy < 0.0 || (y / 2) % (4 - (band.min(6) / 3) as usize) != 0 {
                    let c = mix(sun, [0xff, 0x55, 0x00], (dy + sr) / (2.0 * sr));
                    self.hspan(y, scx - half, scx + half, c, 1.0);
                }
            }
        }
        // Clouds: soft layered ellipses, drifting with the road's curve.
        for i in 0..e.cloud_n {
            let depth = 0.4 + hash(i + 40) * 0.6;
            let cx = (hash(i + 20) * wf * 1.6 + self.hill_offset * 12.0 * depth + self.t * 2.0 * depth).rem_euclid(wf * 1.6) - wf * 0.3;
            let cy = horizon * (0.2 + hash(i + 30) * 0.45);
            let s = wf * (0.05 + 0.05 * depth);
            let col = mix(e.cloud[0], e.cloud[1], cy / horizon);
            for k in 0..4 {
                let ox = (k as f32 - 1.5) * s * 0.8;
                let oy = if k % 2 == 0 { 0.0 } else { -s * 0.25 };
                self.ellipse(cx + ox, cy + oy, s, s * 0.32, col, e.cloud_a, horizon);
            }
        }
        // Three mountain layers: haze, far, near.
        for (layer, col, amp, par) in [(0, e.mtn[0], 0.2, 0.25), (1, e.mtn[1], 0.15, 0.5), (2, e.mtn[2], 0.085, 1.0)] {
            let off = self.hill_offset * par * 40.0;
            for x in 0..w {
                let u = x as f32 * (640.0 / wf) + off + layer as f32 * 300.0;
                let k = 0.5 + 0.25 * (u * 0.013).sin() + 0.15 * (u * 0.037 + 1.3).sin() + 0.1 * (u * 0.091).sin();
                let top = horizon - h as f32 * amp * k;
                for y in top.max(0.0) as usize..horizon as usize {
                    self.put(x, y, col);
                }
                // Rim light on the far ridge from the sunset (or the moon).
                if layer == 1 && top >= 0.0 && e.rim > 0.0 {
                    self.blend(x, top as usize, sky_low, e.rim);
                }
            }
        }
    }

    /// Crash barriers on both sides, far to near: a red/white striped face under a pale cap.
    fn draw_barriers(&mut self, fogc: Rgb, light: f32, _wet: f32) {
        for n in (0..DRAW_DIST).rev() {
            let (p1, p2, clip) = (self.p1s[n], self.p2s[n], self.clip[n]);
            if p1.cam_z <= self.cam_depth || p2.y >= p1.y {
                continue;
            }
            let idx = n; // stripes alternate by distance so they read as moving posts
            let fog = self.fog_at(n as f32);
            let face = mix(dim(if (idx / 2) % 2 == 0 { [0xe5, 0x48, 0x4d] } else { [0xf2, 0xf2, 0xf2] }, light.max(0.5)), fogc, fog);
            let cap = mix(dim([0xb8, 0xb8, 0xb8], light.max(0.5)), fogc, fog);
            let base = mix(dim([0x2a, 0x2a, 0x2a], light.max(0.5)), fogc, fog);
            for s in [-1.0f32, 1.0] {
                // 📏 Past the kerb where there is one (as `wall_physics`).
                let kb = self.row_kerb[n];
                let k = if kb & (if s < 0.0 { KERB_L } else { KERB_R }) != 0 { KERB_M * UNITS_PER_M / ROAD_W } else { 0.0 };
                let xa = p1.x + s * p1.w * WALL_X + s * k * p1.w / p1.ws.max(0.1);
                let xb = p2.x + s * p2.w * WALL_X + s * k * p2.w / p2.ws.max(0.1);
                let (ha, hb) = (p1.w * 0.2, p2.w * 0.2);
                self.vquad(xa, p1.y - ha, p1.y, xb, p2.y - hb, p2.y, face, clip);
                self.vquad(xa, p1.y - ha, p1.y - ha * 0.86, xb, p2.y - hb, p2.y - hb * 0.86, cap, clip);
                self.vquad(xa, p1.y - ha * 0.12, p1.y, xb, p2.y - hb * 0.12, p2.y, base, clip);
            }
        }
    }

    pub fn render(&mut self) {
        let cam = CAMS[(self.camera.min(CAM_COUNT - 1)) as usize];
        self.horizon = cam.horizon;
        self.background();
        let n_segs = self.segs.len();
        // Camera z: `player_z` behind the car is the physics anchor; presets only move the eye.
        let view = if cam.behind == self.player_z { self.position } else { (self.position + self.player_z - cam.behind).rem_euclid(self.track_len) };
        let base = self.seg_index(view);
        let base_pct = (view % SEG_LEN) / SEG_LEN;
        let pi = self.seg_index(self.position + self.player_z);
        let ppct = ((self.position + self.player_z) % SEG_LEN) / SEG_LEN;
        let ps = self.segs[pi];
        let player_y = ps.y1 + (ps.y2 - ps.y1) * ppct;
        let bs = self.segs[base];
        let cam_ground = bs.y1 + (bs.y2 - bs.y1) * base_pct;
        let pct = (self.speed.abs() / MAX_SPEED).min(1.0);
        let rumble = (self.t * 41.0).sin() * (self.t * 23.0).cos() * pct * pct * 6.0 + if self.offroad() { (self.t * 57.0).sin() * pct * 18.0 } else { 0.0 };
        let rumble = if self.calm { 0.0 } else { rumble * (cam.h / CAM_H).sqrt() };
        // Never let the lens dip below the road the car sits on (crests).
        let cam_y = cam_ground.max(player_y - cam.h * 0.5) + cam.h + rumble;
        self.car_dy = player_y - cam_y;
        let shake = if self.calm { 0.0 } else { (self.t * 60.0).sin() * 0.04 * self.crash_t };
        let cam_x = (self.player_x + shake) * ROAD_W * ps.ws();
        let mut maxy = self.h as f32;
        let mut x = 0.0;
        let mut dx = -(self.segs[base].curve * base_pct);
        let hw = self.w as f32;
        let e = self.pal();
        let fogc = e.fog;
        // Segments from the camera to the player's car (headlights start there).
        let car_n = wrap_diff(self.position + self.player_z - view, self.track_len) / SEG_LEN;

        for n in 0..DRAW_DIST {
            let idx = (base + n) % n_segs;
            let seg = self.segs[idx];
            let cam_z = view - if idx < base { self.track_len } else { 0.0 };
            let vis = 1.0 - self.fog_at(n as f32);
            let z1 = idx as f32 * SEG_LEN;
            let mut p1 = self.project(z1, cam_x - x, cam_y, cam_z, seg.y1);
            let mut p2 = self.project(z1 + SEG_LEN, cam_x - x - dx, cam_y, cam_z, seg.y2);
            // 📏 Each edge at its own segment's width (ADR-0040; ×1 on the default lap).
            let ws2 = self.segs[(idx + 1) % n_segs].ws();
            (p1.w, p1.ws, p2.w, p2.ws) = (p1.w * seg.ws(), seg.ws(), p2.w * ws2, ws2);
            self.row_kerb[n] = seg.kerb;
            x += dx;
            dx += seg.curve;
            self.clip[n] = maxy;
            self.p1s[n] = p1;
            self.p2s[n] = p2;
            if p1.cam_z <= self.cam_depth || p2.y >= p1.y || p2.y >= maxy {
                continue;
            }
            let band = (idx / RUMBLE_LEN) % 2;
            let fog = 1.0 - vis;
            let grain = (hash(idx as u32) - 0.5) * 0.06;
            let grass = mix(dim(shade(e.grass[band], grain), e.light.max(0.6)), fogc, fog);
            let rumble = mix(dim(RUMBLE[band], e.light.max(0.45)), fogc, fog);
            // Wet road (ADR-0008): the far road picks up a sheen of the sky.
            let asphalt = if e.wet > 0.0 { mix(e.road[band], e.sky[2], e.wet * 0.32 * (n as f32 / DRAW_DIST as f32).sqrt()) } else { e.road[band] };
            let road = mix(shade(asphalt, grain), fogc, fog);
            let clip = maxy;

            self.trap(p2.y, 0.0, hw, p1.y, 0.0, hw, grass, clip);
            // Kerbs: the old look (both edges) unless the track says where its kerbs are (📏 ADR-0040).
            let (kl, kr, r1, r2) = if seg.kerb & KERB_KNOWN == 0 {
                (true, true, p1.w / 6.0, p2.w / 6.0)
            } else {
                (seg.kerb & KERB_L != 0, seg.kerb & KERB_R != 0, p1.w * KERB_M / seg.half_w, p2.w * KERB_M / seg.half_w)
            };
            if kl {
                self.trap(p2.y, p2.x - p2.w - r2, p2.x - p2.w, p1.y, p1.x - p1.w - r1, p1.x - p1.w, rumble, clip);
            }
            if kr {
                self.trap(p2.y, p2.x + p2.w, p2.x + p2.w + r2, p1.y, p1.x + p1.w, p1.x + p1.w + r1, rumble, clip);
            }

            if idx == START_SEG || idx == START_SEG + 1 {
                let tiles = 8;
                for k in 0..tiles {
                    let a = -1.0 + 2.0 * k as f32 / tiles as f32;
                    let b = -1.0 + 2.0 * (k + 1) as f32 / tiles as f32;
                    let c = mix(dim(if (k + idx) % 2 == 0 { WHITE } else { [0x12, 0x12, 0x12] }, e.light.max(0.45)), fogc, fog);
                    self.trap(p2.y, p2.x + p2.w * a, p2.x + p2.w * b, p1.y, p1.x + p1.w * a, p1.x + p1.w * b, c, clip);
                }
            } else {
                self.trap(p2.y, p2.x - p2.w, p2.x + p2.w, p1.y, p1.x - p1.w, p1.x + p1.w, road, clip);
                // Solid edge lines just inside the kerbs.
                let edge = mix(dim(LANE, e.light.max(0.45)), fogc, fog);
                for s in [-1.0f32, 1.0] {
                    let (e1, e2) = (p1.x + s * p1.w * 0.94, p2.x + s * p2.w * 0.94);
                    let (l1, l2) = (p1.w / 60.0, p2.w / 60.0);
                    self.trap(p2.y, e2 - l2, e2 + l2, p1.y, e1 - l1, e1 + l1, edge, clip);
                }
                if self.show_line {
                    // Driving line, a different PATTERN per pedal so it reads at a glance:
                    // 🟢 gas = solid green · 🟡 hold = dashed yellow · 🔴 brake = wide solid red band ·
                    // ⚠️ the ~2 s before a braking zone = red/black hazard
                    // stripes that get shorter (faster) as the brake point gets closer.
                    let j = (idx + 1) % n_segs;
                    let pedal = self.line.pedal[idx];
                    let ahead = self.brake_ahead[idx] as f32;
                    // Segments covered in 2 s at the line's speed here (60 segments/s at top speed).
                    let warn = (self.line.p[idx] * 60.0 * 2.0).clamp(20.0, 150.0);
                    let (col, width, draw) = if pedal == racing_line::PEDAL_BRAKE {
                        ([0xff, 0x2a, 0x2a], 0.11, true)
                    } else if ahead > 0.0 && ahead <= warn {
                        // Stripe length 4 segments (~4.4 m) far out → 1 segment (~1.1 m) at the brake point.
                        let period = (1.0 + 3.0 * ahead / warn).round().max(1.0) as usize;
                        let red = (idx / period) % 2 == 0;
                        // Red/black hazard stripes: unlike the red/white barriers and white/orange kerbs.
                        (if red { [0xff, 0x2a, 0x2a] } else { [0x10, 0x10, 0x12] }, 0.065, true)
                    } else if pedal == racing_line::PEDAL_HOLD {
                        ([0xf5, 0xb4, 0x00], 0.045, (idx / 3) % 2 == 0)
                    } else {
                        ([0x4c, 0xc4, 0x6a], 0.05, true)
                    };
                    if draw {
                        let (c1, c2) = (p1.x + p1.w * self.line_x_drawn(idx), p2.x + p2.w * self.line_x_drawn(j));
                        let (l1, l2) = (p1.w * width, p2.w * width);
                        self.trap_a(p2.y, c2 - l2, c2 + l2, p1.y, c1 - l1, c1 + l1, col, clip, 0.7 * vis + 0.1);
                    }
                }
                if band == 0 {
                    let lane = mix(dim(LANE, e.light.max(0.45)), fogc, fog);
                    let (l1, l2) = (p1.w / 32.0, p2.w / 32.0);
                    for k in 1..LANES {
                        let f = -1.0 + 2.0 * k as f32 / LANES as f32;
                        let (c1, c2) = (p1.x + p1.w * f, p2.x + p2.w * f);
                        self.trap(p2.y, c2 - l2 / 2.0, c2 + l2 / 2.0, p1.y, c1 - l1 / 2.0, c1 + l1 / 2.0, lane, clip);
                    }
                }
            }
            if e.headlights > 0.0 || e.lamps > 0.0 || e.wet > 0.0 {
                self.road_light(n as f32 - car_n, idx, p1, p2, clip, vis);
            }
            maxy = p2.y;
        }

        if self.barriers {
            self.draw_barriers(fogc, e.light, e.wet);
        }

        // Sprites back to front: roadside props, then traffic in the same segment.
        // From the cockpit, sprites in the first metres would fill the windscreen: skip them.
        let (near_prop, near_car) = if cam.sprite { (1, 1) } else { (4, 2) };
        let me = self.position + self.player_z;
        let mut cars: Vec<(usize, f32, usize)> = Vec::new();
        for (i, c) in self.traffic.iter().enumerate() {
            let d = wrap_diff(c.z - view, self.track_len);
            if d > 0.0 && d < DRAW_DIST as f32 * SEG_LEN {
                let n = (d / SEG_LEN) as usize;
                let frac = (d / SEG_LEN).fract();
                if n >= near_car && wrap_diff(c.z - me, self.track_len) > -SEG_LEN * 2.0 {
                    cars.push((n, frac, i));
                }
            }
        }
        // The ghosts ride in the same list (👻 index usize::MAX, 🎯 usize::MAX − 1, 🤝 usize::MAX − 2)
        // so they sort among traffic by depth.
        for (slot, g) in [(usize::MAX, self.ghost), (usize::MAX - 1, self.ghost2), (usize::MAX - 2, self.ghost3)] {
            let Some((frac, _)) = g else { continue };
            let z = frac.rem_euclid(1.0) * self.track_len;
            let d = wrap_diff(z - view, self.track_len);
            if d > 0.0 && d < DRAW_DIST as f32 * SEG_LEN {
                let n = (d / SEG_LEN) as usize;
                if n >= near_car && wrap_diff(z - me, self.track_len) > -SEG_LEN * 2.0 {
                    cars.push((n, (d / SEG_LEN).fract(), slot));
                }
            }
        }
        // 🏎️ Rivals (ADR-0044) ride in the list too, as RIVAL_IDX + k.
        for k in 0..self.rival_count() {
            let Some(z) = self.rival_z(k) else { continue };
            let d = wrap_diff(z - view, self.track_len);
            if d > 0.0 && d < DRAW_DIST as f32 * SEG_LEN {
                let n = (d / SEG_LEN) as usize;
                if n >= near_car && wrap_diff(z - me, self.track_len) > -SEG_LEN * 2.0 {
                    cars.push((n, (d / SEG_LEN).fract(), RIVAL_IDX + k));
                }
            }
        }
        cars.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal)));
        let mut ci = 0;
        for n in (1..DRAW_DIST).rev() {
            let idx = (base + n) % n_segs;
            let p = self.p1s[n];
            if p.cam_z > self.cam_depth && n >= near_prop {
                let fog = self.fog_at(n as f32);
                for prop in self.segs[idx].props {
                    if prop.off != 0.0 {
                        self.draw_prop(prop, p, self.clip[n], fog);
                    }
                }
                if !self.marks.is_empty() {
                    // 🏁 Real track: boards, turn signs and landmarks are always up.
                    if self.marks[idx].off != 0.0 {
                        self.draw_prop(self.marks[idx], p, self.clip[n], fog);
                    }
                } else if self.show_cues && self.boards[idx].off != 0.0 {
                    self.draw_prop(self.boards[idx], p, self.clip[n], fog);
                }
            }
            while ci < cars.len() && cars[ci].0 >= n {
                let (cn, frac, i) = cars[ci];
                ci += 1;
                if cn != n {
                    continue;
                }
                let (a, b) = (self.p1s[n], self.p2s[n]);
                if a.cam_z <= self.cam_depth {
                    continue;
                }
                let lerp = |u: f32, v: f32| u + (v - u) * frac;
                let scale = lerp(a.scale, b.scale);
                let ghost = i == usize::MAX;
                let perfect = i == usize::MAX - 1;
                let friend = i == usize::MAX - 2;
                let rival = false;
                let lane = if rival {
                    let x = 0.0;
                    x
                } else if ghost {
                    self.ghost.map(|g| g.1).unwrap_or(0.0)
                } else if perfect {
                    self.ghost2.map(|g| g.1).unwrap_or(0.0)
                } else if friend {
                    self.ghost3.map(|g| g.1).unwrap_or(0.0)
                } else {
                    self.traffic[i].lane
                };
                let cx = lerp(a.x, b.x) + scale * lane * ROAD_W * hw / 2.0 * lerp(a.ws, b.ws);
                let by = lerp(a.y, b.y);
                let cw = scale * CAR_W * hw / 2.0;
                let fog = self.fog_at(n as f32);
                if cw > 1.0 && cw < hw * 2.0 {
                    if ghost {
                        // 👻 The ghost is your own car (same body style, paint and plate), see-through.
                        self.paint_a = GHOST_ALPHA;
                        self.car_body(cx, by, cw, fog, self.clip[n], false, 0.0);
                        self.paint_a = 1.0;
                    } else if perfect {
                        // 🎯 The perfect-lap ghost: a see-through gold car, so it never looks like yours.
                        self.paint_a = GHOST_ALPHA;
                        self.draw_car(cx, by, cw, PERFECT_GOLD, fog, self.clip[n], false, false, 0.0);
                        self.paint_a = 1.0;
                    } else if friend {
                        // 🤝 A friend's shared lap (ADR-0046): a see-through purple car.
                        self.paint_a = GHOST_ALPHA;
                        self.draw_car(cx, by, cw, FRIEND_PURPLE, fog, self.clip[n], false, false, 0.0);
                        self.paint_a = 1.0;
                    } else if rival {
                    } else {
                        let col = self.traffic[i].color;
                        self.draw_car(cx, by, cw, col, fog, self.clip[n], false, false, 0.0);
                    }
                }
            }
        }

        // Rain falls in front of the chase car; from the cockpit it stays outside the glass.
        if cam.sprite {
            self.player_car(cam.behind);
            self.rain_fx();
        } else {
            self.rain_fx();
            self.cockpit();
        }
    }

    /// Light on the road surface (ADR-0008): the headlight cone ahead of the car, pools
    /// under street lamps, and on a wet road long streaky reflections of the lamps.
    /// `dn` = segments from the player's car to this segment.
    #[allow(clippy::too_many_arguments)]
    fn road_light(&mut self, dn: f32, idx: usize, p1: Proj, p2: Proj, clip: f32, vis: f32) {
        let e = self.pal();
        let n_segs = self.segs.len();
        // Band across the segment: lateral centre and half-width (road half-widths) at the near and far edge.
        let band = |s: &mut Sim, c: f32, h1: f32, h2: f32, col: Rgb, a: f32| {
            if a > 0.004 {
                s.trap_a(p2.y, p2.x + p2.w * (c - h2), p2.x + p2.w * (c + h2), p1.y, p1.x + p1.w * (c - h1), p1.x + p1.w * (c + h1), col, clip, a);
            }
        };
        const HEAD_SEGS: f32 = 46.0;
        if e.headlights > 0.0 && dn > -1.0 && dn < HEAD_SEGS {
            let d = dn.max(0.0);
            let fall = (1.0 - d / HEAD_SEGS).powf(1.4) * (d + 1.0).min(2.0) / 2.0;
            let spread = |d: f32| 0.32 + 0.42 * (d / 14.0).min(1.0);
            let (h1, h2) = (spread(d), spread(d + 1.0));
            let cx = self.player_x;
            band(self, cx, h1 * 1.45, h2 * 1.45, [0xff, 0xec, 0xc0], 0.1 * e.headlights * fall);
            band(self, cx, h1, h2, [0xff, 0xf4, 0xd8], 0.2 * e.headlights * fall);
            band(self, cx, h1 * 0.55, h2 * 0.55, [0xff, 0xf8, 0xe8], 0.12 * e.headlights * fall);
        }
        for k in -4i32..=12 {
            let j = (idx as i32 + k).rem_euclid(n_segs as i32) as usize;
            for prop in self.segs[j].props {
                if prop.kind != PropKind::Lamp || prop.off == 0.0 {
                    continue;
                }
                let bulb = prop.off.signum() * (prop.off.abs() - 0.44).max(0.2);
                if e.lamps > 0.0 && k.abs() <= 4 {
                    let r = |kk: f32| 0.42 * (1.0 - (kk / 5.0).powi(2)).max(0.0).sqrt();
                    let a = e.lamps * 0.16 * (1.0 - k.abs() as f32 / 5.0) * vis;
                    band(self, bulb * 0.9, r(k as f32), r(k as f32 + 1.0), [0xff, 0xc8, 0x6a], a);
                }
                // Reflections run from the lamp toward the viewer, broken up like ripples.
                if e.wet > 0.0 && k >= 0 {
                    let ripple = 0.45 + 0.55 * hash(idx as u32 * 13 + k as u32);
                    let a = e.wet * 0.42 * (1.0 - k as f32 / 13.0) * ripple * vis;
                    band(self, bulb * 0.85, 0.05, 0.04, [0xff, 0xd8, 0x90], a);
                }
            }
        }
    }

    /// Rain streaks over the whole view; they lean with speed and steering.
    fn rain_fx(&mut self) {
        let e = self.pal();
        if e.rain <= 0.0 {
            return;
        }
        let (w, h) = (self.w as f32, self.h as f32);
        let u = h / 360.0;
        let pct = (self.speed.abs() / MAX_SPEED).min(1.0);
        let col = [0xc8, 0xd2, 0xdc];
        for i in 0..(260.0 * e.rain) as u32 {
            let fall = 1.3 + hash(i * 7 + 3) * 0.8 + pct * 1.5;
            let ph = (hash(i * 11 + 5) + self.t * fall).fract();
            let y = ph * h * 1.15 - h * 0.1;
            let x0 = hash(i * 13 + 1) * w;
            // Speed pushes streaks out from the centre (driving into the rain).
            let x = x0 + (x0 - w / 2.0) * pct * 0.3 * ph;
            let len = (8.0 + 14.0 * hash(i * 17)) * u * (1.0 + pct);
            let dx = len * (0.15 + (x0 - w / 2.0) / w * pct * 0.8) - self.steer_vis * len * 0.3;
            let a = 0.2 + 0.2 * hash(i * 19);
            let steps = len.max(1.0) as usize;
            for k in 0..steps {
                let f = k as f32 / steps as f32;
                let (px, py) = (x + dx * f, y + len * f);
                if px >= 0.0 && py >= 0.0 && px < w && py < h {
                    self.blend(px as usize, py as usize, col, a);
                }
            }
        }
    }

    fn draw_prop(&mut self, prop: Prop, p: Proj, clip: f32, fog: f32) {
        let half = self.w as f32 / 2.0;
        let cx = p.x + p.scale * prop.off * ROAD_W * half * p.ws;
        let by = p.y;
        let u = p.scale * half;
        let (fogc, light, lamps) = (self.pal().fog, self.pal().light, self.pal().lamps);
        let m = |c: Rgb| mix(dim(c, light), fogc, fog);
        match prop.kind {
            PropKind::Board(bars) => {
                let face = self.tint_of(prop.corner).unwrap_or(WHITE);
                self.draw_board(cx, by, u, bars, face, clip, fog)
            }
            PropKind::TurnSign(id) => {
                let mut buf = *b"T000";
                let s = format_num(id as u32, &mut buf[1..]);
                let len = 1 + s;
                // Each turn its own colour, twice the old size, so turns are told apart at a glance.
                let (bg, fg) = match self.tint_of(prop.corner) {
                    Some(t) => (t, ink_on(t)),
                    None => TURN_COLORS[(id as usize + TURN_COLORS.len() - 1) % TURN_COLORS.len()],
                };
                self.draw_sign(cx, by, u * SIGN_SCALE, &buf[..len], bg, fg, clip, fog);
            }
            PropKind::SectorSign(k) => {
                let txt = [b'S', b'0' + k.min(9)];
                self.draw_sign(cx, by, u, &txt, [0xf5, 0xb4, 0x00], [0x12, 0x12, 0x12], clip, fog);
            }
            PropKind::Landmark(style) => {
                let tint = self.tint_of(prop.corner);
                self.draw_landmark(p, cx, by, u, prop.off, style, tint, clip, fog)
            }
            PropKind::Pine => {
                let (tw, th) = (900.0 * u, 1900.0 * u);
                if tw < 0.6 || tw > self.w as f32 * 3.0 {
                    return;
                }
                self.ellipse(cx, by, tw * 0.45, tw * 0.08, m(BLACK), 0.35, clip);
                self.rect(cx - tw * 0.07, by - th * 0.3, cx + tw * 0.07, by, m([0x4a, 0x2f, 0x1c]), clip);
                self.tri(cx, by - th * 0.62, cx - tw * 0.5, by - th * 0.18, cx + tw * 0.5, by - th * 0.18, m([0x12, 0x46, 0x24]), clip);
                self.tri(cx, by - th, cx - tw * 0.38, by - th * 0.45, cx + tw * 0.38, by - th * 0.45, m([0x17, 0x5a, 0x2e]), clip);
                self.tri(cx, by - th, cx, by - th * 0.45, cx + tw * 0.38, by - th * 0.45, m([0x10, 0x3c, 0x20]), clip);
            }
            PropKind::Palm => {
                let (tw, th) = (1400.0 * u, 2600.0 * u);
                if tw < 0.6 || tw > self.w as f32 * 3.0 {
                    return;
                }
                let lean = if prop.off > 0.0 { 1.0 } else { -1.0 } * tw * 0.18;
                let trunk = m([0x7a, 0x55, 0x33]);
                let segs = 7;
                for k in 0..segs {
                    let t0 = k as f32 / segs as f32;
                    let t1 = (k + 1) as f32 / segs as f32;
                    let x0 = cx + lean * t0 * t0;
                    let x1 = cx + lean * t1 * t1;
                    let w0 = tw * (0.06 - 0.025 * t0);
                    let w1 = tw * (0.06 - 0.025 * t1);
                    let col = if k % 2 == 0 { trunk } else { shade(trunk, -0.15) };
                    self.trap(by - th * 0.8 * t1, x1 - w1, x1 + w1, by - th * 0.8 * t0, x0 - w0, x0 + w0, col, clip);
                }
                let (tx, ty) = (cx + lean, by - th * 0.8);
                let leaf = m([0x2a, 0x8a, 0x3a]);
                let dark = m([0x1b, 0x5e, 0x28]);
                for k in 0..7 {
                    let a = PI * (1.05 + 0.9 * k as f32 / 6.0);
                    let (ex, ey) = (tx + a.cos() * tw * 0.55, ty - a.sin() * tw * 0.22 + tw * 0.25);
                    let nx = -(ey - ty);
                    let ny = ex - tx;
                    let nl = (nx * nx + ny * ny).sqrt().max(1e-3);
                    let wd = tw * 0.05;
                    self.tri(tx + nx / nl * wd, ty + ny / nl * wd, tx - nx / nl * wd, ty - ny / nl * wd, ex, ey, if k % 2 == 0 { leaf } else { dark }, clip);
                }
                self.ellipse(tx, ty + tw * 0.03, tw * 0.05, tw * 0.04, m([0x5a, 0x3a, 0x1a]), 1.0, clip);
            }
            PropKind::Lamp => {
                let (tw, th) = (300.0 * u, 2300.0 * u);
                if tw < 0.3 || tw > self.w as f32 * 3.0 {
                    return;
                }
                let pole = m([0x55, 0x58, 0x60]);
                let dir = if prop.off > 0.0 { -1.0 } else { 1.0 };
                self.rect(cx - tw * 0.12, by - th, cx + tw * 0.12, by, pole, clip);
                let arm_end = cx + dir * tw * 1.6;
                let (ax0, ax1) = if dir > 0.0 { (cx, arm_end) } else { (arm_end, cx) };
                self.rect(ax0, by - th, ax1, by - th + tw * 0.12, pole, clip);
                let lamp = mix([0xff, 0xe0, 0x8a], fogc, fog * 0.6);
                self.rect(arm_end - tw * 0.4, by - th + tw * 0.1, arm_end + tw * 0.4, by - th + tw * 0.3, lamp, clip);
                if lamps > 0.0 {
                    // Lit lamp (ADR-0008): a wide halo and a soft cone down to the road.
                    // Soft falloff: stacked faint discs, brightest in the middle.
                    for (r, a) in [(2.4f32, 0.035f32), (1.6, 0.05), (1.0, 0.08)] {
                        self.ellipse(arm_end, by - th + tw * 0.4, tw * r, tw * r * 0.7, [0xff, 0xc8, 0x70], a * lamps * (1.0 - fog * 0.7), clip);
                    }
                    let (cy0, cy1) = (by - th + tw * 0.3, by);
                    self.trap_a(cy0, arm_end - tw * 0.3, arm_end + tw * 0.3, cy1, arm_end - tw * 2.2, arm_end + tw * 2.2, [0xff, 0xd8, 0x90], 0.07 * lamps * (1.0 - fog), clip);
                }
                self.ellipse(arm_end, by - th + tw * 0.4, tw * 1.6, tw * 1.0, [0xff, 0xd0, 0x70], 0.18 * (1.0 - lamps * 0.4) * (1.0 - fog), clip);
            }
            PropKind::Post => {
                let (tw, th) = (70.0 * u, 200.0 * u);
                if th < 1.0 || tw > self.w as f32 {
                    return;
                }
                self.rect(cx - tw / 2.0, by - th, cx + tw / 2.0, by, m([0xe8, 0xe8, 0xe8]), clip);
                self.rect(cx - tw / 2.0, by - th * 0.85, cx + tw / 2.0, by - th * 0.7, m(BLACK), clip);
                let refl = if prop.off > 0.0 { [0xff, 0x55, 0x00] } else { [0xf2, 0xf2, 0xf2] };
                self.rect(cx - tw / 2.0, by - th * 0.84, cx + tw / 2.0, by - th * 0.74, mix(refl, fogc, fog * 0.5), clip);
            }
            PropKind::Billboard => {
                let (tw, th) = (1800.0 * u, 1500.0 * u);
                if tw < 0.6 || tw > self.w as f32 * 3.0 {
                    return;
                }
                let post = m([0x3a, 0x3a, 0x40]);
                for s in [-0.3f32, 0.3] {
                    self.rect(cx + s * tw - tw * 0.03, by - th * 0.55, cx + s * tw + tw * 0.03, by, post, clip);
                }
                let (x0, y0, x1, y1) = (cx - tw / 2.0, by - th, cx + tw / 2.0, by - th * 0.5);
                self.rect(x0, y0, x1, y1, m(WHITE), clip);
                let bd = tw * 0.03;
                self.rect(x0 + bd, y0 + bd, x1 - bd, y1 - bd, m([0xff, 0x55, 0x00]), clip);
                // A stylised "logo": dark disc and two text bars.
                let ih = y1 - y0 - 2.0 * bd;
                self.ellipse(x0 + bd + ih * 0.55, y0 + bd + ih * 0.5, ih * 0.32, ih * 0.32, m([0x12, 0x12, 0x12]), 1.0, clip);
                self.rect(x0 + bd + ih * 1.1, y0 + bd + ih * 0.25, x1 - bd * 3.0, y0 + bd + ih * 0.42, m([0x12, 0x12, 0x12]), clip);
                self.rect(x0 + bd + ih * 1.1, y0 + bd + ih * 0.58, x1 - bd * 8.0, y0 + bd + ih * 0.72, m(WHITE), clip);
            }
        }
    }

    /// 🏁 Sign on two legs with big text (turn numbers "T3", sector lines "S2").
    #[allow(clippy::too_many_arguments)]
    fn draw_sign(&mut self, cx: f32, by: f32, u: f32, txt: &[u8], bg: Rgb, fg: Rgb, clip: f32, fog: f32) {
        let chars = txt.len().max(1) as f32;
        let (th, tw) = (1000.0 * u, (180.0 + 170.0 * chars) * u);
        if th < 1.5 || tw > self.w as f32 * 2.0 {
            return;
        }
        let (fogc, light) = (self.pal().fog, self.pal().light.max(0.55));
        let m = |c: Rgb| mix(dim(c, light), fogc, fog);
        let leg = m([0x3a, 0x3a, 0x40]);
        for s in [-0.3f32, 0.3] {
            self.rect(cx + s * tw - tw * 0.03, by - th * 0.5, cx + s * tw + tw * 0.03, by, leg, clip);
        }
        let (x0, y0, x1, y1) = (cx - tw / 2.0, by - th, cx + tw / 2.0, by - th * 0.45);
        self.rect(x0, y0, x1, y1, m(WHITE), clip);
        let bd = (y1 - y0) * 0.08;
        self.rect(x0 + bd, y0 + bd, x1 - bd, y1 - bd, m(bg), clip);
        // 3×5 glyphs, 4 cells per character: fit the panel height.
        let cell = ((y1 - y0 - 2.0 * bd) / 7.0).min((x1 - x0 - 2.0 * bd) / (4.0 * chars + 1.0));
        if cell < 0.6 {
            return;
        }
        let tx = cx - (4.0 * chars - 1.0) * cell / 2.0;
        let ty = (y0 + y1) / 2.0 - 2.5 * cell;
        let c = m(fg);
        for (i, &ch) in txt.iter().enumerate() {
            let bits = glyph(ch);
            let gx = tx + i as f32 * 4.0 * cell;
            for row in 0..5 {
                for col in 0..3 {
                    if bits & (1 << (14 - (row * 3 + col))) != 0 {
                        let (px, py) = (gx + col as f32 * cell, ty + row as f32 * cell);
                        self.rect(px, py, px + cell, py + cell, c, clip);
                    }
                }
            }
        }
    }

    /// 🏁 Corner landmark (ADR-0016), so each corner looks different: 0 grandstand, 1 bridge
    /// over the road, 2 water tower, 3 tall coloured billboard, 4 flag poles, 5 marshal tower.
    #[allow(clippy::too_many_arguments)]
    fn draw_landmark(&mut self, p: Proj, cx: f32, by: f32, u: f32, off: f32, style: u8, tint: Option<Rgb>, clip: f32, fog: f32) {
        const COLS: [Rgb; 6] = [[0x2f, 0x7d, 0xe1], [0xe5, 0x48, 0x4d], [0x4c, 0xc4, 0x6a], [0xf5, 0xb4, 0x00], [0x9b, 0x5d, 0xe5], [0x2f, 0xc4, 0xb2]];
        // 🚦 A tinted corner paints its landmark's colour panel in the tint.
        let col = tint.unwrap_or(COLS[style as usize % COLS.len()]);
        let (fogc, light) = (self.pal().fog, self.pal().light.max(0.5));
        let m = |c: Rgb| mix(dim(c, light), fogc, fog);
        let wmax = self.w as f32 * 3.0;
        let grey = m([0x8a, 0x8a, 0x92]);
        let dark = m([0x3a, 0x3a, 0x40]);
        match style % LANDMARKS {
            0 => {
                // Grandstand: stepped rows of coloured seats under a white roof.
                let (tw, th) = (3600.0 * u, 1500.0 * u);
                if tw < 1.0 || tw > wmax {
                    return;
                }
                let x0 = cx - tw / 2.0;
                for r in 0..5 {
                    let f = r as f32 / 5.0;
                    let y = by - th * 0.15 - th * 0.13 * r as f32;
                    self.rect(x0 + tw * f * 0.04, y - th * 0.13, x0 + tw - tw * f * 0.04, y, if r % 2 == 0 { m(col) } else { m(shade(col, -0.3)) }, clip);
                }
                self.rect(x0, by - th * 0.15, x0 + tw, by, grey, clip);
                for s in [0.02f32, 0.98] {
                    self.rect(x0 + tw * s - tw * 0.01, by - th, x0 + tw * s + tw * 0.01, by - th * 0.15, dark, clip);
                }
                self.rect(x0 - tw * 0.02, by - th, x0 + tw * 1.02, by - th * 0.9, m(WHITE), clip);
            }
            1 => {
                // Bridge over the whole road: pillars outside both kerbs and a coloured beam.
                // (`off` only says which side the corner's outside is; the bridge spans both.)
                let _ = off;
                let (xl, xr) = (p.x - p.w * 1.5, p.x + p.w * 1.5);
                let th = 1900.0 * u;
                if th < 1.0 || (xr - xl) > wmax * 2.0 {
                    return;
                }
                let pw = 160.0 * u;
                for x in [xl, xr] {
                    self.rect(x - pw, by - th, x + pw, by, grey, clip);
                }
                self.rect(xl - pw, by - th, xr + pw, by - th * 0.78, m(col), clip);
                self.rect(xl - pw, by - th * 0.8, xr + pw, by - th * 0.76, dark, clip);
            }
            2 => {
                // Water tower: four legs and a round tank.
                let (tw, th) = (1300.0 * u, 3400.0 * u);
                if tw < 1.0 || tw > wmax {
                    return;
                }
                for s in [-0.35f32, -0.12, 0.12, 0.35] {
                    self.rect(cx + s * tw - tw * 0.025, by - th * 0.62, cx + s * tw + tw * 0.025, by, dark, clip);
                }
                self.rect(cx - tw * 0.4, by - th * 0.42, cx + tw * 0.4, by - th * 0.4, dark, clip);
                self.ellipse(cx, by - th * 0.78, tw * 0.55, th * 0.2, m(col), 1.0, clip);
                self.rect(cx - tw * 0.55, by - th * 0.8, cx + tw * 0.55, by - th * 0.62, m(col), clip);
                self.ellipse(cx, by - th * 0.62, tw * 0.55, th * 0.05, m(shade(col, -0.3)), 1.0, clip);
                self.ellipse(cx, by - th * 0.96, tw * 0.2, th * 0.05, m(WHITE), 1.0, clip);
            }
            3 => {
                // Tall coloured billboard on one pole.
                let (tw, th) = (2200.0 * u, 2800.0 * u);
                if tw < 1.0 || tw > wmax {
                    return;
                }
                self.rect(cx - tw * 0.04, by - th * 0.6, cx + tw * 0.04, by, dark, clip);
                self.rect(cx - tw / 2.0, by - th, cx + tw / 2.0, by - th * 0.58, m(WHITE), clip);
                let bd = tw * 0.04;
                self.rect(cx - tw / 2.0 + bd, by - th + bd, cx + tw / 2.0 - bd, by - th * 0.58 - bd, m(col), clip);
                self.rect(cx - tw * 0.32, by - th * 0.84, cx + tw * 0.32, by - th * 0.76, m(WHITE), clip);
            }
            4 => {
                // Three flag poles with coloured flags.
                let (tw, th) = (2000.0 * u, 2600.0 * u);
                if tw < 1.0 || tw > wmax {
                    return;
                }
                let flags = [col, [0xf2, 0xf2, 0xf2], [0xff, 0x55, 0x00]];
                for (k, s) in [-0.4f32, 0.0, 0.4].iter().enumerate() {
                    let x = cx + s * tw;
                    self.rect(x - tw * 0.012, by - th, x + tw * 0.012, by, grey, clip);
                    let wave = (self.t * 3.0 + k as f32).sin() * tw * 0.02;
                    self.rect(x + tw * 0.012, by - th + wave.abs(), x + tw * 0.22, by - th * 0.84 + wave.abs(), m(flags[k]), clip);
                }
            }
            _ => {
                // Marshal tower: legs, an orange cabin with a window, a flat roof.
                let (tw, th) = (900.0 * u, 2600.0 * u);
                if tw < 1.0 || tw > wmax {
                    return;
                }
                for s in [-0.4f32, 0.4] {
                    self.rect(cx + s * tw - tw * 0.04, by - th * 0.6, cx + s * tw + tw * 0.04, by, dark, clip);
                }
                self.rect(cx - tw / 2.0, by - th * 0.9, cx + tw / 2.0, by - th * 0.58, m([0xff, 0x55, 0x00]), clip);
                self.rect(cx - tw * 0.38, by - th * 0.84, cx + tw * 0.38, by - th * 0.7, m([0x22, 0x28, 0x36]), clip);
                self.rect(cx - tw * 0.6, by - th, cx + tw * 0.6, by - th * 0.9, m(col), clip);
            }
        }
    }

    /// Braking board: two legs, white panel, `bars` black bars (3 = 100 m, 2 = 50 m, 1 = 25 m).
    #[allow(clippy::too_many_arguments)]
    fn draw_board(&mut self, cx: f32, by: f32, u: f32, bars: u8, face: Rgb, clip: f32, fog: f32) {
        // Big enough to read ~3 s out (see `mark_panel_px` and its test): "300" / "200" / "100"
        // in large digits, with a border colour that steps white → amber → red as the brake point nears.
        let (tw, th) = (BOARD_W, BOARD_H);
        let (tw, th) = (tw * u, th * u);
        if th < 1.5 || tw > self.w as f32 * 2.0 {
            return;
        }
        let (fogc, light) = (self.pal().fog, self.pal().light.max(0.5));
        let m = |c: Rgb| mix(dim(c, light), fogc, fog);
        let leg = m([0x3a, 0x3a, 0x40]);
        for s in [-0.32f32, 0.32] {
            self.rect(cx + s * tw - tw * 0.04, by - th * 0.42, cx + s * tw + tw * 0.04, by, leg, clip);
        }
        let (x0, y0, x1, y1) = (cx - tw / 2.0, by - th, cx + tw / 2.0, by - th * 0.4);
        let k = bars.clamp(1, 3);
        let border = match k {
            3 => [0xf2, 0xf2, 0xf2],
            2 => [0xf5, 0xb4, 0x00],
            _ => [0xe5, 0x30, 0x30],
        };
        self.rect(x0, y0, x1, y1, m(border), clip);
        let bd = (y1 - y0) * 0.12;
        self.rect(x0 + bd, y0 + bd, x1 - bd, y1 - bd, m(face), clip);
        let txt = [b'0' + k, b'0', b'0'];
        let cell = ((y1 - y0 - 2.0 * bd) / 6.0).min((x1 - x0 - 2.0 * bd) / 12.5);
        if cell < 0.5 {
            return;
        }
        let tx = cx - 11.0 * cell / 2.0;
        let ty = (y0 + y1) / 2.0 - 2.5 * cell;
        let ink = m([0x12, 0x12, 0x12]);
        for (i, &ch) in txt.iter().enumerate() {
            let bits = glyph(ch);
            for row in 0..5 {
                for col in 0..3 {
                    if bits & (1 << (14 - (row * 3 + col))) != 0 {
                        let (px, py) = (tx + i as f32 * 4.0 * cell + col as f32 * cell, ty + row as f32 * cell);
                        self.rect(px, py, px + cell, py + cell, ink, clip);
                    }
                }
            }
        }
    }

    /// Rear view of a car: shadow, tyres, two-tone body, glass with reflection, lights.
    #[allow(clippy::too_many_arguments)]
    fn draw_car(&mut self, cx: f32, by: f32, cw: f32, body: Rgb, fog: f32, clip: f32, braking: bool, player: bool, lean: f32) {
        let e = self.pal();
        let (fogc, light) = (e.fog, if player { e.light.max(0.62) } else { e.light });
        let m = |c: Rgb| mix(dim(c, light), fogc, fog);
        let ch = cw * 0.5;
        // Wet road (ADR-0008): spray off the rear tyres (not for the ghost).
        let solid = self.paint_a >= 1.0;
        if e.rain > 0.0 && solid {
            let k = if player { (self.speed / MAX_SPEED).clamp(0.0, 1.0) } else { 1.0 };
            let spray = mix([0xb4, 0xbb, 0xc2], fogc, fog);
            self.ellipse(cx, by - ch * 0.45, cw * 0.75, ch * 0.55, spray, 0.1 * e.rain * k, clip);
            for s in [-1.0f32, 1.0] {
                self.ellipse(cx + s * cw * 0.4, by - ch * 0.18, cw * 0.24, ch * 0.26, spray, 0.2 * e.rain * k, clip);
            }
        }
        let body = m(body);
        self.ellipse(cx, by, cw * 0.62, ch * 0.12, m(BLACK), 0.5, clip);
        let tyre = m([0x14, 0x14, 0x16]);
        for s in [-1.0f32, 1.0] {
            let tx = cx + s * cw * 0.37;
            self.rect(tx - cw * 0.1, by - ch * 0.32, tx + cw * 0.1, by, tyre, clip);
        }
        // Lower body with darker sides and a lighter shoulder line.
        self.trap(by - ch * 0.62, cx - cw * 0.47 + lean, cx + cw * 0.47 + lean, by - ch * 0.1, cx - cw * 0.5, cx + cw * 0.5, body, clip);
        self.trap(by - ch * 0.62, cx - cw * 0.47 + lean, cx - cw * 0.38 + lean, by - ch * 0.1, cx - cw * 0.5, cx - cw * 0.41, shade(body, -0.25), clip);
        self.trap(by - ch * 0.62, cx + cw * 0.38 + lean, cx + cw * 0.47 + lean, by - ch * 0.1, cx + cw * 0.41, cx + cw * 0.5, shade(body, -0.25), clip);
        self.rect(cx - cw * 0.45 + lean, by - ch * 0.62, cx + cw * 0.45 + lean, by - ch * 0.56, shade(body, 0.3), clip);
        self.rect(cx - cw * 0.5, by - ch * 0.18, cx + cw * 0.5, by - ch * 0.1, shade(body, -0.4), clip);
        // Cabin glass with a sky reflection stripe.
        let gl = lean * 1.6;
        let glass = m([0x22, 0x28, 0x36]);
        self.trap(by - ch, cx - cw * 0.27 + gl, cx + cw * 0.27 + gl, by - ch * 0.62, cx - cw * 0.39 + lean, cx + cw * 0.39 + lean, glass, clip);
        self.trap(by - ch * 0.97, cx - cw * 0.05 + gl, cx + cw * 0.04 + gl, by - ch * 0.65, cx - cw * 0.17 + lean, cx - cw * 0.06 + lean, m([0x6a, 0x5a, 0x7a]), clip);
        self.rect(cx - cw * 0.28 + gl, by - ch * 1.03, cx + cw * 0.28 + gl, by - ch * 0.97, shade(body, -0.1), clip);
        if player {
            // Spoiler.
            for s in [-0.3f32, 0.3] {
                self.rect(cx + s * cw - cw * 0.02 + lean, by - ch * 0.74, cx + s * cw + cw * 0.02 + lean, by - ch * 0.6, BLACK, clip);
            }
            self.rect(cx - cw * 0.48 + lean, by - ch * 0.8, cx + cw * 0.48 + lean, by - ch * 0.72, shade(body, -0.35), clip);
        }
        // Tail lights, brighter with a glow when braking.
        let tail = if braking { [0xff, 0x2a, 0x2a] } else { [0xa0, 0x12, 0x1c] };
        for s in [-1.0f32, 1.0] {
            let lx = cx + s * cw * 0.35 + lean * 0.5;
            self.rect(lx - cw * 0.1, by - ch * 0.5, lx + cw * 0.1, by - ch * 0.38, mix(tail, fogc, fog), clip);
            // In the dark tail lights glow; on a wet road they reflect as red streaks.
            if light < 0.7 {
                self.ellipse(lx, by - ch * 0.44, cw * 0.2, ch * 0.14, [0xff, 0x30, 0x30], 0.3 * (1.0 - light) * (1.0 - fog), clip);
            }
            if e.wet > 0.0 && solid {
                self.trap_a(by, lx - cw * 0.07, lx + cw * 0.07, by + ch * 0.45, lx - cw * 0.03, lx + cw * 0.03, [0xc0, 0x20, 0x28], 0.3 * e.wet * (1.0 - fog), clip);
            }
            if braking {
                self.ellipse(lx, by - ch * 0.44, cw * 0.22, ch * 0.16, [0xff, 0x30, 0x30], 0.3, clip);
            }
        }
        self.rect(cx - cw * 0.1 + lean * 0.3, by - ch * 0.36, cx + cw * 0.1 + lean * 0.3, by - ch * 0.24, m(WHITE), clip);
    }

    fn player_car(&mut self, behind: f32) {
        let (w, h) = (self.w as f32, self.h as f32);
        let pct = self.speed / MAX_SPEED;
        let rough = if self.offroad() { 2.0 } else { 0.6 };
        let bounce = (self.t * 30.0).sin() * pct * rough * (h / 270.0) + self.crash_t * (self.t * 70.0).sin() * 3.0;
        let scale = self.cam_depth / behind;
        let cw = scale * CAR_W * w / 2.0;
        let by = h * self.horizon - scale * self.car_dy * w / 2.0 + bounce;
        let lean = self.steer_vis * cw * 0.08;
        self.car_body(w / 2.0, by, cw, 0.0, h + 1.0, self.brake > 0.1, lean);
        // Exhaust flicker on throttle.
        if self.throttle > 0.3 && self.speed > 0.0 {
            let ex = w / 2.0 + cw * 0.22;
            let f = 0.5 + 0.5 * (self.t * 50.0).sin();
            self.ellipse(ex, by - cw * 0.04, cw * 0.05 * (1.0 + f), cw * 0.025, [0xff, 0xa0, 0x40], 0.5 * self.throttle, h + 1.0);
        }
    }


    /// 🚘 The player's car as `self.look` says (base sprite + body style + plate). The chase
    /// sprite and the 👻 ghost both draw through here, so the ghost always looks like your car.
    #[allow(clippy::too_many_arguments)]
    fn car_body(&mut self, cx: f32, by: f32, cw: f32, fog: f32, clip: f32, braking: bool, lean: f32) {
        let look = self.look;
        let spoiler = look.style == LOOK_CLASSIC || look.style == LOOK_SPORT;
        self.draw_car(cx, by, cw, look.color, fog, clip, braking, spoiler, lean);
        self.car_style(cx, by, cw, lean, fog, clip, braking);
    }

    /// 🚘 Body-style details over the base sprite, then the licence plate with the car's name.
    #[allow(clippy::too_many_arguments)]
    fn car_style(&mut self, cx: f32, by: f32, cw: f32, lean: f32, fog: f32, full: f32, braking: bool) {
        let look = self.look;
        let fogc = self.pal().fog;
        let ch = cw * 0.5;
        let body = mix(dim(look.color, self.pal().light.max(0.62)), fogc, fog);
        match look.style {
            LOOK_SEDAN => {
                // Boot lid lip and a chrome strip: a three-box saloon.
                self.rect(cx - cw * 0.44 + lean, by - ch * 0.66, cx + cw * 0.44 + lean, by - ch * 0.6, shade(body, 0.35), full);
                self.rect(cx - cw * 0.46, by - ch * 0.56, cx + cw * 0.46, by - ch * 0.53, [0xc8, 0xcc, 0xd2], full);
            }
            LOOK_RETRO => {
                // Tall rounded roof, round tail lights, a chrome bumper.
                self.ellipse(cx + lean * 1.6, by - ch * 1.02, cw * 0.27, ch * 0.06, shade(body, -0.1), 1.0, full);
                for sd in [-1.0f32, 1.0] {
                    let lx = cx + sd * cw * 0.34 + lean * 0.5;
                    self.ellipse(lx, by - ch * 0.44, cw * 0.075, cw * 0.075, [0x30, 0x0a, 0x0c], 1.0, full);
                    let lit = if braking { [0xff, 0x30, 0x30] } else { [0xc0, 0x18, 0x20] };
                    self.ellipse(lx, by - ch * 0.44, cw * 0.06, cw * 0.06, lit, 1.0, full);
                }
                self.rect(cx - cw * 0.5, by - ch * 0.2, cx + cw * 0.5, by - ch * 0.1, [0xd8, 0xdc, 0xe2], full);
            }
            LOOK_SPORT => {
                // White rally stripe over boot and roof, a tall wing on posts.
                self.rect(cx - cw * 0.05 + lean, by - ch * 0.62, cx + cw * 0.05 + lean, by - ch * 0.12, [0xf2, 0xf2, 0xf2], full);
                self.rect(cx - cw * 0.04 + lean * 1.6, by - ch * 1.03, cx + cw * 0.04 + lean * 1.6, by - ch * 0.62, [0xe8, 0xe8, 0xe8], full);
                for sd in [-0.32f32, 0.32] {
                    self.rect(cx + sd * cw - cw * 0.02 + lean, by - ch * 0.98, cx + sd * cw + cw * 0.02 + lean, by - ch * 0.66, BLACK, full);
                }
                self.rect(cx - cw * 0.52 + lean, by - ch * 1.06, cx + cw * 0.52 + lean, by - ch * 0.96, [0x16, 0x16, 0x1a], full);
            }
            LOOK_HATCH => {
                // Short tail: the rear window runs down to the bumper line.
                self.trap(by - ch * 0.62, cx - cw * 0.3 + lean, cx + cw * 0.3 + lean, by - ch * 0.5, cx - cw * 0.34 + lean, cx + cw * 0.34 + lean, [0x22, 0x28, 0x36], full);
            }
            _ => {}
        }
        // Licence plate: the car's name in black on white.
        let n = look.plate_len.clamp(1, 8);
        let (pw, ph) = (cw * 0.44, ch * 0.17);
        let (px, py) = (cx + lean * 0.3, by - ch * 0.31);
        self.rect(px - pw / 2.0 - 1.0, py - ph / 2.0 - 1.0, px + pw / 2.0 + 1.0, py + ph / 2.0 + 1.0, [0x30, 0x30, 0x36], full);
        self.rect(px - pw / 2.0, py - ph / 2.0, px + pw / 2.0, py + ph / 2.0, [0xf4, 0xf4, 0xf0], full);
        let cell = (ph * 0.7 / 5.0).min(pw * 0.92 / (n as f32 * 4.0 - 1.0)).max(0.6);
        let tw = (n as f32 * 4.0 - 1.0) * cell;
        let plate = look.plate;
        self.text_clip(&plate[..n], px - tw / 2.0, py - cell * 2.5, cell, [0x14, 0x14, 0x24], full);
    }


    // ---- cockpit (ADR-0012) ----

    /// Steering-wheel angle to draw (degrees, + = right).
    fn wheel_angle(&self) -> f32 {
        self.wheel_deg.unwrap_or(self.steer_vis * 135.0)
    }

    /// Driver's view overlay: A-pillars, roof, mirror, dash with rev counter, speed, gear and wheel.
    fn cockpit(&mut self) {
        let (w, h) = (self.w as f32, self.h as f32);
        let u = h / 360.0;
        let pct = (self.speed.abs() / MAX_SPEED).min(1.0);
        let rough = if self.offroad() { 2.0 } else { 0.5 };
        let bob = if self.calm { 0.0 } else { (self.t * 30.0).sin() * pct * rough * u + self.crash_t * (self.t * 70.0).sin() * 3.0 * u };
        let dash_top = h * 0.74 + bob;
        let full = h + 1.0;
        // A-pillars and roof header frame the windscreen.
        for side in [-1.0f32, 1.0] {
            let (o_t, i_t, i_b) = (0.0, w * 0.115, w * 0.035);
            let x = |v: f32| if side < 0.0 { v } else { w - v };
            let (a, b) = (x(o_t).min(x(i_t)), x(o_t).max(x(i_t)));
            let (c, d) = (x(0.0).min(x(i_b)), x(0.0).max(x(i_b)));
            self.trap(0.0, a, b, dash_top, c, d, PILLAR, full);
            // Thin lit edge on the inner side of the pillar.
            let (e_t, e_b) = (x(i_t), x(i_b));
            self.trap(0.0, e_t - u, e_t + u, dash_top, e_b - u, e_b + u, PILLAR_EDGE, full);
        }
        self.rect(0.0, 0.0, w, h * 0.04, PILLAR, full);
        // Rear-view mirror: frame, then a dim sky-over-road glass.
        let (mx0, mx1, my0, my1) = (w * 0.39, w * 0.61, h * 0.04, h * 0.12);
        self.rect(w * 0.49, 0.0, w * 0.51, my0 + u, PILLAR, full);
        self.rect(mx0, my0, mx1, my1, PILLAR, full);
        let mid = (my0 + my1) / 2.0;
        let e = self.pal();
        // Daily Drive's daytime town has a blue sky, not the race track's sunset.
        let (sky_a, road, sky_b) = if self.mode == MODE_DAILY && self.env == env::ENV_SUNSET {
            ([0x7a, 0xa2, 0xd0], [0x3a, 0x3c, 0x40], [0xa8, 0xc4, 0xe0])
        } else {
            (e.sky[1], e.road[0], e.sky[2])
        };
        self.rect(mx0 + 2.0 * u, my0 + 2.0 * u, mx1 - 2.0 * u, mid, shade(sky_a, -0.2), full);
        self.rect(mx0 + 2.0 * u, mid, mx1 - 2.0 * u, my1 - 2.0 * u, shade(road, -0.2), full);
        self.rect(mx0 + 2.0 * u, mid - u, mx1 - 2.0 * u, mid, shade(sky_b, -0.3), full);
        // Dashboard band with a lit lip and the instrument hood over the cluster.
        self.rect(0.0, dash_top, w, h, DASH, full);
        self.rect(0.0, dash_top, w, dash_top + 1.5 * u, DASH_LIP, full);
        self.ellipse(w / 2.0, dash_top + 6.0 * u, w * 0.17, 20.0 * u, DASH_LIP, 1.0, full);
        self.ellipse(w / 2.0, dash_top + 7.5 * u, w * 0.165, 19.0 * u, DASH, 1.0, full);
        // Rev counter: 0–8000 rpm over 240°, red from 6000.
        let (tx, ty, tr) = (w / 2.0 - 40.0 * u, dash_top + 30.0 * u, 26.0 * u);
        self.disc(tx, ty, tr + 1.5 * u, 0.0, DIAL_RIM);
        self.disc(tx, ty, tr, 0.0, DIAL);
        for k in 0..=8 {
            let a = (-120.0 + 30.0 * k as f32).to_radians();
            let (sx, sy) = (a.sin(), -a.cos());
            let col = if k >= 6 { [0xe5, 0x48, 0x4d] } else { [0xd0, 0xd0, 0xd4] };
            self.line(tx + sx * tr * 0.72, ty + sy * tr * 0.72, tx + sx * tr * 0.92, ty + sy * tr * 0.92, 0.9 * u, col);
        }
        let rpm = if self.car.engine_on { self.car.rpm().clamp(0.0, 8000.0) } else { 0.0 };
        let a = (-120.0 + 240.0 * rpm / 8000.0).to_radians();
        self.line(tx, ty, tx + a.sin() * tr * 0.86, ty - a.cos() * tr * 0.86, 1.2 * u, [0xff, 0x55, 0x00]);
        self.disc(tx, ty, 3.0 * u, 0.0, DIAL_RIM);
        // Digital speed and gear.
        let kmh = self.speed_kmh().abs().round().min(999.0) as u32;
        let digits: Vec<u8> = kmh.to_string().bytes().collect();
        let cell = 2.6 * u;
        let sw = digits.len() as f32 * 4.0 * cell - cell;
        let (sx, sy) = (w / 2.0 + 40.0 * u, dash_top + 10.0 * u);
        self.rect(sx - 22.0 * u, sy - 3.0 * u, sx + 22.0 * u, sy + 40.0 * u, DIAL, full);
        self.text(&digits, sx - sw / 2.0, sy, cell, [0xf2, 0xf2, 0xf2]);
        // Daily Drive automatic shows D (or R); every manual shows the gear.
        let auto = false;
        let g = match self.car.gear {
            -1 => b'R',
            0 => b'N',
            _ if auto => b'D',
            n => b'0' + n.clamp(1, 9) as u8,
        };
        let gc = 3.2 * u;
        self.text(&[g], sx - 1.5 * gc, sy + 19.0 * u, gc, [0xff, 0x55, 0x00]);
        // Steering wheel, turned by the real wheel angle.
        self.steering_wheel(w / 2.0, h * 0.97 + bob, u, self.wheel_angle());
    }

    /// Fill a disc (r_in = 0) or ring.
    fn disc(&mut self, cx: f32, cy: f32, r: f32, r_in: f32, c: Rgb) {
        let (y0, y1) = ((cy - r).floor().max(0.0) as usize, (cy + r).ceil().min(self.h as f32).max(0.0) as usize);
        let (x0, x1) = ((cx - r).floor().max(0.0) as usize, (cx + r).ceil().min(self.w as f32).max(0.0) as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                if d <= r && d >= r_in {
                    self.put(x, y, c);
                }
            }
        }
    }

    /// Thick line segment (half-thickness `t`).
    fn line(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, t: f32, c: Rgb) {
        let (bx0, bx1) = ((x0.min(x1) - t).floor().max(0.0) as usize, (x0.max(x1) + t).ceil().min(self.w as f32).max(0.0) as usize);
        let (by0, by1) = ((y0.min(y1) - t).floor().max(0.0) as usize, (y0.max(y1) + t).ceil().min(self.h as f32).max(0.0) as usize);
        let (dx, dy) = (x1 - x0, y1 - y0);
        let len2 = (dx * dx + dy * dy).max(1e-6);
        for y in by0..by1 {
            for x in bx0..bx1 {
                let (px, py) = (x as f32 + 0.5 - x0, y as f32 + 0.5 - y0);
                let k = ((px * dx + py * dy) / len2).clamp(0.0, 1.0);
                if (px - k * dx).powi(2) + (py - k * dy).powi(2) <= t * t {
                    self.put(x, y, c);
                }
            }
        }
    }

    /// 3×5 bitmap glyphs (digits, N, R), `cell` pixels per dot, top-left at (x, y).
    fn text(&mut self, s: &[u8], x: f32, y: f32, cell: f32, c: Rgb) {
        self.text_clip(s, x, y, cell, c, self.h as f32 + 1.0);
    }

    /// `text` that hides below screen row `clip` (a sprite behind a hill crest).
    #[allow(clippy::too_many_arguments)]
    fn text_clip(&mut self, s: &[u8], x: f32, y: f32, cell: f32, c: Rgb, clip: f32) {
        for (i, &ch) in s.iter().enumerate() {
            let bits = glyph(ch);
            let gx = x + i as f32 * 4.0 * cell;
            for row in 0..5 {
                for col in 0..3 {
                    if bits & (1 << (14 - (row * 3 + col))) != 0 {
                        let (px, py) = (gx + col as f32 * cell, y + row as f32 * cell);
                        self.rect(px, py, px + cell, py + cell, c, clip);
                    }
                }
            }
        }
    }

    /// Round wheel with three spokes, a hub and an orange 12 o'clock stripe, rotated by `deg`.
    fn steering_wheel(&mut self, cx: f32, cy: f32, u: f32, deg: f32) {
        let (r_out, r_in, r_hub, spoke) = (104.0 * u, 90.0 * u, 26.0 * u, 7.0 * u);
        let (sn, cs) = deg.to_radians().sin_cos();
        let (y0, y1) = ((cy - r_out).floor().max(0.0) as usize, (cy + r_out).ceil().min(self.h as f32).max(0.0) as usize);
        let (x0, x1) = ((cx - r_out).floor().max(0.0) as usize, (cx + r_out).ceil().min(self.w as f32).max(0.0) as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = (dx * dx + dy * dy).sqrt();
                if d > r_out {
                    continue;
                }
                // Back into the wheel's own frame (undo the clockwise screen rotation).
                let (lx, ly) = (cs * dx + sn * dy, -sn * dx + cs * dy);
                let c = if d >= r_in {
                    if ly < 0.0 && lx.abs() < 6.0 * u {
                        [0xff, 0x55, 0x00]
                    } else {
                        // Lit from above: lighter on the top of the rim, darker at the inner edge.
                        let t = (d - r_in) / (r_out - r_in);
                        shade(RIM, 0.25 * (1.0 - (t - 0.45).abs() * 2.0) - 0.15 * (dy / r_out))
                    }
                } else if d <= r_hub {
                    if d <= r_hub * 0.35 { [0xff, 0x55, 0x00] } else if d >= r_hub - 1.5 * u { shade(RIM, 0.2) } else { HUB }
                } else if (ly.abs() < spoke && lx.abs() < r_in + 1.0) || (lx.abs() < spoke * 1.2 && ly > 0.0) {
                    SPOKE
                } else {
                    continue;
                };
                self.put(x, y, c);
            }
        }
    }
}

// ---- C ABI for wasm ----
// Every `p` must come from `sim_new`; the wasm host is single-threaded.

macro_rules! sim {
    ($p:expr) => {
        unsafe { &mut *$p }
    };
}

#[no_mangle]
pub extern "C" fn sim_new(w: u32, h: u32) -> *mut Sim {
    Box::into_raw(Box::new(Sim::new(w as usize, h as usize)))
}

#[no_mangle]
pub extern "C" fn sim_step(p: *mut Sim, dt: f32, steer: f32, throttle: f32, brake: f32, clutch: f32) {
    let s = sim!(p);
    s.step(dt, steer, throttle, brake, clutch);
    if s.render_on {
        s.render();
    }
}

/// 🎨 ADR-0017: 0 = skip the software frame (the page draws the 3D view), 1 = draw it.
#[no_mangle]
pub extern "C" fn sim_set_render(p: *mut Sim, on: u32) {
    sim!(p).render_on = on != 0;
}

/// 🎨 Segments in the current road (Arcade / Clutch School / real tracks); 0 in Daily Drive.
#[no_mangle]
pub extern "C" fn sim_world_len(p: *mut Sim) -> u32 {
    let s = sim!(p);
    if s.mode == MODE_DAILY { 0 } else { s.segs.len() as u32 }
}

/// 🎨 Write `world3d::WORLD_STRIDE` floats per segment to `out` (allocate with `sim_alloc_f32`).
#[no_mangle]
pub extern "C" fn sim_world(p: *mut Sim, out: *mut f32) {
    let s = sim!(p);
    let w = world3d::world(&s.segs, &s.marks, if s.show_cues { &s.boards } else { &[] });
    unsafe { std::ptr::copy_nonoverlapping(w.as_ptr(), out, w.len()) };
}

/// 📏 Road width per segment (ADR-0040), 2 floats each: [half-width m, kerb bits
/// (`KERB_L` 1 · `KERB_R` 2 · `KERB_KNOWN` 128)]. Same count as `sim_world_len`.
#[no_mangle]
pub extern "C" fn sim_road_w(p: *mut Sim, out: *mut f32) {
    let s = sim!(p);
    let v: Vec<f32> = s.segs.iter().flat_map(|g| [g.half_w, g.kerb as f32]).collect();
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len()) };
}

/// 🎨 The player's car and the scene state, `world3d::POSE_LEN` floats:
/// [0] car position in segments (float) · [1] lateral x (road half-widths) · [2] km/h ·
/// [3] camera preset · [4] env preset · [5] crash shake 0..1 · [6] off road 0/1 ·
/// [7] ghost on · [8] ghost position in segments · [9] ghost x · [10] road half-width (m) ·
/// [11] wheel angle (deg, NaN = none) · [12] look style · [13..16] paint r, g, b (0..1) ·
/// [16] 🎯 perfect ghost on · [17] its position in segments · [18] its x (ADR-0039) ·
/// [19] 🤝 friend ghost on · [20] its position in segments · [21] its x (ADR-0046).
#[no_mangle]
pub extern "C" fn sim_pose(p: *mut Sim, out: *mut f32) {
    let s = sim!(p);
    let n = s.segs.len().max(1) as f32;
    let (gon, gz, gx) = match s.ghost { Some((z, x)) => (1.0, z * n, x), None => (0.0, 0.0, 0.0) };
    let (pon, pz, px) = match s.ghost2 { Some((z, x)) => (1.0, z.rem_euclid(1.0) * n, x), None => (0.0, 0.0, 0.0) };
    let (fon, fz, fx) = match s.ghost3 { Some((z, x)) => (1.0, z.rem_euclid(1.0) * n, x), None => (0.0, 0.0, 0.0) };
    let c = s.look.color;
    let v: [f32; world3d::POSE_LEN] = [
        s.player_world_z().rem_euclid(s.track_len) / SEG_LEN,
        s.player_x,
        s.speed_kmh(),
        s.camera as f32,
        s.env as f32,
        s.crash_t.clamp(0.0, 1.0),
        if s.offroad() { 1.0 } else { 0.0 },
        gon,
        gz,
        gx,
        s.half_w(),
        s.wheel_deg.unwrap_or(f32::NAN),
        s.look.style as f32,
        c[0] as f32 / 255.0,
        c[1] as f32 / 255.0,
        c[2] as f32 / 255.0,
        pon,
        pz,
        px,
        fon,
        fz,
        fx,
    ];
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len()) };
}









/// 🎨 Write up to `max` traffic cars (`world3d::TRAFFIC_STRIDE` floats each); returns how many.
#[no_mangle]
pub extern "C" fn sim_traffic3d(p: *mut Sim, out: *mut f32, max: u32) -> u32 {
    let s = sim!(p);
    if s.mode == MODE_DAILY {
        return 0;
    }
    #[allow(unused_mut)]
    let mut k = if s.traffic_on { s.traffic.len().min(max as usize) } else { 0 };
    for (i, t) in s.traffic.iter().take(k).enumerate() {
        let v = [t.z.rem_euclid(s.track_len) / SEG_LEN, t.lane, t.color[0] as f32 / 255.0, t.color[1] as f32 / 255.0, t.color[2] as f32 / 255.0];
        unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out.add(i * world3d::TRAFFIC_STRIDE), v.len()) };
    }
    // 🏎️ Rivals (ADR-0044) follow the traffic in the same layout.
    k as u32
}

#[no_mangle]
pub extern "C" fn sim_frame(p: *mut Sim) -> *const u8 {
    sim!(p).fb.as_ptr()
}


/// 🚘 Player car look: style (LOOK_*), paint (r, g, b), and up to 8 plate characters (A–Z, 0–9,
/// space, -) at `ptr`. Render only.
#[no_mangle]
pub extern "C" fn sim_set_look(p: *mut Sim, style: u32, r: u32, g: u32, b: u32, ptr: *const u8, len: u32) {
    let s = sim!(p);
    let n = (len as usize).min(8);
    let src: &[u8] = if n > 0 { unsafe { std::slice::from_raw_parts(ptr, n) } } else { &[] };
    let mut plate = [b' '; 8];
    for (i, &c) in src.iter().enumerate() {
        let c = c.to_ascii_uppercase();
        plate[i] = if c.is_ascii_alphanumeric() || c == b'-' { c } else { b' ' };
    }
    s.look = CarLook { style: style.min(LOOK_HATCH as u32) as u8, color: [r.min(255) as u8, g.min(255) as u8, b.min(255) as u8], plate, plate_len: n.max(1) };
}

/// 🧱 Barriers on/off: walls at the road edge (drawn and solid).
#[no_mangle]
pub extern "C" fn sim_set_barriers(p: *mut Sim, on: u32) {
    sim!(p).barriers = on != 0;
}

/// 🚗 Other cars on/off. Off = you have the track to yourself.
#[no_mangle]
pub extern "C" fn sim_set_traffic(p: *mut Sim, on: u32) {
    sim!(p).set_traffic(on != 0);
}

/// Number of forward gears of the fitted car.
#[no_mangle]
pub extern "C" fn sim_car_gears(p: *mut Sim) -> u32 {
    sim!(p).car.spec.n_gears as u32
}

/// Redline (rpm) of the fitted car.
#[no_mangle]
pub extern "C" fn sim_car_redline(p: *mut Sim) -> f32 {
    sim!(p).car.spec.redline
}

#[no_mangle]
pub extern "C" fn sim_reset(p: *mut Sim) {
    sim!(p).reset();
}


/// 0 = Clutch School (manual), 1 = Arcade (plug and play). Resets the car.
#[no_mangle]
pub extern "C" fn sim_set_mode(p: *mut Sim, mode: u32) {
    let s = sim!(p);
    s.mode = mode;
    s.reset();
}

#[no_mangle]
pub extern "C" fn sim_mode(p: *mut Sim) -> u32 {
    sim!(p).mode
}

#[no_mangle]
pub extern "C" fn sim_overtakes(p: *mut Sim) -> u32 {
    sim!(p).overtakes
}

/// Bird's-eye map: `sim_map_len` floats at `sim_map_ptr`, as (x, y, elevation) triplets in 0..1.
#[no_mangle]
pub extern "C" fn sim_map_ptr(p: *mut Sim) -> *const f32 {
    sim!(p).map.as_ptr()
}

#[no_mangle]
pub extern "C" fn sim_map_len(p: *mut Sim) -> u32 {
    sim!(p).map.len() as u32
}

/// Player's progress round the lap, 0..1 (where the car is, not the camera).
#[no_mangle]
pub extern "C" fn sim_player_progress(p: *mut Sim) -> f32 {
    let s = sim!(p);
    ((s.position + s.player_z) / s.track_len).rem_euclid(1.0)
}

/// Ghost car of the best lap (ADR-0002): progress 0..1 and lateral x; `on` = 0 hides it.
#[no_mangle]
pub extern "C" fn sim_set_ghost(p: *mut Sim, z_frac: f32, x: f32, on: u32) {
    let s = sim!(p);
    s.ghost = if on != 0 && z_frac.is_finite() && x.is_finite() { Some((z_frac, x.clamp(-2.5, 2.5))) } else { None };
}

/// Ghost slot `slot` (0 = 👻 your best, same as `sim_set_ghost`; 1 = 🎯 perfect lap, ADR-0039;
/// 2 = 🤝 friend ghost, ADR-0046):
/// progress 0..1 and lateral x; `on` = 0 hides it. Other slots are ignored.
#[no_mangle]
pub extern "C" fn sim_set_ghost_n(p: *mut Sim, slot: u32, z_frac: f32, x: f32, on: u32) {
    let s = sim!(p);
    let g = if on != 0 && z_frac.is_finite() && x.is_finite() { Some((z_frac, x.clamp(-2.5, 2.5))) } else { None };
    match slot {
        0 => s.ghost = g,
        1 => s.ghost2 = g,
        2 => s.ghost3 = g,
        _ => {}
    }
}

#[no_mangle]
pub extern "C" fn sim_traffic_len(p: *mut Sim) -> u32 {
    let s = sim!(p);
    (s.traffic.len() + s.rival_count()) as u32
}

/// Progress round the lap (0..1) of traffic car `i`.
#[no_mangle]
pub extern "C" fn sim_traffic_progress(p: *mut Sim, i: u32) -> f32 {
    let s = sim!(p);
    let i = i as usize;
    match s.traffic.get(i) {
        Some(c) => (c.z / s.track_len).rem_euclid(1.0),
        // 🏎️ Rivals come after the traffic on the map.
        None => s.rival_z(i - s.traffic.len()).map_or(-1.0, |z| z / s.track_len),
    }
}

/// Dynamic Track: switch to a generated lap (focus 0..9, difficulty 0..1, seed);
/// focus 255 = back to the default lap. Keeps the car moving.
#[no_mangle]
pub extern "C" fn sim_set_track(p: *mut Sim, focus: u32, difficulty: f32, seed: u32) {
    let spec = if focus == 255 { None } else { Some(TrackSpec { focus, difficulty, seed }) };
    sim!(p).set_track(spec);
}

/// 🏁 Real track (ADR-0016): load track `i` of `real_tracks::TRACKS` (255 = the default lap).
/// The car goes back to the start line, stopped.
#[no_mangle]
pub extern "C" fn sim_set_real(p: *mut Sim, i: u32) {
    sim!(p).set_real(if i == 255 { None } else { Some(i as usize) });
}

/// The loaded real track's index, or 255 on any other lap.
#[no_mangle]
pub extern "C" fn sim_real(p: *mut Sim) -> u32 {
    sim!(p).real.map_or(255, |i| i as u32)
}

/// Number of real tracks.
#[no_mangle]
pub extern "C" fn sim_real_count() -> u32 {
    real_tracks::TRACKS.len() as u32
}

/// Facts for track `i` (REAL_INFO_N floats): [official m, our m, official turns, our turns,
/// approximate 0/1, flying-lap time on the Arcade line (s), elevation range (m), 📏 narrowest and
/// widest full road width (m, ADR-0040)]. Returns 0 if `i` is out of range.
pub const REAL_INFO_N: usize = 9;
#[no_mangle]
pub extern "C" fn sim_real_info(i: u32, out: *mut f32) -> u32 {
    let Some(t) = real_tracks::TRACKS.get(i as usize) else { return 0 };
    let segs = t.build();
    let line = racing_line::solve(&segs, LAT_G_PER_CURVE / GRIP_ARCADE);
    let (lo, hi) = segs.iter().fold((f32::MAX, f32::MIN), |(a, b), s| (a.min(s.y1), b.max(s.y1)));
    let v = [
        t.official_m,
        segs.len() as f32 * SEG_LEN / UNITS_PER_M,
        t.official_turns as f32,
        corners::corners_real(&segs, corners::REAL_CORNERS).len() as f32,
        if t.approximate { 1.0 } else { 0.0 },
        line.lap_time,
        (hi - lo) / UNITS_PER_M,
        2.0 * segs.iter().map(|s| s.half_w).fold(f32::MAX, f32::min),
        2.0 * segs.iter().map(|s| s.half_w).fold(0.0, f32::max),
    ];
    let out = unsafe { std::slice::from_raw_parts_mut(out, REAL_INFO_N) };
    out.copy_from_slice(&v);
    1
}

/// ⏱️ Timing (ADR-0016), SECTORS_N floats: [sector lines passed this lap (0..2), lap time at
/// the sector 1 line, at the sector 2 line, last lap's sector 1, 2, 3 times, last lap counts 0/1,
/// why not (0 ok, 1 sector line missed / reversed over the line, 2 track limits), sector 1 line
/// and sector 2 line as a fraction of the lap, seconds off the road this lap].
pub const SECTORS_N: usize = 11;
#[no_mangle]
pub extern "C" fn sim_sectors(p: *mut Sim, out: *mut f32) {
    let s = sim!(p);
    let n = s.segs.len().max(1) as f32;
    let v = [
        s.next_sector as f32,
        s.sector_t[0],
        s.sector_t[1],
        s.last_sectors[0],
        s.last_sectors[1],
        s.last_sectors[2],
        if s.last_valid { 1.0 } else { 0.0 },
        s.last_invalid as f32,
        s.sector_marks[0] as f32 / n,
        s.sector_marks[1] as f32 / n,
        s.limits_t,
    ];
    let out = unsafe { std::slice::from_raw_parts_mut(out, SECTORS_N) };
    out.copy_from_slice(&v);
}

/// Corner label as UTF-8 into `out` (at most `max` bytes): "Turn 3 · Paddock Hill" on a real
/// track, "Turn 3" elsewhere. Returns the byte length (0 = no such corner).
#[no_mangle]
pub extern "C" fn sim_corner_label(p: *mut Sim, id: u32, out: *mut u8, max: u32) -> u32 {
    let label = sim!(p).corner_label(id as usize);
    let mut k = label.len().min(max as usize);
    while !label.is_char_boundary(k) {
        k -= 1;
    }
    let out = unsafe { std::slice::from_raw_parts_mut(out, k) };
    out.copy_from_slice(&label.as_bytes()[..k]);
    k as u32
}

/// 🏁 Track `i`'s "key\tname" as UTF-8 into `out` (at most `max` bytes), e.g.
/// "real-ctmp-gp\tCTMP Grand Prix". The page lists local tracks (index ≥ `real_tracks::BUILT_IN`,
/// built in locally) with this. Returns the byte length (0 = no such track).
#[no_mangle]
pub extern "C" fn sim_real_label(i: u32, out: *mut u8, max: u32) -> u32 {
    let Some(t) = real_tracks::TRACKS.get(i as usize) else { return 0 };
    let label = format!("{}\t{}", t.key, t.name);
    let mut k = label.len().min(max as usize);
    while !label.is_char_boundary(k) {
        k -= 1;
    }
    let out = unsafe { std::slice::from_raw_parts_mut(out, k) };
    out.copy_from_slice(&label.as_bytes()[..k]);
    k as u32
}

/// Scratch bytes for `sim_corner_label` and `sim_real_label`.
#[no_mangle]
pub extern "C" fn sim_alloc_u8(n: u32) -> *mut u8 {
    let mut v = vec![0u8; n as usize];
    let ptr = v.as_mut_ptr();
    std::mem::forget(v);
    ptr
}

/// 🧑‍🏫 Arcade coach ladder: the level (0..1) where element `i` joins the lap, or −1 past the end.
/// Elements: see `track_gen::EL_*` (0 sweepers … 9 weather).
#[no_mangle]
pub extern "C" fn sim_ladder_unlock(i: u32) -> f32 {
    track_gen::LADDER.get(i as usize).copied().unwrap_or(-1.0)
}

/// Bit mask of the coach elements on the current lap (0 on a non-coach lap). Traffic counts
/// only while traffic is on.
#[no_mangle]
pub extern "C" fn sim_track_elements(p: *mut Sim) -> u32 {
    let s = sim!(p);
    match s.spec {
        Some(sp) if track_gen::is_ladder(sp.focus) => {
            let m = track_gen::ladder_mask(sp.difficulty);
            if s.traffic_on { m } else { m & !(1 << track_gen::EL_TRAFFIC) }
        }
        _ => 0,
    }
}

/// Stats of the last finished lap: LAPSTATS_N floats (see `LapStats::to_array`).
#[no_mangle]
pub extern "C" fn sim_last_stats(p: *mut Sim, out: *mut f32) {
    let a = sim!(p).last_stats.to_array();
    unsafe { std::ptr::copy_nonoverlapping(a.as_ptr(), out, LAPSTATS_N) };
}

/// Vector of the last finished lap: LAPVEC_N floats (ADR-0001 layout, see `VEC_BINS`).
#[no_mangle]
pub extern "C" fn sim_last_vector(p: *mut Sim, out: *mut f32) {
    let a = sim!(p).last_vec;
    unsafe { std::ptr::copy_nonoverlapping(a.as_ptr(), out, LAPVEC_N) };
}

/// Optimal-line vector of the current track: LAPVEC_N floats, same layout as `sim_last_vector`.
#[no_mangle]
pub extern "C" fn sim_line_vector(p: *mut Sim, out: *mut f32) {
    let a = sim!(p).line_vector();
    unsafe { std::ptr::copy_nonoverlapping(a.as_ptr(), out, LAPVEC_N) };
}

/// Number of corners on the current track (ADR-0005).
#[no_mangle]
pub extern "C" fn sim_corner_count(p: *mut Sim) -> u32 {
    sim!(p).corners.len() as u32
}

/// 🚦 Tint corner `id`'s signs (T-number sign, 3·2·1 boards, landmark): `rgb` = 0xRRGGBB, or
/// −1 for the sign's own colours. Returns 1 if the corner exists.
#[no_mangle]
pub extern "C" fn sim_set_corner_tint(p: *mut Sim, id: u32, rgb: i32) -> u32 {
    let c = if rgb < 0 { None } else { Some([(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8]) };
    sim!(p).set_corner_tint(id as usize, c) as u32
}

/// 🚦 All signs back to their own colours.
#[no_mangle]
pub extern "C" fn sim_clear_corner_tints(p: *mut Sim) {
    let s = sim!(p);
    s.corner_tint = vec![None; s.corners.len()];
}

/// 🚦 Corner (1-based id) the player's car is in now (its analysis window); 0 = none.
#[no_mangle]
pub extern "C" fn sim_corner_at(p: *mut Sim) -> u32 {
    let s = sim!(p);
    s.corner_at_seg(s.player_seg()) as u32
}

/// Corner layout: per corner [start, apex, end] segment indices as f32 (`corners::META_N`).
#[no_mangle]
pub extern "C" fn sim_corner_meta(p: *mut Sim, out: *mut f32) {
    let s = sim!(p);
    let v: Vec<f32> = s.corners.iter().flat_map(|c| [c.start as f32, c.apex as f32, c.end as f32]).collect();
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len()) };
}

/// 🎯 Corner analysis windows (ADR-0005, used by ADR-0039): per corner [from, to) segment indices
/// as f32, in lap order. The windows tile the lap; a window may wrap the start line (from > to).
/// Writes `sim_corner_count` × 2 floats.
#[no_mangle]
pub extern "C" fn sim_corner_windows(p: *mut Sim, out: *mut f32) {
    let s = sim!(p);
    let v: Vec<f32> = s.corners.iter().flat_map(|c| [c.from as f32, c.to as f32]).collect();
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len()) };
}

/// Per corner of the last lap, `corners::STATS_N` floats: [time_lost_s, entry_kmh, ideal_entry_kmh,
/// apex_kmh, ideal_apex_kmh, exit_kmh, ideal_exit_kmh, max_dev, offroad_s]. NaN = not measured.
/// Writes `sim_corner_count` × STATS_N floats (NaN before the first lap); returns corners written.
#[no_mangle]
pub extern "C" fn sim_last_corners(p: *mut Sim, out: *mut f32) -> u32 {
    let s = sim!(p);
    let n = s.corners.len();
    let mut v = vec![f32::NAN; n * corners::STATS_N];
    if s.last_corners.len() == n {
        for (k, c) in s.last_corners.iter().enumerate() {
            v[k * corners::STATS_N..(k + 1) * corners::STATS_N].copy_from_slice(&c.to_array());
        }
    }
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len()) };
    if s.last_corners.len() == n { n as u32 } else { 0 }
}

/// Coaching cues on/off (ADR-0003): braking boards are drawn only while on.
#[no_mangle]
pub extern "C" fn sim_set_cues(p: *mut Sim, on: u32) {
    sim!(p).show_cues = on != 0;
}

/// Number of coaching cues on the current line (ADR-0003).
#[no_mangle]
pub extern "C" fn sim_cue_count(p: *mut Sim) -> u32 {
    sim!(p).cues.len() as u32
}

/// All cues in lap order, `cues::CUE_N` floats each: [segment, kind, corner id, target km/h].
/// Kind: 0 brake, 1 turn-in, 2 apex, 3 gas. Writes `sim_cue_count` × CUE_N floats.
#[no_mangle]
pub extern "C" fn sim_cues(p: *mut Sim, out: *mut f32) {
    let v: Vec<f32> = sim!(p).cues.iter().flat_map(|q| [q.seg as f32, q.kind as f32, q.corner as f32, q.kmh]).collect();
    unsafe { std::ptr::copy_nonoverlapping(v.as_ptr(), out, v.len()) };
}

/// 🎛️ Steering-wheel force from the tyres' aligning torque, −1..1 (+ = pull right). ADR-0015 I1.
#[no_mangle]
pub extern "C" fn sim_ffb_torque(p: *mut Sim) -> f32 {
    sim!(p).ffb_torque()
}

/// 🗣️ Co-driver: corner `id` (1-based) as signed sharpness: the apex |curve| with + = right,
/// − = left (≈1–3 easy, 3–5.5 medium, 5.5–8.5 sharp, ≥ 8.5 hairpin). 0 if there is no such corner.
#[no_mangle]
pub extern "C" fn sim_corner_shape(p: *mut Sim, id: u32) -> f32 {
    let s = sim!(p);
    match s.corners.iter().find(|c| c.id == id as usize) {
        Some(c) => c.sign * s.segs[c.apex % s.segs.len()].curve.abs(),
        None => 0.0,
    }
}

/// Next cue ahead of the car: writes [kind, corner id, metres, target km/h]; returns 0 if there is none.
#[no_mangle]
pub extern "C" fn sim_next_cue(p: *mut Sim, out: *mut f32) -> u32 {
    let s = sim!(p);
    match cues::next_cue(&s.cues, s.player_world_z().rem_euclid(s.track_len), s.track_len) {
        Some((q, d)) => {
            let a = [q.kind as f32, q.corner as f32, d, q.kmh];
            unsafe { std::ptr::copy_nonoverlapping(a.as_ptr(), out, 4) };
            1
        }
        None => 0,
    }
}

/// Lateral position in road half-widths (|x| > 1 = off the road), for force feedback.
#[no_mangle]
pub extern "C" fn sim_player_x(p: *mut Sim) -> f32 {
    sim!(p).player_x
}

/// Curve of the segment under the car (+ = bends right), for force feedback.
#[no_mangle]
pub extern "C" fn sim_curve(p: *mut Sim) -> f32 {
    let s = sim!(p);
    if s.mode == MODE_DAILY {
        return 0.0;
    }
    s.segs[s.seg_index(s.position + s.player_z)].curve
}

/// Tyre load / grip for sound (ADR-0010): steer needed to hold the bend, k_lat·pct²·|curve|
/// (off-road grip included). 1 = full lock just holds it; above 1 the car slides wide. Read-only.
#[no_mangle]
pub extern "C" fn sim_grip_use(p: *mut Sim) -> f32 {
    let s = sim!(p);
    let pct = (s.speed.abs() / MAX_SPEED).min(1.0);
    let k = s.k_lat() / if s.offroad() { OFFROAD_GRIP } else { 1.0 };
    k * pct * pct * s.segs[s.seg_index(s.position + s.player_z)].curve.abs()
}

/// Debug/testing: move the car to a fraction of the lap (keeps speed and stats).
#[no_mangle]
pub extern "C" fn sim_debug_jump(p: *mut Sim, frac: f32) {
    let s = sim!(p);
    s.position = (frac.rem_euclid(1.0) * s.track_len - s.player_z).rem_euclid(s.track_len);
    s.started = true;
}

/// Scratch buffer the browser can pass to `sim_last_stats`.
#[no_mangle]
pub extern "C" fn sim_alloc_f32(n: u32) -> *mut f32 {
    let mut v = vec![0.0f32; n as usize];
    let ptr = v.as_mut_ptr();
    std::mem::forget(v);
    ptr
}

/// Camera preset (ADR-0012): 0 chase, 1 close chase, 2 cockpit. Render-only.
/// 👓 Calm camera on (1) / off (0) (ADR-0048).
#[no_mangle]
pub extern "C" fn sim_set_calm(p: *mut Sim, on: u32) {
    sim!(p).set_calm(on != 0);
}

#[no_mangle]
pub extern "C" fn sim_set_camera(p: *mut Sim, preset: u32) {
    sim!(p).camera = preset % CAM_COUNT;
}

#[no_mangle]
pub extern "C" fn sim_camera(p: *mut Sim) -> u32 {
    sim!(p).camera
}

/// Real steering-wheel angle (degrees, + = right) for the cockpit wheel graphic.
#[no_mangle]
pub extern "C" fn sim_set_wheel_angle(p: *mut Sim, deg: f32) {
    sim!(p).wheel_deg = if deg.is_finite() { Some(deg.clamp(-1080.0, 1080.0)) } else { None };
}

/// Weather / time of day (ADR-0008): 0 sunset, 1 night, 2 rain, 3 fog. Rain lowers grip
/// and braking, so the racing line, cues and ideal speeds are solved again.
#[no_mangle]
pub extern "C" fn sim_set_env(p: *mut Sim, preset: u32) {
    sim!(p).set_env(preset % env::ENV_COUNT);
}

#[no_mangle]
pub extern "C" fn sim_env(p: *mut Sim) -> u32 {
    sim!(p).env
}

#[no_mangle]
pub extern "C" fn sim_set_line(p: *mut Sim, on: u32) {
    sim!(p).show_line = on != 0;
}

/// Predicted flying-lap time (s) on the optimal line.
#[no_mangle]
pub extern "C" fn sim_line_time(p: *mut Sim) -> f32 {
    sim!(p).line.lap_time
}

/// `sim_line_len` floats at `sim_line_ptr`: (x, target speed fraction, pedal -1/0/1) per segment.
#[no_mangle]
pub extern "C" fn sim_line_ptr(p: *mut Sim) -> *const f32 {
    sim!(p).line_flat.as_ptr()
}

#[no_mangle]
pub extern "C" fn sim_line_len(p: *mut Sim) -> u32 {
    sim!(p).line_flat.len() as u32
}

/// Ideal speed (km/h) on the optimal line where the car is now.
#[no_mangle]
pub extern "C" fn sim_line_target_kmh(p: *mut Sim) -> f32 {
    let s = sim!(p);
    let i = s.seg_index(s.position + s.player_z);
    s.line.p[i] * 240.0
}

#[no_mangle]
pub extern "C" fn sim_speed_kmh(p: *mut Sim) -> f32 {
    sim!(p).speed_kmh()
}

#[no_mangle]
pub extern "C" fn sim_velocity(p: *mut Sim) -> f32 {
    sim!(p).car.v
}

#[no_mangle]
pub extern "C" fn sim_accel(p: *mut Sim) -> f32 {
    sim!(p).car.accel
}

#[no_mangle]
pub extern "C" fn sim_lap_time(p: *mut Sim) -> f32 {
    sim!(p).lap_time
}

#[no_mangle]
pub extern "C" fn sim_laps(p: *mut Sim) -> u32 {
    sim!(p).laps
}

/// Returns the just-finished lap time in seconds once, else -1.
#[no_mangle]
pub extern "C" fn sim_take_lap(p: *mut Sim) -> f32 {
    sim!(p).take_lap()
}

#[no_mangle]
pub extern "C" fn sim_offroad(p: *mut Sim) -> u32 {
    sim!(p).offroad() as u32
}

#[no_mangle]
pub extern "C" fn sim_progress(p: *mut Sim) -> f32 {
    let s = sim!(p);
    s.position / s.track_len
}

#[no_mangle]
pub extern "C" fn sim_rpm(p: *mut Sim) -> f32 {
    sim!(p).car.rpm()
}

/// -1 reverse, 0 neutral, 1..6.
#[no_mangle]
pub extern "C" fn sim_gear(p: *mut Sim) -> i32 {
    sim!(p).car.gear
}



// ---- 🚦 Daily Drive (ADR-0013) ----









#[no_mangle]
pub extern "C" fn sim_engine_on(p: *mut Sim) -> u32 {
    sim!(p).car.engine_on as u32
}






/// Bitmask of events since the last call (stall 1, grind 2, start refused 4, started 8, crash 16).
#[no_mangle]
pub extern "C" fn sim_events(p: *mut Sim) -> u32 {
    sim!(p).car.take_events()
}



#[cfg(test)]
mod road_width_tests;

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    #[test]
    fn new_track_line_starts_under_the_car() {
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        s.player_x = 0.6;
        s.set_track(Some(TrackSpec { focus: track_gen::FOCUS_LADDER, difficulty: 0.4, seed: 9 }));
        let me = s.player_seg();
        assert!((s.line_x_drawn(me) - 0.6).abs() < 1e-4, "drawn line at the car: {}", s.line_x_drawn(me));
        let far = (me + LINE_BLEND + 5) % s.segs.len();
        assert_eq!(s.line_x_drawn(far), s.line.x[far], "optimal line after the blend");
        // Driving past the blend clears it.
        for _ in 0..600 {
            s.step(1.0 / 60.0, 0.0, 1.0, 0.0, 0.0);
        }
        assert!(s.line_blend.is_none());
    }

    #[test]
    fn aligning_torque_peaks_mid_grip_and_goes_light_at_the_limit() {
        // Linear near zero, peak at 40–60 % of the slide, ≤ 20 % of the peak at full slide.
        assert!((aligning(0.1) / 0.1 - aligning(0.05) / 0.05).abs() < 0.6, "near-linear start");
        let (mut best, mut at) = (0.0f32, 0.0f32);
        for k in 0..=150 {
            let s = k as f32 / 100.0;
            if aligning(s) > best {
                best = aligning(s);
                at = s;
            }
        }
        assert!((best - 1.0).abs() < 1e-3, "normalised peak {best}");
        assert!((0.4..=0.6).contains(&at), "peak at {at} of the slide");
        assert!(aligning(1.0) <= 0.2 * best, "at the limit: {}", aligning(1.0));
        assert!(aligning(1.4) <= 0.2 * best, "sliding: {}", aligning(1.4));
    }

    /// A G29 rim the driver has let go of: rim inertia + a little internal friction, driven by the
    /// force feedback. Returns the steer position after `secs` and the furthest it swung past centre.
    fn release_wheel(start: f32, kmh: f32, secs: f32) -> (f32, f32, f32) {
        // Returns (position after `secs`, furthest swing past centre, time to stay within 5 %).
        let (mut th, mut w) = (start, 0.0f32);
        let dt = 1.0f32 / 480.0;
        let (mut overshoot, mut settled) = (0.0f32, f32::NAN);
        let mut t = 0.0;
        while t < secs {
            let tq = steering_torque(th, w, kmh, 1160.0, 0.0);
            w += tq / STEER_J * dt;
            th += w * dt;
            t += dt;
            if th.signum() != start.signum() {
                overshoot = overshoot.max(th.abs());
            }
            if th.abs() > 0.05 * start.abs() {
                settled = f32::NAN;
            } else if settled.is_nan() {
                settled = t;
            }
        }
        (th, overshoot, settled)
    }

    #[test]
    fn released_wheel_returns_to_centre_after_a_slow_turn() {
        // ~90° of wheel (0.3 of full lock) let go: small swing past centre AND back within 5 %
        // in ≤ 1.5 s (not syrupy), at turning speed and at road speeds.
        for kmh in [15.0, 30.0, 80.0, 120.0, 180.0] {
            let (_, over, settled) = release_wheel(0.3, kmh, 3.0);
            assert!(over < 0.03, "{kmh} km/h: swings {over:.3} past centre");
            assert!(settled <= 1.5, "{kmh} km/h: settles in {settled:.2} s (want ≤ 1.5)");
        }
        // Parked: weaker, slower, but it still creeps back (kingpin).
        let (p1, _, _) = release_wheel(0.3, 0.0, 1.0);
        let (r1, _, _) = release_wheel(0.3, 15.0, 1.0);
        assert!(p1.abs() < 0.3 && p1.abs() > r1.abs(), "parked {p1} vs rolling {r1}");
    }

    #[test]
    fn heavier_cars_centre_harder() {
        assert!(steering_torque(0.3, 0.0, 20.0, 1500.0, 0.0) < steering_torque(0.3, 0.0, 20.0, 900.0, 0.0));
    }

    #[test]
    fn steering_right_pulls_the_wheel_left() {
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        for _ in 0..240 {
            s.step(1.0 / 60.0, 0.3, 1.0, 0.0, 0.0);
        }
        assert!(s.ffb_torque() < -0.1, "steer right → pull left: {}", s.ffb_torque());
        for _ in 0..30 {
            s.step(1.0 / 60.0, -0.3, 1.0, 0.0, 0.0);
        }
        assert!(s.ffb_torque() > 0.1, "steer left → pull right: {}", s.ffb_torque());
    }

    #[test]
    fn corner_shape_has_direction_and_size() {
        let mut s = Sim::new(64, 36);
        let n = s.corners.len() as u32;
        assert!(n > 0);
        for id in 1..=n {
            let k = sim_corner_shape(&mut s, id);
            assert!(k.abs() > 0.5, "corner {id} shape {k}");
            let c = &s.corners[id as usize - 1];
            assert_eq!(k.signum(), c.sign.signum());
        }
        assert_eq!(sim_corner_shape(&mut s, n + 1), 0.0);
    }

    #[test]
    fn track_closes_flat() {
        let t = build_track();
        assert!(t.len() > 1000);
        assert!(t.last().unwrap().y2.abs() < 1.0);
        assert_eq!(t[0].y1, 0.0);
        for w in t.windows(2) {
            assert!((w[0].y2 - w[1].y1).abs() < 1e-3);
        }
    }

    #[test]
    fn track_has_every_prop_kind() {
        let t = build_track();
        for k in [PropKind::Pine, PropKind::Palm, PropKind::Lamp, PropKind::Billboard, PropKind::Post] {
            assert!(t.iter().any(|s| s.props.iter().any(|p| p.off != 0.0 && p.kind == k)), "{k:?} missing");
        }
    }

    #[test]
    fn map_is_a_closed_loop_inside_the_unit_square() {
        let t = build_track();
        let m = build_map(&t);
        assert_eq!(m.len() % 3, 0);
        let pts: Vec<_> = m.chunks(3).collect();
        assert!(pts.len() > 300);
        assert!(m.iter().all(|v| (0.0..=1.0001).contains(v)));
        let (a, b) = (pts[0], pts[pts.len() - 1]);
        assert!((a[0] - b[0]).abs() < 0.01 && (a[1] - b[1]).abs() < 0.01, "gap {:?} {:?}", a, b);
        let xs = pts.iter().map(|p| p[0]);
        let spread = xs.clone().fold(f32::MIN, f32::max) - xs.fold(f32::MAX, f32::min);
        assert!(spread > 0.5, "map collapsed: spread {spread}");
    }

    #[test]
    fn set_track_swaps_the_lap_and_keeps_the_car_moving() {
        let mut s = arcade();
        s.speed = MAX_SPEED * 0.5;
        s.player_x = 0.3;
        let laps = s.laps;
        s.set_track(Some(TrackSpec { focus: track_gen::FOCUS_BRAKING, difficulty: 0.7, seed: 5 }));
        assert_eq!(s.speed, MAX_SPEED * 0.5);
        assert_eq!(s.player_x, 0.3);
        assert_eq!(s.laps, laps);
        assert_eq!(s.track_len, s.segs.len() as f32 * SEG_LEN);
        assert_eq!(s.line.p.len(), s.segs.len());
        assert!(s.traffic.is_empty(), "braking step has no traffic");
        s.reset();
        assert!(s.spec.is_some(), "reset keeps the dynamic lap");
        s.set_track(None);
        assert_eq!(s.segs.len(), build_track().len());
    }

    #[test]
    fn coach_ladder_laps_keep_arcade_grip_and_report_their_elements() {
        let mut s = arcade();
        s.set_track(Some(TrackSpec { focus: track_gen::FOCUS_LADDER, difficulty: 0.0, seed: 3 }));
        assert_eq!(s.grip(), GRIP_ARCADE * s.pal().grip, "coach laps feel like Arcade");
        assert!(s.traffic.is_empty(), "level 0 has the road to itself");
        assert_eq!(sim_track_elements(&mut s), 1);
        s.set_track(Some(TrackSpec { focus: track_gen::FOCUS_LADDER, difficulty: 1.0, seed: 4 }));
        assert!(!s.traffic.is_empty(), "top level brings traffic");
        assert_eq!(sim_track_elements(&mut s), (1 << track_gen::LADDER.len()) - 1);
        s.set_traffic(false);
        assert_eq!(sim_track_elements(&mut s) & (1 << track_gen::EL_TRAFFIC), 0);
        s.set_track(Some(TrackSpec { focus: track_gen::FOCUS_BRAKING, difficulty: 0.5, seed: 4 }));
        assert_eq!(s.grip(), GRIP_REAL * s.pal().grip, "old skill drills keep real grip");
        assert_eq!(sim_track_elements(&mut s), 0);
        assert_eq!(sim_ladder_unlock(0), 0.0);
        assert_eq!(sim_ladder_unlock(99), -1.0);
    }

    #[test]
    fn lap_stats_measure_offroad_and_line_deviation() {
        let drive = |offset: f32| {
            let mut s = arcade();
            s.set_track(Some(TrackSpec { focus: track_gen::FOCUS_SMOOTH, difficulty: 0.0, seed: 2 }));
            s.speed = MAX_SPEED * 0.4;
            s.started = true;
            let laps = s.laps;
            let n = s.segs.len();
            let mut t = 0.0;
            while s.laps == laps && t < 200.0 {
                let i = (((s.position + s.player_z) / SEG_LEN) as usize) % n;
                s.player_x = s.line.x[i] + offset;
                s.step(1.0 / 60.0, 0.0, 0.4, 0.0, 0.0);
                t += 1.0 / 60.0;
            }
            s.last_stats.to_array()
        };
        let clean = drive(0.0);
        let wide = drive(1.4);
        assert!(clean[2] < 0.5, "clean lap off-road {}", clean[2]);
        assert!(wide[2] > clean[2] + 5.0, "wide lap off-road {}", wide[2]);
        assert!(wide[5] > clean[5] + 1.0, "line deviation {} vs {}", wide[5], clean[5]);
        assert!(clean[0] > 10.0 && clean[1] > 10.0);
    }

    #[test]
    fn steering_builds_up_and_sawing_gets_you_nowhere() {
        let lateral = |saw: bool| {
            let mut s = Sim::new(64, 36);
            s.set_mode(MODE_ARCADE);
            s.traffic.clear();
            s.speed = MAX_SPEED * 0.5;
            let x0 = s.player_x;
            for k in 0..30 {
                let steer = if saw && (k / 3) % 2 == 1 { -1.0 } else { 1.0 };
                s.step(DT, steer, 0.5, 0.0, 0.0);
            }
            s.player_x - x0
        };
        let smooth = lateral(false);
        assert!(smooth > 0.2, "smooth input moved {smooth}");
        assert!(lateral(true).abs() < smooth * 0.4, "sawing should mostly cancel out");
        // The response is not instant: after one frame the car has barely moved.
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        s.speed = MAX_SPEED * 0.5;
        s.step(DT, 1.0, 0.5, 0.0, 0.0);
        assert!(s.player_x.abs() < 0.01);
    }

    #[test]
    fn traffic_slows_for_tight_corners() {
        let mut s = arcade();
        let hair = s.segs.iter().position(|g| g.curve.abs() > 5.5).unwrap();
        s.traffic = vec![Traffic { z: (hair as f32 - 60.0) * SEG_LEN, lane: 0.66, speed: MAX_SPEED * 0.6, color: WHITE }];
        let mut min_v = f32::MAX;
        for _ in 0..600 {
            s.step(DT, 0.0, 0.0, 1.0, 0.0);
            min_v = min_v.min(s.traffic_v[0]);
        }
        let ideal = s.line.p[hair] * MAX_SPEED;
        assert!(min_v < MAX_SPEED * 0.6 * 0.95, "never slowed: {min_v}");
        assert!(min_v <= ideal * 0.85, "took the hairpin at {:.0} km/h, ideal {:.0}", min_v / MAX_SPEED * 240.0, ideal / MAX_SPEED * 240.0);
    }







    #[test]
    fn lap_vector_is_128_in_range_and_on_line_beats_off_line() {
        let drive = |offset: f32| {
            let mut s = arcade();
            s.set_track(Some(TrackSpec { focus: track_gen::FOCUS_SMOOTH, difficulty: 0.0, seed: 2 }));
            s.speed = MAX_SPEED * 0.4;
            s.started = true;
            let n = s.segs.len();
            let mut t = 0.0;
            while s.laps < 1 && t < 200.0 {
                let i = (((s.position + s.player_z) / SEG_LEN) as usize) % n;
                s.player_x = s.line.x[i] + offset;
                s.step(DT, 0.0, 0.4, 0.0, 0.0);
                t += DT;
            }
            assert_eq!(s.laps, 1, "lap did not finish");
            (s.last_vec, s.line_vector())
        };
        let (on, line) = drive(0.0);
        let (off, _) = drive(0.5);
        assert_eq!(on.len(), LAPVEC_N);
        assert_eq!(LAPVEC_N, 128);
        for v in on.iter().chain(off.iter()).chain(line.iter()) {
            assert!(v.is_finite() && (0.0..=1.5).contains(v), "out of range {v}");
        }
        assert!(on[..VEC_BINS].iter().all(|&p| p > 0.05), "speed bins not all sampled");
        let (d_on, d_off) = (vec_dist(&on, &line), vec_dist(&off, &line));
        assert!(d_on + 0.5 < d_off, "on-line {d_on} vs off-line {d_off}");
        // Lateral half alone: on-line is almost exact.
        assert!(vec_dist(&on[VEC_BINS..], &line[VEC_BINS..]) < 0.3);
    }

    #[test]
    fn line_vector_matches_line_samples() {
        let s = arcade();
        let v = s.line_vector();
        let n = s.segs.len();
        assert_eq!(v[3], s.line.p[3 * n / VEC_BINS]);
        assert!((v[VEC_BINS + 3] - (s.line.x[3 * n / VEC_BINS] + 1.0) / 2.0).abs() < 1e-6);
    }

    fn arcade() -> Sim {
        let mut s = Sim::new(160, 90);
        s.set_mode(MODE_ARCADE);
        s
    }

    #[test]
    fn arcade_goes_with_gas_only_and_never_stalls() {
        let mut s = arcade();
        // Sports-car pace: about 4.5 s to 100 km/h, well past 150 km/h by 10 s.
        let mut t100 = None;
        for i in 0..600 {
            s.player_x = 0.0;
            s.traffic.clear();
            s.step(DT, 0.0, 1.0, 0.0, 0.0);
            if t100.is_none() && s.speed_kmh() >= 100.0 {
                t100 = Some(i as f32 * DT);
            }
        }
        let t100 = t100.expect("never reached 100 km/h");
        assert!((3.5..6.0).contains(&t100), "0-100 in {t100:.1} s");
        assert!(s.car.engine_on);
        assert!(s.speed_kmh() > 150.0, "kmh {}", s.speed_kmh());
        assert!(s.car.gear >= 4, "gear {}", s.car.gear);
        for _ in 0..360 {
            s.step(DT, 0.0, 0.0, 1.0, 0.0);
        }
        assert_eq!(s.speed, 0.0);
        assert!(s.car.engine_on);
    }

    #[test]
    fn arcade_rpm_climbs_within_each_gear() {
        let mut s = arcade();
        s.traffic.clear();
        let mut last = (0, 0.0);
        let mut climbs = 0;
        for _ in 0..200 {
            s.player_x = 0.0;
            s.step(DT, 0.0, 1.0, 0.0, 0.0);
            let now = (s.car.gear, s.car.rpm());
            if now.0 == last.0 && now.1 > last.1 {
                climbs += 1;
            }
            last = now;
        }
        assert!(climbs > 150);
    }

    #[test]
    fn passing_traffic_counts_overtakes() {
        let mut s = arcade();
        s.traffic = vec![Traffic { z: s.player_z + SEG_LEN * 2.0, lane: 0.66, speed: 0.0, color: WHITE }];
        s.speed = MAX_SPEED * 0.6;
        for _ in 0..120 {
            s.player_x = 0.0;
            s.step(DT, 0.0, 1.0, 0.0, 0.0);
        }
        assert_eq!(s.overtakes, 1);
    }

    #[test]
    fn hitting_traffic_slows_and_flags_a_crash() {
        let mut s = arcade();
        s.traffic = vec![Traffic { z: s.player_z + SEG_LEN * 2.0, lane: 0.0, speed: MAX_SPEED * 0.2, color: WHITE }];
        s.speed = MAX_SPEED * 0.8;
        let mut crashed = false;
        for _ in 0..60 {
            s.step(DT, 0.0, 1.0, 0.0, 0.0);
            crashed |= s.car.take_events() & EV_CRASH != 0;
        }
        assert!(crashed);
        assert!(s.speed < MAX_SPEED * 0.6);
    }


    #[test]
    fn renders_opaque_frame_everywhere_on_track_in_both_modes() {
        for mode in [MODE_TRAINER, MODE_ARCADE] {
            let mut s = Sim::new(320, 180);
            s.set_mode(mode);
            s.speed = MAX_SPEED * 0.9;
            s.brake = 1.0;
            s.throttle = 1.0;
            s.show_line = true;
            let step = s.track_len / 60.0;
            for i in 0..60 {
                s.position = i as f32 * step;
                s.player_x = ((i % 5) as f32 - 2.0) * 0.6;
                s.render();
                assert!(s.fb.chunks(4).all(|p| p[3] == 255));
            }
        }
    }

    #[test]
    fn barriers_keep_the_car_on_the_track_and_slow_it() {
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        s.set_traffic(false);
        s.barriers = true;
        for _ in 0..600 {
            s.step(1.0 / 60.0, 1.0, 1.0, 0.0, 0.0); // full gas, hard right
            assert!(s.player_x.abs() <= WALL_LIMIT + 1e-4, "x {}", s.player_x);
        }
        assert!(s.wall_touch, "should be against the wall");
        s.barriers = false;
        for _ in 0..600 {
            s.step(1.0 / 60.0, 1.0, 1.0, 0.0, 0.0);
        }
        assert!(s.player_x.abs() > 1.5, "without walls the car runs wide: {}", s.player_x);
    }

    #[test]
    fn traffic_off_clears_cars_and_survives_reset_and_new_laps() {
        let mut s = Sim::new(64, 36);
        s.set_mode(MODE_ARCADE);
        assert_eq!(s.traffic.len(), TRAFFIC_N);
        s.set_traffic(false);
        assert!(s.traffic.is_empty());
        s.reset();
        assert!(s.traffic.is_empty() && !s.traffic_on);
        s.set_track(None);
        assert!(s.traffic.is_empty());
        s.set_traffic(true);
        assert_eq!(s.traffic.len(), TRAFFIC_N);
    }

}
