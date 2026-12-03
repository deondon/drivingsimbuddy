//! Build script: the track list in `real_tracks.rs` includes `$OUT_DIR/local_tracks.rs`.
//! The public build has no extra tracks, so the list is empty.
use std::{env, fs, path::Path};

fn main() {
    let out = Path::new(&env::var("OUT_DIR").unwrap()).join("local_tracks.rs");
    fs::write(out, "track_list!();\n").unwrap();
}
