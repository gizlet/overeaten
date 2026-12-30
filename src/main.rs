//! Overeaten · 自助大胃王: a 3D all-you-can-eat game for Gizlet OS. You pay
//! at the door, then eat your way through the room's task before closing
//! without eating yourself into hospital.
//!
//! Environment:
//! - `GIZLET_SAVE_DIR`: where progress is kept (`./save` otherwise).
//! - `GIZLET_LANG`: `en` for English; Simplified Chinese otherwise.
//! - `GIZLET_SWAP_AB=1`: swap the A and B buttons.
//! - `OVEREATEN_WINDOW=WxH`: the desktop window size (the largest 4:3 that fits by default).
//! - `OVEREATEN_AUTOPILOT=1`: the visitor eats by itself.
//! - `OVEREATEN_UNLOCK=1`: every room and hero open.
//! - `OVEREATEN_STATS=1`: start with the stats panel shown (Y toggles it).
//! - `OVEREATEN_THREADS=N`: worker threads for skinning (3, or 1 for serial).
//! - `OVEREATEN_BENCH=skin`: compare serial and parallel skinning, then exit.
//! - `OVEREATEN_CAPTURE=FILE.png` with `OVEREATEN_SCENE` (`title`, `heroes`,
//!   `levels`, `dining`, `danger`, `pause`, `result`, `album`, `card`, `icon`),
//!   `OVEREATEN_LEVEL` (1–8), `OVEREATEN_HERO` (1–6) and `OVEREATEN_AT`
//!   (seconds into the meal): render one frame to a PNG and exit.

mod app;
mod assets;
mod cards;
mod fx;
mod game;
mod gfx;
mod hero;
mod input;
mod level;
mod m3;
mod mesh;
mod prof;
mod render;
mod rules;
mod save;
mod scene;
mod screens;
mod stats;
mod sushi;
mod tasks;
mod text;
mod ui;

use app::{App, Screen};
use raylib_sys::{self as ffi, ConfigFlags as F};
use std::ffi::CString;

/// Without a window system: raylib's DRM platform on the whole panel.
const KMS: bool = cfg!(feature = "gizlet-os");

#[cfg(target_os = "emscripten")]
fn browser_framebuffer() -> (i32, i32) {
    unsafe extern "C" { fn ove_screen_pixels(axis: i32) -> i32; }
    unsafe { (ove_screen_pixels(0), ove_screen_pixels(1)) }
}

/// Whether the game is in front. In a browser that is gizlet-input's answer: inside the gizlet.io
/// player the game's frame never has the focus, and the player says whether its page is in front.
#[cfg(target_os = "emscripten")]
fn window_in_front() -> bool {
    unsafe extern "C" { fn emscripten_run_script_int(script: *const std::ffi::c_char) -> i32; }
    let script = c"globalThis.gizletInput?.active ? (globalThis.gizletInput.active() ? 1 : 0) : (document.hasFocus() ? 1 : 0)";
    unsafe { emscripten_run_script_int(script.as_ptr()) == 1 }
}

#[cfg(not(target_os = "emscripten"))]
fn window_in_front() -> bool {
    unsafe { ffi::IsWindowFocused() }
}

fn env_size(name: &str) -> Option<(i32, i32)> {
    let v = std::env::var(name).ok()?;
    let (w, h) = v.split_once('x')?;
    Some((w.trim().parse().ok()?, h.trim().parse().ok()?))
}

