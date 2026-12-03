# 🏁 Real track data (ADR-0016)

## Licence
- **Geometry:** © OpenStreetMap contributors, available under the Open Database License (ODbL 1.0).
  https://www.openstreetmap.org/copyright. The files `raw/*.json` and `<id>.csv` are extracts of
  the OpenStreetMap database; a derived database made from them must stay under ODbL with this
  attribution. The sim shows the attribution in the 🏁 track list.
- **Elevation:** NASA SRTM 1 arc-second (SRTMGL1, public domain), read through the OpenTopoData
  API (`https://api.opentopodata.org/v1/srtm30m`). SRTM is a surface model with ±several metres
  of noise and it sees trees, so the sim smooths it over ~45 m.
- No game track files were used.

## How the files were made (2026-11-24)
1. `query.overpassql` (raceways round six circuits) and `query_toronto.overpassql` (the streets of
   Exhibition Place, Toronto) were sent to `https://overpass-api.de/api/interpreter` with a
   generic client name. Results: `raw/overpass.json` (OSM base 2026-11-24T02:18:51Z) and
   `raw/overpass_toronto.json`.
2. a small converter script (not included) picks each circuit out of the raceway network
   (named list of ways, pits / karts / dirt skipped), orders it in the driving direction, rotates
   it to start on the start line (or 30% into the longest straight), and writes:
   - `<id>.csv`: `lat,lon,name[,w_m]` (name = the OSM way's name from that point on, used for corner
     names; `w_m` = the way's `width` tag in metres when some way has one, ADR-0040)
   - `<id>.ele.csv`: `s_m,ele_m` every ~20 m along the lap.
3. The sim reads these files at build time (`include_str!` in `sim/src/real_tracks.rs`).

## Tracks
| id | Circuit | OSM ways | Official length / turns | Our length / corners | Label |
|---|---|---|---|---|---|
| `ctmp_ddt` | CTMP Driver Development Track, Bowmanville ON | 77852104 | 2.88 km / 20 | 2.85 km / 19 | ✅ |
| `toronto_street` | Exhibition Place street circuit (Honda Indy Toronto), Toronto ON | streets: Princes' Blvd, Lake Shore Blvd W, Ontario Dr, Prince Edward Island Cres | 2.874 km / 11 | 2.54 km / 21 | ⚠️ approximate |
| `shannonville_nelson` | Shannonville Nelson, ON | 404430658/660/662 | 1.80 km / 7 | 1.76 km / 10 | ⚠️ approximate |
| `brands_indy` | Brands Hatch Indy, Kent UK | 12 named ways (Paddock Hill … Clark Curve) | 1.944 km / 7 | 1.93 km / 7 | ✅ |
| `lime_rock` | Lime Rock Park classic, CT USA | 13 ways (Big Bend … Diving Turn) | 2.414 km / 7 | 2.37 km / 7 | ✅ |
| `tmp_cayuga` | Toronto Motorsports Park, Cayuga ON | 440159416 | 3.0 km / 14 | 2.36 km / 12 | ⚠️ approximate |
| `shannonville_pro` | Shannonville outer loop, ON | 404430658 | 2.47 km / 9 (Pro) | 2.39 km / 10 | ⚠️ approximate |
| `ctmp_gp` | CTMP Grand Prix, Bowmanville ON | 9 ways (Moss Corner, Esses, Whites, Clayton, Quebec …) | 3.957 km / 10 (+5a/5b = 11) | 3.95 km / 12 | ✅ |
| `calabogie` | Calabogie Motorsports Park, ON | 279357480 | 5.05 km / 20 | 4.99 km / 18 | ⚠️ approximate |

Official sources: see the comment at the top of `sim/tests/real_tracks.rs`.

## Gaps
- The **Toronto street circuit** is not mapped as a raceway. The loop follows the public streets
  through waypoints chosen from published descriptions (Turn 1 at Princes' Gates, the Lake Shore
  main straight, Turn 3 braking zone on Lake Shore, esses back onto Princes' Blvd). It is 12% short
  and has more corners than the official map: it is labelled approximate.
- **Shannonville**: the OSM raceway network there does not give clean Nelson / Pro layouts (one
  link meets the loop at a 136° kink). We use the cleanest loops and label them approximate.
- **Toronto Motorsports Park**: OSM has a 2.36 km loop; the published course is 3 km.
- **Elevation** is SRTM (30 m cells, tree-top noise): hills are there, but small dips and crests are
  smoothed away.
- 📏 **Road width (ADR-0040).** No OSM way here carries a `width=*` tag (checked in `raw/*.json`
  on 2026-12-02), so each track uses one published full width, or the sim's 12.2 m where none is
  published. Never a guess per corner. A `width` tag, or a 4th csv column `w_m`, wins when present.

  | id | Width | Source |
  |---|---|---|
  | `ctmp_gp` | 12 m | "repaved and widened to 12 metres (40 feet)", https://canadiantiremotorsportpark.com/pages/history |
  | `calabogie` | 12.19 m | "Track Width: 40 feet wide throughout", https://calabogiemotorsports.com/our-story/ |
  | all others | 12.2 m (sim default) | no published figure found (Lime Rock: "widely variable", none given) |

  Kerbs: no source has them, so the sim puts a 1 m kerb on the inside of every corner (apex ± 25 m)
  and on the outside at the exit (exit ± 30 m). 🧳 Local AC tracks write the measured width
  (`side_left + side_right` from `fast_lane.ai`) per point as `w_m`.
