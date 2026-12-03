# Third-party notices

The code in this repository is MIT-licensed (see `LICENSE`). These parts come from other people and keep their own licences.

| Part | Path | Source | Licence |
|---|---|---|---|
| three.js 0.187.0 | `web/vendor/three/` | https://threejs.org (npm `three`) | MIT (copy in that folder). `addons/BloomNode.js` has its two import paths changed to relative files. |
| Circuit geometry | `data/tracks/*.csv` | © OpenStreetMap contributors, https://www.openstreetmap.org/copyright | Open Database License (ODbL 1.0) |
| Circuit elevation | `data/tracks/*.ele.csv` | NASA SRTM 1 arc-second (SRTMGL1), via OpenTopoData | Public domain |
| Playwright (test-only dev dependency, not shipped) | `js_test/e2e/package.json` | https://playwright.dev (npm `playwright`) | Apache-2.0. Downloads its own Chromium build for the browser tests. |

## OpenStreetMap (ODbL)

The track files are extracts of the OpenStreetMap database. If you publish a database made from them, it must stay under the ODbL with the attribution "© OpenStreetMap contributors". The game shows this attribution in the 🏁 track list. Details and the method used: `data/tracks/SOURCE.md`.

## Names and trademarks

Circuit and hardware names (CTMP, Brands Hatch, Lime Rock, Calabogie, Shannonville, Logitech G29 / G923) are used only to describe what the data or the input preset represents. This project is not affiliated with or endorsed by their owners.