fn env_num<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--check-install") {
        let root = assets::root().join("assets");
        let bytes = std::fs::read(root.join("models/props.mesh")).expect("installed model pack");
        let models = mesh::Pack::parse(&bytes).expect("model geometry");
        for texture in models.textures {
            assert!(root.join("textures").join(texture).is_file());
        }
        let mut round = game::Round::new(0, 0, 977);
        for _ in 0..6000 {
            let input = round.autopilot();
            round.update(1.0 / 30.0, input);
            if round.outcome.is_some() { break; }
        }
        assert!(round.outcome.is_some_and(|outcome| outcome.won()));
        println!("Installed game completed Carousel Sushi with {} points.", round.score());
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--version") {
        let version = option_env!("GIZLET_APP_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
        println!("overeaten {version}");
        return;
    }
    dev_env();
    let capture = std::env::var("OVEREATEN_CAPTURE").ok();
    let skin_bench = std::env::var("OVEREATEN_BENCH").is_ok_and(|value| value == "skin");
    let asked = env_size("OVEREATEN_WINDOW");
    let mut flags = F::FLAG_VSYNC_HINT as u32;
    if !KMS && !cfg!(target_os = "emscripten") {
        flags |= F::FLAG_MSAA_4X_HINT as u32 | F::FLAG_WINDOW_RESIZABLE as u32 | F::FLAG_WINDOW_HIGHDPI as u32;
    }
    if capture.is_some() || skin_bench {
        flags |= F::FLAG_WINDOW_HIDDEN as u32;
    }
    let batch = unsafe {
        ffi::SetTraceLogLevel(if KMS { ffi::TraceLogLevel::LOG_INFO } else { ffi::TraceLogLevel::LOG_ERROR } as i32);
        ffi::SetConfigFlags(flags);
        // Open small, then grow to fit the screen: macOS refuses a window
        // taller than its screen.
        #[cfg(not(target_os = "emscripten"))]
        let (w, h) = if KMS { (0, 0) } else { asked.unwrap_or((640, 480)) };
        #[cfg(target_os = "emscripten")]
        let (w, h) = browser_framebuffer();
        ffi::InitWindow(w, h, c"Overeaten · 自助大胃王".as_ptr());
        if !ffi::IsWindowReady() || ffi::rlGetShaderIdDefault() == 0 {
            eprintln!("overeaten: the display could not be opened");
            std::process::exit(1);
        }
        if !KMS && !cfg!(target_os = "emscripten") && asked.is_none() && capture.is_none() {
            let m = ffi::GetCurrentMonitor();
            let (mw, mh) = (ffi::GetMonitorWidth(m), ffi::GetMonitorHeight(m));
            let k = ((mw as f32 * 0.85) / 640.0).min((mh as f32 * 0.82) / 480.0).max(1.0);
            let (ww, wh) = ((640.0 * k) as i32, (480.0 * k) as i32);
            ffi::SetWindowSize(ww, wh);
            ffi::SetWindowPosition((mw - ww) / 2, ((mh - wh) / 2).max(30));
        }
        // raylib's one batch buffer is rewritten at every flush; on Panfrost
        // rewriting a buffer the frame still uses stalls the CPU. Many
        // buffers in rotation keep each flush on a fresh one (gizlet/little-prince).
        let buffers = env_num("OVEREATEN_BATCH").unwrap_or(48).max(1);
        let mut batch = Box::new(rayui::paint::load_render_batch(buffers, 1024));
        ffi::rlSetRenderBatchActive(batch.as_mut());
        prof::set_batch(batch.as_mut());
        ffi::SetExitKey(0);
        ffi::SetTargetFPS(60);
        if !KMS && !cfg!(target_os = "emscripten") {
            ffi::SetWindowMinSize(320, 240);
        }
        batch
    };
    // Sound is a bonus: a device without audio still plays.
    let audio = capture.is_none() && !skin_bench
        && std::env::var("OVEREATEN_MUTE").map_or(true, |v| v != "1")
        && unsafe {
            ffi::InitAudioDevice();
            ffi::IsAudioDeviceReady()
        };
    hero::start_threads();
    if let Err(e) = assets::load(audio) {
        eprintln!("overeaten: {e}");
        unsafe { ffi::CloseWindow() };
        std::process::exit(1);
    }

    let mut controls = input::Controls::new();
    let mut app = match App::new(save::Save::load(), &controls) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("overeaten: {e}");
            unsafe { ffi::CloseWindow() };
            std::process::exit(1);
        }
    };
    if skin_bench {
        let mut figures: Vec<_> = app.heroes.iter_mut().chain(app.chef.iter_mut()).collect();
        hero::bench(&mut figures, env_num::<usize>("OVEREATEN_BENCH_FRAMES").unwrap_or(600).max(1));
        drop(app);
        unsafe {
            prof::set_batch(std::ptr::null_mut());
            ffi::rlSetRenderBatchActive(std::ptr::null_mut());
            ffi::rlUnloadRenderBatch(*batch);
            ffi::CloseWindow();
        }
        return;
    }
    app.autopilot = std::env::var("OVEREATEN_AUTOPILOT").is_ok_and(|v| v == "1");
    #[cfg(target_os = "emscripten")]
    let replay = {
        unsafe extern "C" { fn emscripten_run_script_int(script: *const std::ffi::c_char) -> i32; }
        unsafe { emscripten_run_script_int(c"globalThis.oveReplay === true ? 1 : 0".as_ptr()) == 1 }
    };
    #[cfg(not(target_os = "emscripten"))]
    let replay = false;
    app.autopilot |= replay;
    let mut frames_left = capture.as_ref().map(|_| setup_capture(&mut app, &controls));
    // Straight into a room or named screen, for measuring on the device.
    if capture.is_none() {
        if let Some(l) = env_num::<usize>("OVEREATEN_PLAY") {
            app.level_sel = l.clamp(1, rules::LEVELS.len()) - 1;
            app.level_pos = app.level_sel as f32;
            if let Some(h) = env_num::<usize>("OVEREATEN_HERO") {
                app.hero_sel = h.clamp(1, rules::HEROES.len()) - 1;
            }
            app.start_meal();
        } else if std::env::var_os("OVEREATEN_SCENE").is_some() {
            setup_capture(&mut app, &controls);
        }
    }
    let quit_after: Option<f64> = env_num("OVEREATEN_SECONDS");
    // Pre-bake static HUD and card-back atlases once before timing starts so frame 1 has no spike.
    let _ = gfx::begin_frame();
    screens::prepare_sprites();
    prof::enable_from_env();

    let start = unsafe { ffi::GetTime() };
    #[cfg(target_os = "emscripten")]
    let mut framebuffer = unsafe { (ffi::GetScreenWidth(), ffi::GetScreenHeight()) };
    #[cfg(target_os = "emscripten")]
    let mut reported_screen = None;
    while !unsafe { ffi::WindowShouldClose() } {
        #[cfg(target_os = "emscripten")]
        {
            let next = browser_framebuffer();
            if next != framebuffer {
                unsafe { ffi::SetWindowSize(next.0, next.1) };
                framebuffer = next;
            }
        }
        prof::start_frame();
        let dt = if capture.is_some() { 1.0 / 60.0 } else { unsafe { ffi::GetFrameTime() }.min(0.1) };
        let now = unsafe { ffi::GetTime() } - start;
        if quit_after.is_some_and(|s| now >= s) {
            break;
        }
        controls.poll(dt, now);
        // Leave the meal waiting while the window is in the background.
        let focused = KMS || replay || capture.is_some() || window_in_front();
        if !focused && app.screen == Screen::Dining && app.paused.is_none() {
            app.paused = Some(0);
        }
        if capture.is_none() || frames_left.is_some_and(|n| n > 1) {
            if replay && app.screen == Screen::Dining && app.paused.is_none() {
                for _ in 0..12 {
                    app.update(1.0 / 30.0, &controls);
                    if app.screen != Screen::Dining || app.paused.is_some() { break; }
                }
            } else {
                app.update(dt, &controls);
            }
        }
        app.prepare();
        #[cfg(target_os = "emscripten")]
        if reported_screen != Some((app.screen, app.paused.is_some())) {
            unsafe extern "C" { fn emscripten_run_script(script: *const std::ffi::c_char); }
            let script = CString::new(format!("globalThis.oveScreen('{:?}', {})", app.screen, app.paused.is_some())).unwrap();
            unsafe { emscripten_run_script(script.as_ptr()) };
            reported_screen = Some((app.screen, app.paused.is_some()));
        }
        prof::mark("update");
        let view = gfx::begin_frame();
        screens::prepare_sprites();
        screens::prepare_hud_numbers(&app);
        // On Gizlet OS, finish the 448×336 3D offscreen pass before BeginDrawing()
        // so Panfrost runs one clean main-framebuffer pass instead of splitting it.
        let handheld_3d = !prof::skip("3d") && screens::render_handheld_3d(&app);
        if handheld_3d {
            prof::mark("3d");
        }
        let shake = app.fx_offset();
        unsafe {
            ffi::BeginDrawing();
            ffi::ClearBackground(screens::clear_color(&app));
        }
        if screens::has_backdrop(&app) {
            unsafe { ffi::BeginMode2D(gfx::camera(view, (0.0, 0.0))) };
            screens::backdrop(&app);
            unsafe { ffi::EndMode2D() };
        }
        prof::mark("backdrop");
        if !prof::skip("3d") {
            screens::draw3d(&app, view, handheld_3d);
        }
        if !handheld_3d {
            prof::mark("3d");
        }
        unsafe { ffi::BeginMode2D(gfx::camera(view, shake)) };
        screens::draw(&app);
        unsafe { ffi::EndMode2D() };
        if !screens::full_bleed(&app) {
            unsafe { ffi::BeginMode2D(gfx::camera(view, (0.0, 0.0))) };
            gfx::letterbox(gfx::rgb(0x14141C));
            unsafe { ffi::EndMode2D() };
        }
        prof::mark("2d");
        app.gl.end_frame();
        let counted = app.gl.last.get();
        if let (Some(path), Some(n)) = (&capture, &mut frames_left) {
            *n -= 1;
            if *n == 0 {
                unsafe {
                    ffi::rlDrawRenderBatchActive();
                    let image = ffi::LoadImageFromScreen();
                    if let Ok(c) = CString::new(path.as_str()) {
                        ffi::ExportImage(image, c.as_ptr());
                    }
                    ffi::UnloadImage(image);
                    ffi::EndDrawing();
                }
                break;
            }
        }
        unsafe { ffi::EndDrawing() };
        prof::end_frame(counted.draws, counted.tris);
    }
    drop(app);
    screens::unload_view_target();
    gfx::unload();
    unsafe {
        prof::set_batch(std::ptr::null_mut());
        ffi::rlSetRenderBatchActive(std::ptr::null_mut());
        ffi::rlUnloadRenderBatch(*batch);
        ffi::CloseWindow();
    }
}

