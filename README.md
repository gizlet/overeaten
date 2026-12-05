# Overeaten · 自助大胃王

A 3D all-you-can-eat game for [Gizlet OS](https://github.com/gizlet/os) handhelds such as the R36S, written in Rust with raylib: you don't cook, you eat. Pick a hero, pay admission at the door, then finish the room's task before closing. The more you eat, the higher you score, but stay too long past the red line and you end in hospital.

![Carousel Sushi, room 2](docs/screenshots/dining.png)

Version 0.2 opens **Carousel Sushi · 转转寿司** with eight rooms, each with its own floor, obstacles and machinery and its own kind of task: a colonnade of pillars, twin belts joined by a narrow bridge, a raised tatami floor with an upper belt, sliding doors and golden plates, a dark room lit by lanterns, a tilting ferry deck and a grand slam of everything. Six heroes eat differently, a sushi chef works inside every belt, and 39 cards in four books (rooms, heroes, sushi and secrets) come in four rarities, the holographic ones with a moving rainbow sheen. [DESIGN.md](DESIGN.md) describes the whole game.

| Title | Heroes | The ticket |
| --- | --- | --- |
| ![Title](docs/screenshots/title.png) | ![Heroes](docs/screenshots/heroes.png) | ![Ticket](docs/screenshots/levels.png) |
| **Lantern Night** | **The bill** | **The album** |
| ![Lantern Night](docs/screenshots/night.png) | ![Bill](docs/screenshots/result.png) | ![Album](docs/screenshots/card.png) |

## Getting the code

Open the cartridge in the Store and choose **Play online**: the gizlet.io player runs the release's web package. It reads the keyboard, controllers and its on-screen buttons with your mapping from [gizlet.io/controllers](https://gizlet.io/controllers), and keeps your progress. Choose **Key labels** to see the keys on each control. [Play Overeaten](https://gizlet.io/play/github.com/gizlet/overeaten) · [Desktop downloads](https://github.com/gizlet/overeaten/releases/latest) · [Gizlet Store](https://gizlet.io/github.com/gizlet/overeaten)

In the browser the default keys are the same as on the desktop, below. Escape, Tab and the modifier keys stay with the browser.

The universal Mac disk image contains an app for Apple Silicon and Intel. Drag it to Applications. On Windows x64, run the installer and open Overeaten from the Start menu. The sample CI builds an ad-hoc-signed Mac app and an unsigned Windows installer. macOS Gatekeeper and Windows SmartScreen can flag these downloads. The Mac packager accepts `MAC_SIGN_IDENTITY` and `MAC_NOTARY_PROFILE` for a notarized release.

The cross-platform sample follows [gizlet-dev's distribution guide](https://github.com/gizlet/skill/blob/main/skills/gizlet-dev/references/distribution.md). For the browser build, activate Emscripten 7.0.1, install the Rust `wasm32-unknown-emscripten` target and run `./scripts/dev.sh web`; `./scripts/dev.sh package wasm32-unknown-emscripten` packs it as the web package. The page reads its controls and keeps its saves through gizlet-input, which it loads from `/sdk/input/1.js` on the host serving it ([gizlet/device-input](https://github.com/gizlet/device-input)). Run `npm ci --prefix web`, `web/node_modules/.bin/playwright install chromium` and `./scripts/dev.sh test-web`: it plays the page on its own and inside a sandboxed frame on another origin, as the gizlet.io player shows it.

Models, textures, sounds and the font are stored with [Git LFS](https://git-lfs.com) (`.gitattributes`). Install it before cloning, or fetch them afterwards:

```sh
git lfs install
git clone https://github.com/gizlet/overeaten.git
git lfs pull    # only if the clone was made without Git LFS
```

Without them the build fails on the font and the game cannot load its models.

## Play on a Mac

### Hosted input pilot

Run `rustup target add wasm32-unknown-unknown` and `./scripts/dev.sh test-hosted` with Node installed to build and exercise `dist/hosted/overeaten.wasm`. Open that file with the Gizlet hosted game pilot. It plays the first sushi room with the original meal and movement rules and a small top-down renderer. Press logical A to enter or take a plate, move with the D-pad or left stick, and press B to return to the title plate. Start settles the bill when the goal is complete. The pilot has no progress saves. The guest has zero imports and receives only logical Gizlet controls and frame time.

### Native game

Requirements: [rustup](https://rustup.rs), CMake (raylib-sys builds raylib for the desktop) and Git LFS.

```sh
cargo run --release
```

The macOS and Windows Store builds use the current Gizlet profile’s bindings from **Settings → Controllers**. Reopen the game after editing them. Standalone launches use the default controls below.

| Default keys | Button | |
| --- | --- | --- |
| Arrows or WASD | D-pad | Walk, choose |
| Space, Enter or K | A | Take a plate, confirm |
| Backspace or J | B | Back |
| I | X | The album |
| U | Y | Show or hide the stats panel |
| Q / E | L1 / R1 | Turn the album's books |
| P | Start | Pause; settle the bill once the task is done |
| O | Select | 中文/English |

Gamepads work too. The window opens at the largest 4:3 size that fits the screen and can be resized; the picture is the device's 640×480 canvas, scaled, with the 3D scene drawn at the window's full resolution.

The stats panel (Y) shows the frame rate with a frame-time graph, CPU load of the machine and of the game, free and used memory, draw calls and triangles, the SoC temperature and clock on the handheld, and during a meal the numbers in play: the room and hero, stomach and digestion, the red-line countdown, the belt, the score and its multiplier, the deck's lean and the darkness.

| Variable | Effect |
| --- | --- |
| `GIZLET_SAVE_DIR` | Where progress is saved; `./save` by default |
| `GIZLET_LANG=en` | Start in English (Simplified Chinese otherwise; Select switches and remembers) |
| `GIZLET_INPUT_CONFIG` | The current desktop profile’s keyboard and controller bindings and stick dead zones |
| `GIZLET_SWAP_AB=1` | Swap A and B on controllers when `GIZLET_INPUT_CONFIG` gives no mapping |
| `OVEREATEN_WINDOW=640x480` | Window size |
| `OVEREATEN_UNLOCK=1` | Every room and hero open |
| `OVEREATEN_STATS=1` | Start with the stats panel shown (Y toggles it) |
| `OVEREATEN_THREADS=N` | Character skinning workers (3 by default, 1 for serial) |
| `OVEREATEN_BENCH=skin` | Compare serial and parallel character skinning, then exit |
| `OVEREATEN_AUTOPILOT=1` | The visitor plays by itself |
| `OVEREATEN_PLAY=1..8` | Start that room at once (with `OVEREATEN_HERO`) |
| `OVEREATEN_SECONDS=N` | Quit after N seconds, for scripted runs |
| `OVEREATEN_PROFILE=1\|2` | Every 3 s print the frame time, worst frame, main-thread CPU time, draws, triangles and render-batch flushes; `1` also times each stage, waiting for the GPU at each |
| `OVEREATEN_PROFILE_FILE=PATH` | Also append the profile lines to PATH |
| `OVEREATEN_BATCH=N` | Vertex buffers in raylib's render batch (48); use 251 while profiling so the flush count does not wrap |
| `OVEREATEN_SKIP=a,b` | Leave parts out to price them: `3d`, `room`, `outside`, `shadows`, `plates`, `outline`, `chef`, `lights`, `hud`, `stats` |
| `OVEREATEN_MUTE=1` | No sound |

On the handheld the Launcher passes no environment, so the game also reads `OVEREATEN_*` lines from `dev.env` in its save folder. `scripts/device-profile.sh HOST` installs the newest package from `dist/`, plays room 1 with the autopilot as it is and once without each part, and prints each run's profile.

```sh
cargo test    # belts, doors, paths, tasks, eating, combos, hospital, heroes, saves; the autopilot clears all eight rooms
```

### Screenshots

`OVEREATEN_CAPTURE` renders one frame to a PNG and exits. Scenes are `title`, `heroes`, `levels`, `dining`, `danger`, `pause`, `result`, `album`, `card` and `icon`; `OVEREATEN_LEVEL` (1–8) and `OVEREATEN_HERO` (1–6) choose the room and hero, `OVEREATEN_AT` the seconds into the meal (played by the autopilot), and `OVEREATEN_BOOK` and `OVEREATEN_CARD` the album page and card.

```sh
OVEREATEN_CAPTURE=$PWD/shots/night.png OVEREATEN_SCENE=dining OVEREATEN_LEVEL=6 OVEREATEN_AT=30 \
  OVEREATEN_UNLOCK=1 OVEREATEN_WINDOW=640x480 GIZLET_SAVE_DIR=/tmp/overeaten-shot ./target/release/overeaten
```

## Models and textures

Every model and texture from outside is CC0 (public domain) and listed with its author and source in [assets/licenses/CREDITS.md](assets/licenses/CREDITS.md):

| What | From |
| --- | --- |
| The kitchen, counters, stools, pillars, plates, jars, crates | [KayKit Restaurant Bits](https://github.com/KayKit-Game-Assets/KayKit-Restaurant-Bits-1.0) by Kay Lousberg |
| Cushions, low tables, plants, lamps, pictures | [KayKit Furniture Bits](https://github.com/KayKit-Game-Assets/KayKit-Furniture-Bits-1.0) |
| Lanterns | [KayKit Halloween Bits](https://github.com/KayKit-Game-Assets/KayKit-Halloween-Bits-1.0) |
| All six visitors and the chef | [KayKit Adventurers](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0) and [Skeletons](https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Skeletons-1.0) |
| The soy dish | Kenney, from [Poly Pizza](https://poly.pizza/m/t3mJ20Q4YH) |
| Wood floor, tatami, deck planks, plaster, counter wood | [ambientCG](https://ambientcg.com) |

`scripts/assets.py fetch` downloads the sources, pinned to KayKit commits, Poly Pizza files and ambientCG releases, and checks them against `scripts/assets.lock.json`; `scripts/assets.py bake` writes what the game loads: `assets/models/props.mesh` (every static model flattened into textured parts, see `src/mesh.rs`), `assets/heroes/*.glb` (the KayKit characters, and the chef made from the Barbarian, with only the 14 animations the game plays), `assets/textures/` (atlases and tiling materials at 512 px, with `sips` on macOS) and the licenses. The baked files are committed, so building does not need the script. The belt, the counters, the walls, the doors, the bridge and the deck are built in code from the floor plans.

The seven sushi are made in code too (`src/sushi.rs`): smooth meshes for the rice, the draped slices, the nori band and boat, the uni lobes and the sashimi on shiso, painted from a 512 px atlas drawn at start-up (rice grains, salmon fat lines, tuna grain, octopus skin and suckers, prawn stripes and tail, tamago layers, nori, uni, shiso, wasabi and daikon). Each piece is one mesh on one texture, so a plate costs one draw for the plate and one for the sushi. Plates on the belts are drawn at 58 cm, larger than life, so the sushi can be told apart across the room on a 640×480 screen.

## Run on Gizlet OS

On the device the game links Gizlet runtime 1's `libraylib.so.600` (DRM, OpenGL ES 3) and reads the handheld's controls from evdev. `scripts/package.sh` builds the application and writes its `.gzl` package.

The game uses `GizletSans-Bold.ttf` from `GIZLET_FONT_DIR` when available. Older Runtime images and desktop builds use the bundled Noto Sans SC Bold font.

The pause menu's entries, its selection and the FN hint are drawn by [rayui v0.1.1](https://github.com/gizlet/rayui/releases/tag/v0.1.1)'s painter on the same 640×480 canvas. When `GIZLET_FONT_DIR` holds the Runtime's `GizletSans-Regular.ttf` and `GizletSans-Bold.ttf` pair, rayui measures and draws their text in Gizlet Sans Bold. Without the pair rayui would switch to its own bundled faces, so the menu text keeps the game's atlas and Noto Sans SC Bold, as in the rest of the game; the selection is drawn by rayui either way. To preview the rayui text on a desktop, set `GIZLET_FONT_DIR` to a folder with the pair and capture the `pause` scene or press Start during a meal.

Install Python 3.11 or newer, [zig](https://ziglang.org), and the Rust `aarch64-unknown-linux-gnu` target. Build runtime 1's `libraylib.so` in [gizlet/os](https://github.com/gizlet/os) with `bazel build --config=r36s //runtime:raylib`.

```sh
GIZLET_RAYLIB_LIB=/path/to/folder/with/libraylib.so scripts/package.sh
scp dist/io.gizlet.overeaten-0.2.6-aarch64-unknown-linux-gnu-lite.gzl root@DEVICE:/tmp/
ssh root@DEVICE gizlet install /tmp/io.gizlet.overeaten-0.2.6-aarch64-unknown-linux-gnu-lite.gzl
```

Press FN to quit. On the handheld, the 3D scene renders once at 480×360 and scales up while the HUD keeps its native resolution. The room geometry is batched by texture, point lights are evaluated per vertex, and lantern halos share a batch. Rayon workers calculate character poses and skinning in parallel, then the main thread uploads them to alternating GPU buffers. Text atlases rasterize only the new glyphs a screen or banner needs at each size. Press Y to see frame times and geometry counts.

## Release

Keep `version` in `gizlet.toml` at the next stable version. Every push to `main`
creates a GitHub pre-release tagged `v<version>-dev.<run number>` for the Store's
dev channel. To publish a stable release, tag a commit on `main` with `v<version>`,
then raise the patch version for the next development cycle. Both channels include
all five `.gzl` packages and the standalone macOS and Windows installers. PR builds
test the same packages and installers without publishing.

Run **Play the published desktop release** to check the latest stable release, or
give it the current dev tag to test that channel's installers and Store packages.

## Layout

| Path | Holds |
| --- | --- |
| `gizlet.toml` | Store metadata and package declaration |
| `src/main.rs` | The window, the frame loop and captures |
| `src/app.rs` | Screens, input handling, meal events into effects, the bill and saving |
| `src/game.rs` | A meal's rules: belts, plates, the visitor, the stomach, the clock, scoring, goals, cards earned and the autopilot |
| `src/level.rs` | The eight floor plans: belts, counters, obstacles, platforms, doors, lamps, the tilting deck; collisions and path finding |
| `src/tasks.rs` | The ten kinds of task and side goal, and how each is judged |
| `src/rules.rs` | Data: dishes, heroes, rooms, restaurants and cards |
| `src/scene.rs` | The rooms in 3D: static meshes built from the floor plans, and the plates, doors, water and visitor each frame |
| `src/render.rs` | Toon shader with point lights, ink outlines, shadows, halos, the holographic card shader and the 3D camera |
| `src/hero.rs` | Loading the KayKit characters, blending animations, CPU skinning and the growing belly |
| `src/mesh.rs` | The model pack, a mesh builder and the belt's shapes |
| `src/sushi.rs` | The seven sushi, shaped in code, and their painted atlas |
| `src/cards.rs` | 3D card portraits (and the sushi on the food cards) and the card faces and backs |
| `src/screens.rs`, `src/ui.rs` | Drawing each screen, the HUD and the stats panel |
| `src/assets.rs` | Loading models, textures and sounds |
| `src/stats.rs` | CPU, memory, temperature and clock readings (from gizlet/little-prince) |
| `src/gfx.rs`, `src/fx.rs` | The 640×480 canvas, shapes, text atlases and interface text through rayui; particles, floating numbers, banners and shake |
| `src/input.rs` | The Gizlet buttons from [gizlet-device-input](https://github.com/gizlet/device-input): keyboard, gamepads and, on Gizlet OS, the handheld's evdev devices |
| `src/save.rs` | Stars, best scores, cards and the hero in `GIZLET_SAVE_DIR/progress.txt` |
| `src/text.rs` | Interface strings in Chinese and English |
| `scripts/assets.py`, `scripts/assets.lock.json` | Fetching and baking the CC0 models and textures |
| `scripts/package.sh`, `scripts/pack.py`, `scripts/zig-cc` | The device build and `.gzl` packaging |
| `assets/` | Models, heroes, textures, licenses, sounds, the font (bundled into the binary) and the icon |

## License

Code under MIT, see [LICENSE](LICENSE). Models and textures are CC0, see [assets/licenses](assets/licenses). The sounds come from [Tidewheel Sushi](https://github.com/gizlet/tidewheel-sushi) by the same author. The font is Noto Sans SC Bold under the SIL Open Font License 1.1 ([assets/fonts/noto_ofl.txt](assets/fonts/noto_ofl.txt)). [rayui](https://github.com/gizlet/rayui) is MIT and embeds Inter and Space Grotesk (SIL Open Font License 1.1) and Droid Sans Fallback (Apache 2.0); packages and the web build carry these notices in `licenses/`.
