# Working on Overeaten

This is the cross-platform edition of `gizlet/overeaten`, built with Rust and raylib. `src/game.rs` and `src/rules.rs` implement the meal, `src/app.rs` and `src/screens.rs` drive the shared game screens. Keep the eight rooms playable with a D-pad, confirm and back, at 640×480.

Use `./scripts/dev.sh run`, `build`, `test` or `package [TARGET ...]` for the native game. `web` builds the same game with Emscripten and `test-web` exercises the web player. `installer` and `test-installer` take `macos` or `windows`. Keep platform integration in the build scripts. Checkout Git LFS assets before builds.

`gizlet.toml` sets the plain version and platform packages. Every push to `main` publishes `v<version>-dev.<run number>`. Tag `v<version>` on `main` for a stable release, then raise the version for the next development cycle. Preserve `io.gizlet.overeaten`, the player's save directory and the notices in `assets/licenses/`. Build and publishing conventions come from [gizlet-dev](https://github.com/gizlet/skill).