/// Puts the app in the scene a capture asks for. Returns the frames to draw first.
fn setup_capture(app: &mut App, c: &input::Controls) -> u32 {
    let scene = std::env::var("OVEREATEN_SCENE").unwrap_or_else(|_| "dining".into());
    let at: f32 = env_num("OVEREATEN_AT").unwrap_or(20.0);
    if let Some(l) = env_num::<usize>("OVEREATEN_LEVEL") {
        app.level_sel = l.clamp(1, rules::LEVELS.len()) - 1;
        app.level_pos = app.level_sel as f32;
    }
    if let Some(h) = env_num::<usize>("OVEREATEN_HERO") {
        app.hero_sel = h.clamp(1, rules::HEROES.len()) - 1;
        app.hero_pos = app.hero_sel as f32;
    }
    app.fx.time = 0.0;
    match scene.as_str() {
        "title" => {
            app.go(Screen::Title);
            for _ in 0..(60.0 * at.min(8.0)) as usize {
                app.update(1.0 / 60.0, c);
            }
        }
        "heroes" => app.go(Screen::Heroes),
        "levels" => app.go(Screen::Levels),
        "album" | "card" => {
            app.go(Screen::Album);
            if let Some(b) = env_num::<usize>("OVEREATEN_BOOK") {
                app.album_book = b.min(rules::BOOKS.len() - 1);
            }
            if let Some(s) = env_num::<usize>("OVEREATEN_CARD") {
                app.album_sel = s;
            }
            if scene == "card" {
                app.album_open = Some(0.0);
            }
        }
        "icon" => app.icon = true,
        "dining" | "danger" | "pause" | "result" => {
            app.go(Screen::Levels);
            app.start_meal();
            app.fast_forward(if scene == "result" { f32::MAX } else { at }, c);
            if scene == "pause" {
                app.paused = Some(0);
            }
            if scene == "danger" {
                if let Some(r) = &mut app.round {
                    r.fullness = rules::RULES.red_line + 9.0;
                    r.danger = Some(2.2);
                    app.shown_fullness = r.fullness;
                }
            }
            if scene == "result" {
                for _ in 0..(60 * 9) {
                    app.update(1.0 / 60.0, c);
                }
                return 3;
            }
        }
        other => eprintln!("overeaten: unknown scene {other}"),
    }
    // A few frames for fades and text atlases to settle.
    40
}

/// Reads `OVEREATEN_*` settings from `dev.env` in the save folder, one
/// `NAME=VALUE` a line: on the handheld the launcher starts the game without
/// a shell to set them in.
fn dev_env() {
    let Some(dir) = std::env::var_os("GIZLET_SAVE_DIR") else { return };
    let Ok(text) = std::fs::read_to_string(std::path::Path::new(&dir).join("dev.env")) else { return };
    for line in text.lines() {
        if let Some((k, v)) = line.trim().split_once('=') {
            if k.starts_with("OVEREATEN_") {
                std::env::set_var(k, v);
            }
        }
    }
}
