# 🏎️ Driving Sim Buddy · Arcade

**A browser racing game with real circuits, traffic to pass, and a ghost of your best lap to beat.**

The car physics is written in Rust and compiled to WebAssembly. The page is plain HTML and JavaScript, with a three.js 3D view. There is no server: settings, best laps and ghosts stay in your browser.

**▶ [Play it in your browser](https://deondon.github.io/drivingsimbuddy/)** · no install, keyboard is enough (↑ gas · ↓ brake · ← → steer).

![Driving on the classic lap](docs/screenshots/02-driving.png)

## ▶ Play in 1 minute

1. Open **https://deondon.github.io/drivingsimbuddy/**, or build it yourself and serve `dist/` with any static web server:
   ```bash
   ./build.sh
   python3 -m http.server -d dist 8000   # then open http://localhost:8000
   ```
2. Pick a track with **🏁 Track** under the game. The default is the 🌅 Classic lap.
3. Press **▶ Drive**, or just press the gas.
4. Drive one full lap. The lap time starts when you cross the line.
5. Read the 🏁 lap card, then drive again and beat your 🏆 best lap.

| | |
|---|---|
| ![Start screen](docs/screenshots/01-start.png) | ![Track chooser](docs/screenshots/05-tracks.png) |
| ▶ **Start:** press Drive or the gas | 🏁 **Tracks:** real circuits, easiest first |

## 🎮 Controls

The page finds your input by itself. Keyboard, gamepad and wheel all work at the same time.

| Input | Steer | Gas | Brake |
|---|---|---|---|
| ⌨️ Keyboard | ← → or A D | ↑ or W | ↓ or S |
| 🎮 Gamepad | left stick | RT | LT |
| 🛞 Wheel (Logitech G29 / G923 preset) | wheel | right pedal | middle pedal |

Other pedals or a different wheel: press **🎮 Fix controls** and do the three steps (press the gas, press the brake, turn left). **↺ Preset** forgets your fix.

| Key | Does |
|---|---|
| G | 👻 Ghost of your best lap on / off |
| L | 🏁 Racing line on / off |
| V | 🎥 Camera: chase → close → cockpit |
| K | 🌦️ Weather and light |
| M | 🔊 Sound on / off |
| Enter or Space | ▶ Drive (before the start) |

**🔁 Reset** puts the car back on the start line. **⛶ Full** goes full screen.

## 🏁 How to drive fast

- 🛑 **Brake before the corner, not in it.** The roadside boards count down to the braking point.
- ↪️ **Turn in late and use the whole road.** Start wide, touch the inside at the apex, run wide on the exit. Press L to see the line.
- 🟢 **Gas early on the exit**, once the wheel is straight again.
- 🚗 **Pass traffic on the outside of a corner, or on a straight.** A bump slows you down.
- 🟥 **Stay on the road.** The kerbs are fine. The grass is slow.
- 👻 **Race your ghost.** It replays your best lap on this track. Green time = you are ahead, red = behind.

## 📊 What the screen shows

- **Big number:** your speed in km/h.
- **⏱:** the time of this lap. **🏆:** your best lap on this track.
- **🏁 Lap card** after each lap: the time, its rank among your laps, and the gap to your best and your last lap.
- Settings, best laps and the ghost stay in this browser (`localStorage`). Nothing is sent anywhere.

| | |
|---|---|
| ![Real circuit](docs/screenshots/06-real-track.png) | ![Settings](docs/screenshots/03-settings.png) |
| 🏁 **Real circuits** from OpenStreetMap | ⚙️ **Settings:** sound, camera, 3D or classic |

![Classic pixel view](docs/screenshots/04-classic.png)

🕹️ **No 3D on your computer?** ⚙️ → 🖥️ switches to the classic pixel view. It runs everywhere.

## What is in it

- 🕹️ Arcade physics with automatic gears, traffic and overtakes.
- 🏁 Real circuits from OpenStreetMap (CTMP, Calabogie, Brands Hatch Indy, Lime Rock, …) and the classic lap.
- 🏁 Racing line and 🛑 braking boards before every corner.
- 👻 A ghost of your best lap and a lap card after every lap.
- 🎨 A 3D view (WebGPU, falls back to WebGL2) or the classic pixel view.
- 🔊 A synthesised engine sound.

## How it fits together

```mermaid
flowchart LR
  IN["⌨️ 🎮 🛞 input<br/>(Gamepad API)"] --> JS["web/*.js<br/>input · HUD · sound"]
  JS -- "sim_step(inputs)" --> WASM["sim-arcade.wasm<br/>Rust physics + classic renderer"]
  WASM -- "frame + telemetry" --> JS
  WASM -- "world + poses" --> R3D["render3d.js<br/>three.js"]
  JS --> LS[("localStorage<br/>settings · bests · ghost")]
```

| Folder | What |
|---|---|
| `sim/` | Rust crate: Arcade physics, tracks, racing line, corners, cues, renderer (no dependencies) |
| `web/` | The page: `index.html`, `arcade.js` (screen + settings), `drive.js` (game loop), `render3d.js` (3D) |
| `data/tracks/` | Circuit geometry (OpenStreetMap) and elevation (SRTM), read at build time |
| `js_test/` | Node tests for the page scripts; `js_test/e2e` drives the built page in headless Chromium |

## Build and test

Needs Rust (with the `wasm32-unknown-unknown` target) and Node 22.

```bash
rustup target add wasm32-unknown-unknown
./build.sh            # Rust tests, wasm build → dist/, JS tests
DS_E2E=1 ./build.sh   # also the browser tests (needs bun; installs Playwright's Chromium)
```

`dist/` is a complete static site. GitHub Pages can serve it as it is.

The screenshots in this README are made from the built page, fresh for every release:

```bash
cd js_test/e2e && bun install && bun screenshots.ts ../../dist ../../docs/screenshots
```

## Licence

MIT, see `LICENSE`. Third-party parts (three.js, OpenStreetMap data, SRTM elevation) keep their own licences, see `THIRD_PARTY_NOTICES.md`.
