//! Drawing each screen: the 3D layer in the canvas's viewport, then the 2D
//! interface on the 640×480 canvas.

use crate::app::{App, Screen, Summary};
use crate::cards;
use crate::game::{Outcome, Round};
use crate::gfx::{self, ease_back, ease_out, fade, mix, rgb, rrect, Align, View};
use crate::m3::{v3, M4};
use crate::mesh::Builder;
use crate::render::{self, begin3d, end3d, Camera, Lighting, Look};
use crate::rules::*;
use crate::tasks::{Goal, Kind, State, Tally, SEQUENCE};
use crate::text as tx;
use crate::ui::{self, pal::*};
use raylib_sys::{self as ffi, Color, Mesh, Rectangle, RenderTexture2D, Texture2D};
use std::cell::{Cell, OnceCell, RefCell};
use std::f32::consts::PI;

const VIEW_W: i32 = 448;
const VIEW_H: i32 = 336;

// Pre-baked 2× straight-alpha HUD sprite atlas (512×512): clock, coin, disc base, disc light,
// stop stripes, and static level-stop number / GO stickers.
const HUD_SCALE: f32 = 2.0;
const HUD_ATLAS_W: i32 = 512;
const HUD_ATLAS_H: i32 = 512;
// Logical rects (src_x_px, src_y_px, logical_w, logical_h, origin_x, origin_y).
const SPR_CLOCK: (f32, f32, f32, f32, f32, f32) = (0.0, 0.0, 84.0, 100.0, 42.0, 54.0);
const SPR_COIN: (f32, f32, f32, f32, f32, f32) = (176.0, 0.0, 68.0, 80.0, 34.0, 34.0);
const SPR_DISC_BASE: (f32, f32, f32, f32, f32, f32) = (320.0, 0.0, 72.0, 80.0, 36.0, 36.0);
const SPR_DISC_LIGHT: (f32, f32, f32, f32, f32, f32) = (320.0, 168.0, 72.0, 72.0, 36.0, 36.0);
const SPR_STOP_RIM: (f32, f32, f32, f32, f32, f32) = (176.0, 168.0, 56.0, 56.0, 28.0, 28.0);
const SPR_GO: (f32, f32, f32, f32, f32, f32) = (0.0, 420.0, 64.0, 40.0, 32.0, 20.0);

fn spr_stop_num(i: usize) -> (f32, f32, f32, f32, f32, f32) {
    (i as f32 * 64.0, 320.0, 32.0, 48.0, 16.0, 24.0)
}

// Pre-baked 2× straight-alpha Title atlas (1024×384) keyed by Lang:
// Row 0 (y=0..216): 5 CJK char slots (200×216 each) OR full English outlined logo (1024×216).
// Row 1 (y=216..300): subtitle ("OVEREATEN" / "自助大胃王", 512×84).
// Row 2 (y=300..384): tagline (1024×84).
const TITLE_SCALE: f32 = 2.0;
const TITLE_ATLAS_W: i32 = 1024;
const TITLE_ATLAS_H: i32 = 384;
const TITLE_LOGO_SIZE: f32 = 78.0;

// 4-slot 2× premultiplied HUD bold-number cache (belly, tasks, money, clock).
// Eliminates 56 DrawTextEx calls (~840 verts + heavy glyph overdraw) every frame during dining.
const NUM_SCALE: f32 = 2.0;
const NUM_SLOT_W: i32 = 200;
const NUM_SLOT_H: i32 = 128;

#[derive(Clone, PartialEq, Eq, Default)]
struct NumKey {
    text: String,
    size_q: i32,
    rgba: [u8; 4],
}

struct NumCache {
    rt: Option<RenderTexture2D>,
    keys: [NumKey; 4],
}

impl Default for NumCache {
    fn default() -> Self {
        NumCache { rt: None, keys: Default::default() }
    }
}

thread_local! {
    static STAGE: OnceCell<Mesh> = const { OnceCell::new() };
    static VIEW_TARGET: Cell<Option<RenderTexture2D>> = const { Cell::new(None) };
    static VIEW_PAUSED_READY: Cell<bool> = const { Cell::new(false) };
    static VIEW_RESULT_READY: Cell<bool> = const { Cell::new(false) };
    static VIEW_OVERLAY_DONE: Cell<bool> = const { Cell::new(false) };
    static HUD_ATLAS: Cell<Option<Texture2D>> = const { Cell::new(None) };
    static TITLE_CACHE: RefCell<Option<(Lang, Texture2D)>> = const { RefCell::new(None) };
    static NUM_CACHE: RefCell<NumCache> = RefCell::new(NumCache::default());
}

pub fn unload_view_target() {
    if let Some(target) = VIEW_TARGET.take() {
        unsafe { ffi::UnloadRenderTexture(target) };
    }
    VIEW_PAUSED_READY.set(false);
    VIEW_RESULT_READY.set(false);
    VIEW_OVERLAY_DONE.set(false);
    if let Some(atlas) = HUD_ATLAS.take() {
        unsafe { ffi::UnloadTexture(atlas) };
    }
    TITLE_CACHE.with(|c| {
        if let Some((_, tex)) = c.borrow_mut().take() {
            unsafe { ffi::UnloadTexture(tex) };
        }
    });
    NUM_CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if let Some(rt) = c.rt.take() {
            unsafe { ffi::UnloadRenderTexture(rt) };
        }
        c.keys = Default::default();
    });
    cards::unload_backs();
}

/// Pre-bakes static 2D HUD and card-back sprites once into straight-alpha textures, before
/// `BeginDrawing()`, so runtime blitting uses normal `BLEND_ALPHA` with zero blend-mode flushes.
pub fn prepare_sprites() {
    cards::prepare_backs();
    HUD_ATLAS.with(|slot| {
        if slot.get().is_some() {
            return;
        }
        let tex = gfx::bake_straight_alpha(HUD_ATLAS_W, HUD_ATLAS_H, || {
            let draw_at = |spr: (f32, f32, f32, f32, f32, f32), f: &dyn Fn()| {
                gfx::transformed(spr.0 + spr.4 * HUD_SCALE, spr.1 + spr.5 * HUD_SCALE, 0.0, HUD_SCALE, HUD_SCALE, f);
            };
            draw_at(SPR_CLOCK, &draw_clock_body_raw);
            draw_at(SPR_COIN, &|| {
                gfx::circle(1.5, COIN * 0.2 + 5.0, COIN, fade(INK, 0.3));
                coin_face(COIN);
            });
            draw_at(SPR_DISC_BASE, &|| draw_disc_raw(0.0, 0.0));
            draw_at(SPR_DISC_LIGHT, &|| draw_disc_light_raw(0.0, 0.0));
            draw_at(SPR_STOP_RIM, &|| {
                let r = 25.0;
                for k in 0..12 {
                    let a0 = k as f32 * 30.0;
                    gfx::ring(0.0, 0.0, r * 0.72, r, a0, a0 + 15.0, fade(WHITE, 0.55));
                }
                gfx::circle(-r * 0.3, -r * 0.35, r * 0.3, fade(WHITE, 0.3));
            });
            for i in 0..LEVELS.len().min(8) {
                let label = format!("{}", i + 1);
                draw_at(spr_stop_num(i), &|| {
                    sticker_text(&label, 0.0, -25.0 * 0.62, 25.0 * 1.15, WHITE, Align::Center);
                });
            }
            draw_at(SPR_GO, &|| {
                sticker_text("GO", 0.0, -11.0, 19.0, WHITE, Align::Center);
            });
        });
        if let Some(t) = tex {
            slot.set(Some(t));
        }
    });
}

/// Computes the 4 HUD bold-number `(text, size, color)` specs for the current dining frame.
fn hud_number_specs(app: &App, r: &Round) -> [(String, f32, Color); 4] {
    let belly_label = format!("{:.0}%", app.shown_fullness);

    let n = 1 + r.goal_state.len();
    let done = usize::from(r.main_state == State::Done)
        + r.goal_state.iter().filter(|&&s| s == State::Done).count();
    let all = done == n;
    let shine = 0.5 + 0.5 * (app.t * 3.0).sin();
    let task_color = if all { mix(GOLD, rgb(0xFFF3C0), shine * 0.5) } else { WHITE };
    let task_label = format!("{done}/{n}");

    let score_label = format!("{:.0}", app.shown_score);
    let mut score_size = 28.0;
    let sw = gfx::measure(&score_label, score_size);
    if sw > COIN * 1.35 {
        score_size *= COIN * 1.35 / sw;
    }

    let left = r.time_left();
    let late = left < 10.0 && left > 0.0;
    let secs = left.ceil().max(0.0) as i32;
    let clock_label = format!("{:02}:{:02}", secs / 60, secs % 60);
    let clock_color = if late { rgb(0xFF6B6B) } else { WHITE };

    [
        (belly_label, 21.0, WHITE),
        (task_label, 23.0, task_color),
        (score_label, score_size, WHITE),
        (clock_label, 32.0, clock_color),
    ]
}

fn prepare_title_cache(app: &App) {
    let lang = app.lang;
    TITLE_CACHE.with(|cell| {
        if cell.borrow().is_some_and(|(l, _)| l == lang) {
            return;
        }
        if let Some((_, old)) = cell.borrow_mut().take() {
            unsafe { ffi::UnloadTexture(old) };
        }
        let tex = gfx::bake_straight_alpha(TITLE_ATLAS_W, TITLE_ATLAS_H, || {
            let name = app.tr(tx::TITLE);
            if lang == Lang::Zh {
                for (i, ch) in name.chars().take(5).enumerate() {
                    let s = ch.to_string();
                    let big = i >= 2;
                    let sz = if big { TITLE_LOGO_SIZE } else { TITLE_LOGO_SIZE * 0.78 };
                    let dy = if big { 0.0 } else { TITLE_LOGO_SIZE * 0.2 };
                    let sx = i as f32 * 200.0;
                    gfx::transformed(sx + 100.0, 16.0, 0.0, TITLE_SCALE, TITLE_SCALE, || {
                        gfx::text(&s, 4.0, dy + 6.0, sz, fade(rgb(0x7A2416), 0.6), Align::Center);
                        gfx::text_outlined(&s, 0.0, dy, sz, if big { CREAM } else { MUSTARD }, INK, 4.0, Align::Center);
                    });
                }
            } else {
                gfx::transformed(512.0, 16.0, 0.0, TITLE_SCALE, TITLE_SCALE, || {
                    gfx::text_outlined(name, 0.0, 0.0, TITLE_LOGO_SIZE * 0.9, CREAM, INK, 4.0, Align::Center);
                });
            }
            let sub = if lang == Lang::Zh { "OVEREATEN" } else { "自助大胃王" };
            gfx::transformed(256.0, 216.0 + 12.0, 0.0, TITLE_SCALE, TITLE_SCALE, || {
                gfx::text_outlined(sub, 0.0, 0.0, 24.0, MUSTARD, INK, 2.5, Align::Center);
            });
            gfx::transformed(512.0, 300.0 + 12.0, 0.0, TITLE_SCALE, TITLE_SCALE, || {
                gfx::text_outlined(app.tr(tx::TAGLINE), 0.0, 0.0, 18.0, CREAM, INK, 2.0, Align::Center);
            });
        });
        if let Some(t) = tex {
            *cell.borrow_mut() = Some((lang, t));
        }
    });
}

fn blit_title_header(app: &App) -> bool {
    TITLE_CACHE.with(|cell| {
        let Some((lang, tex)) = *cell.borrow() else { return false };
        if lang != app.lang {
            return false;
        }
        let t = app.t;
        let (cx, y, size) = (320.0, 30.0, TITLE_LOGO_SIZE);
        if lang == Lang::Zh {
            let n = app.tr(tx::TITLE).chars().count().min(5);
            let step = size * 1.02;
            let x0 = cx - step * (n as f32 - 1.0) / 2.0;
            for i in 0..n {
                let k = ((t * 3.2 - i as f32 * 0.5).sin()).max(0.0);
                let x = x0 + i as f32 * step;
                let yy = y - k * 10.0;
                gfx::blit_tex(tex, i as f32 * 200.0, 0.0, 200.0, 216.0, x - 50.0, yy - 8.0, 100.0, 108.0, WHITE);
            }
        } else {
            let name = app.tr(tx::TITLE);
            gfx::text(name, cx + 4.0, y + 6.0, size * 0.9, fade(rgb(0x7A2416), 0.6), Align::Center);
            let yy = y - ((t * 3.0).sin().max(0.0)) * 6.0;
            gfx::blit_tex(tex, 0.0, 0.0, 1024.0, 216.0, cx - 256.0, yy - 8.0, 512.0, 108.0, WHITE);
        }
        gfx::blit_tex(tex, 0.0, 216.0, 512.0, 84.0, 320.0 - 128.0, 128.0 - 6.0, 256.0, 42.0, WHITE);
        gfx::blit_tex(tex, 0.0, 300.0, 1024.0, 84.0, 320.0 - 256.0, 160.0 - 6.0, 512.0, 42.0, WHITE);
        true
    })
}

/// Updates cached text atlases (`TITLE_CACHE` on Title, `NUM_CACHE` on Levels/Dining)
/// BEFORE `BeginDrawing()` so Panfrost never splits the main framebuffer pass.
pub fn prepare_hud_numbers(app: &App) {
    if app.icon || !unsafe { ffi::IsWindowReady() } {
        return;
    }
    if app.screen == Screen::Title {
        prepare_title_cache(app);
        return;
    }
    if app.screen != Screen::Dining && app.screen != Screen::Levels {
        return;
    }
    NUM_CACHE.with(|cell| {
        let mut cache = cell.borrow_mut();
        let rt = match cache.rt {
            Some(rt) => rt,
            None => {
                let rt = unsafe { ffi::LoadRenderTexture(NUM_SLOT_W * 4, NUM_SLOT_H) };
                if !unsafe { ffi::IsRenderTextureValid(rt) } {
                    return;
                }
                unsafe {
                    ffi::SetTextureFilter(rt.texture, ffi::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
                    ffi::BeginTextureMode(rt);
                    ffi::ClearBackground(Color { r: 0, g: 0, b: 0, a: 0 });
                    ffi::EndTextureMode();
                }
                cache.rt = Some(rt);
                rt
            }
        };
        if app.screen == Screen::Levels {
            let total: u32 = (0..LEVELS.len()).map(|i| app.save.stars_of(i)).sum();
            let key = NumKey { text: format!("L:{total}"), size_q: 220, rgba: [0x5A, 0x3A, 0x12, 255] };
            if cache.keys[0] != key {
                let sw = NUM_SLOT_W as f32;
                let sh = NUM_SLOT_H as f32;
                let label = format!("{total}");
                gfx::bake_premul_slot(rt, 0.0, 0.0, sw, sh, || {
                    gfx::transformed(sw * 0.5, sh * 0.5, 0.0, NUM_SCALE, NUM_SCALE, || {
                        sticker_text(&label, 0.0, -14.0, 22.0, rgb(0x5A3A12), Align::Center);
                    });
                });
                cache.keys[0] = key;
            }
            return;
        }
        let Some(r) = &app.round else { return };
        let specs = hud_number_specs(app, r);
        for (i, (text, size, color)) in specs.iter().enumerate() {
            let key = NumKey {
                text: text.clone(),
                size_q: (size * 10.0).round() as i32,
                rgba: [color.r, color.g, color.b, color.a],
            };
            if cache.keys[i] == key {
                continue;
            }
            let sx = (i as i32 * NUM_SLOT_W) as f32;
            let sw = NUM_SLOT_W as f32;
            let sh = NUM_SLOT_H as f32;
            gfx::bake_premul_slot(rt, sx, 0.0, sw, sh, || {
                gfx::transformed(sx + sw * 0.5, sh * 0.5, 0.0, NUM_SCALE, NUM_SCALE, || {
                    bold_number(text, 0.0, 0.0, *size, *color);
                });
            });
            cache.keys[i] = key;
        }
    });
}

fn blit_hud_numbers(draws: &[(usize, f32, f32, f32, f32)]) -> bool {
    NUM_CACHE.with(|cell| {
        let cache = cell.borrow();
        let Some(rt) = cache.rt else { return false };
        let sw = NUM_SLOT_W as f32;
        let sh = NUM_SLOT_H as f32;
        let lw = sw / NUM_SCALE;
        let lh = sh / NUM_SCALE;
        unsafe { ffi::BeginBlendMode(ffi::BlendMode::BLEND_ALPHA_PREMULTIPLY as i32) };
        for &(slot, x, y, deg, scale) in draws {
            let sx = slot as f32 * sw;
            gfx::transformed(x, y, deg, scale, scale, || {
                gfx::blit_premul_raw(rt.texture, sx, 0.0, sw, sh, -lw * 0.5, -lh * 0.5, lw, lh, WHITE);
            });
        }
        unsafe { ffi::EndBlendMode() };
        true
    })
}

fn blit_hud(spr: (f32, f32, f32, f32, f32, f32), x: f32, y: f32, scale: f32) -> bool {
    let Some(tex) = HUD_ATLAS.with(|s| s.get()) else { return false };
    gfx::blit_tex(
        tex,
        spr.0,
        spr.1,
        spr.2 * HUD_SCALE,
        spr.3 * HUD_SCALE,
        x - spr.4 * scale,
        y - spr.5 * scale,
        spr.2 * scale,
        spr.3 * scale,
        WHITE,
    );
    true
}

fn ensure_view_target() -> Option<RenderTexture2D> {
    let target = VIEW_TARGET.with(|slot| {
        if let Some(target) = slot.get() {
            return target;
        }
        let target = unsafe { ffi::LoadRenderTexture(VIEW_W, VIEW_H) };
        unsafe { ffi::SetTextureFilter(target.texture, ffi::TextureFilter::TEXTURE_FILTER_BILINEAR as i32) };
        slot.set(Some(target));
        target
    });
    unsafe { ffi::IsRenderTextureValid(target) }.then_some(target)
}

/// On Gizlet OS, renders the 448×336 3D pass (plus any smooth fullscreen overlay gradient/scrim)
/// into `VIEW_TARGET` BEFORE `BeginDrawing()` so Panfrost runs one clean main-framebuffer pass
/// and blits the result opaquely with zero 1024×768 fullscreen alpha overdraw.
/// Returns `true` if the offscreen 3D texture is valid and should be blitted in `draw3d`.
pub fn render_handheld_3d(app: &App) -> bool {
    if !cfg!(feature = "gizlet-os") || app.icon {
        VIEW_PAUSED_READY.set(false);
        VIEW_RESULT_READY.set(false);
        VIEW_OVERLAY_DONE.set(false);
        return false;
    }
    let (cam, clear): (Camera, Option<Color>) = match app.screen {
        Screen::Title | Screen::Levels | Screen::Dining | Screen::Result => {
            let Some(sc) = &app.scene else {
                VIEW_PAUSED_READY.set(false);
                VIEW_RESULT_READY.set(false);
                VIEW_OVERLAY_DONE.set(false);
                return false;
            };
            if app.round.is_none() {
                VIEW_PAUSED_READY.set(false);
                VIEW_RESULT_READY.set(false);
                VIEW_OVERLAY_DONE.set(false);
                return false;
            }
            (sc.cam, Some(sc.clear))
        }
        Screen::Heroes => (hero_cam(), None),
        Screen::Album => {
            VIEW_PAUSED_READY.set(false);
            VIEW_RESULT_READY.set(false);
            VIEW_OVERLAY_DONE.set(false);
            return false;
        }
    };
    let Some(target) = ensure_view_target() else {
        VIEW_OVERLAY_DONE.set(false);
        return false;
    };
    // While paused on Dining or settled on Result, the 3D room is frozen — reuse the target.
    if app.screen == Screen::Dining && app.paused.is_some() && VIEW_PAUSED_READY.get() {
        return true;
    }
    if app.screen == Screen::Result && VIEW_RESULT_READY.get() && app.screen_t > 0.05 {
        return true;
    }
    let sx = VIEW_W as f32 / gfx::W;
    let sy = VIEW_H as f32 / gfx::H;
    unsafe {
        ffi::BeginTextureMode(target);
        ffi::ClearBackground(clear.unwrap_or(rgb(0x16152A)));
    }
    // On Heroes, draw the 2D gradient + 3 soft glows into the 448×336 target BEFORE 3D
    // (depth test is disabled so depth stays 1.0), then blit the target OPAQUELY at 1024×768.
    if app.screen == Screen::Heroes {
        gfx::transformed(0.0, 0.0, 0.0, sx, sy, || {
            backdrop_heroes(app);
        });
    }
    begin3d(&cam, 0, 0, VIEW_W, VIEW_H, VIEW_H);
    match app.screen {
        Screen::Title | Screen::Levels | Screen::Dining | Screen::Result => {
            if let (Some(sc), Some(r)) = (&app.scene, &app.round) {
                sc.draw(&app.gl, r, &app.heroes[r.hero], app.chef.as_ref(), app.t);
            }
        }
        Screen::Heroes => draw_hero_stage(app, &cam),
        Screen::Album => {}
    }
    end3d(VIEW_W, VIEW_H);
    // Bake smooth full-bleed 3D overlays (gradients, danger vignette, result scrim) onto the
    // 448×336 offscreen target so the 1024×768 opaque blit avoids 270k–786k blended pixels/frame.
    let mut overlay_done = false;
    match app.screen {
        Screen::Title => {
            gfx::transformed(0.0, 0.0, 0.0, sx, sy, || {
                gfx::grad_v(0.0, 0.0, gfx::W, 220.0, fade(INK, 0.75), fade(INK, 0.0));
            });
            overlay_done = true;
        }
        Screen::Levels => {
            gfx::transformed(0.0, 0.0, 0.0, sx, sy, || {
                gfx::grad_v(0.0, 250.0, gfx::W, gfx::H - 250.0, fade(INK, 0.0), fade(INK, 0.55));
            });
            overlay_done = true;
        }
        Screen::Dining => {
            if let Some(r) = &app.round {
                if r.danger.is_some() {
                    let pulse = 0.5 + 0.5 * (app.t * 2.0 * PI).sin();
                    let a = 0.25 + 0.3 * pulse;
                    gfx::transformed(0.0, 0.0, 0.0, sx, sy, || {
                        gfx::vignette_frame(0.0, 0.0, gfx::W, gfx::H, 54.0, fade(RED, a));
                    });
                    overlay_done = true;
                }
            }
        }
        Screen::Result => {
            gfx::transformed(0.0, 0.0, 0.0, sx, sy, || {
                gfx::rect(0.0, 0.0, gfx::W, gfx::H, fade(INK, 0.45));
            });
            overlay_done = true;
        }
        Screen::Heroes | Screen::Album => {}
    }
    unsafe { ffi::EndTextureMode() };
    VIEW_PAUSED_READY.set(app.screen == Screen::Dining);
    VIEW_RESULT_READY.set(app.screen == Screen::Result);
    VIEW_OVERLAY_DONE.set(overlay_done);
    true
}

fn blit_handheld_view(dest: Rectangle, opaque: bool) {
    let Some(target) = VIEW_TARGET.with(|s| s.get()) else { return };
    let source = Rectangle { x: 0.0, y: 0.0, width: VIEW_W as f32, height: -(VIEW_H as f32) };
    unsafe {
        if opaque {
            ffi::rlDrawRenderBatchActive();
            ffi::rlDisableColorBlend();
            ffi::DrawTexturePro(target.texture, source, dest, gfx::v(0.0, 0.0), 0.0, WHITE);
            ffi::rlDrawRenderBatchActive();
            ffi::rlEnableColorBlend();
        } else {
            ffi::BeginBlendMode(ffi::BlendMode::BLEND_ALPHA_PREMULTIPLY as i32);
            ffi::DrawTexturePro(target.texture, source, dest, gfx::v(0.0, 0.0), 0.0, WHITE);
            ffi::EndBlendMode();
        }
    }
}

/// The framebuffer rectangle the canvas covers. `View` is in drawing units:
/// framebuffer pixels on macOS, window points elsewhere, so other high-DPI
/// windows are scaled up to the framebuffer here.
fn canvas_rect(view: View, shake: (f32, f32)) -> (i32, i32, i32, i32, i32, i32) {
    let (fw, fh, k) = unsafe {
        let (rw, rh) = (ffi::GetRenderWidth(), ffi::GetRenderHeight());
        let k = if cfg!(target_os = "macos") { 1.0 } else { rw as f32 / ffi::GetScreenWidth().max(1) as f32 };
        (rw, rh, k)
    };
    let x = ((view.ox + shake.0 * view.zoom) * k).round() as i32;
    let y = ((view.oy + shake.1 * view.zoom) * k).round() as i32;
    (x, y, (gfx::W * view.zoom * k).round() as i32, (gfx::H * view.zoom * k).round() as i32, fw, fh)
}

/// The colour behind everything this frame.
pub fn clear_color(app: &App) -> Color {
    match app.screen {
        Screen::Title | Screen::Levels | Screen::Dining | Screen::Result => app.scene.as_ref().map_or(INK, |s| s.clear),
        _ => rgb(0x14141C),
    }
}

fn backdrop_heroes(app: &App) {
    gfx::grad_v(0.0, 0.0, gfx::W, gfx::H, rgb(0x2B3A55), rgb(0x16152A));
    for k in 0..3 {
        let x = 130.0 + k as f32 * 190.0 + (app.t * 0.3 + k as f32).sin() * 20.0;
        gfx::glow(x, 120.0, 220.0, fade(rgb(0x6C8EBF), 0.18));
    }
}

/// Whether this screen draws a 2D backdrop under the 3D layer on the main framebuffer.
pub fn has_backdrop(app: &App) -> bool {
    match app.screen {
        Screen::Album => true,
        Screen::Heroes => !cfg!(feature = "gizlet-os") || app.icon,
        _ => false,
    }
}

/// The 2D backdrop drawn under the 3D layer.
pub fn backdrop(app: &App) {
    match app.screen {
        Screen::Heroes => backdrop_heroes(app),
        Screen::Album => ui::dotted_backdrop(rgb(0x2F4858), rgb(0x1B2733), app.t),
        _ => {}
    }
}

/// The 3D layer (or its pre-rendered handheld texture blit).
pub fn draw3d(app: &App, view: View, handheld_rendered: bool) {
    if app.icon {
        return;
    }
    let (x, y, w, h, fw, fh) = canvas_rect(view, app.fx_offset());
    let scale = fw as f32 / unsafe { ffi::GetScreenWidth() }.max(1) as f32;
    let dest = Rectangle { x: x as f32 / scale, y: y as f32 / scale, width: w as f32 / scale, height: h as f32 / scale };
    match app.screen {
        Screen::Title | Screen::Levels | Screen::Dining | Screen::Result => {
            if handheld_rendered {
                blit_handheld_view(dest, true);
                return;
            }
            let (Some(sc), Some(r)) = (&app.scene, &app.round) else { return };
            render::begin3d_wide(&sc.cam, x, y, w, h, fw, fh);
            sc.draw(&app.gl, r, &app.heroes[r.hero], app.chef.as_ref(), app.t);
            end3d(fw, fh);
        }
        Screen::Heroes => {
            if handheld_rendered {
                blit_handheld_view(dest, true);
                return;
            }
            let cam = hero_cam();
            begin3d(&cam, x, y, w, h, fh);
            draw_hero_stage(app, &cam);
            end3d(fw, fh);
        }
        Screen::Album => {}
    }
}

fn draw_hero_stage(app: &App, cam: &Camera) {
    let mut light = Lighting::day();
    light.sun_dir = v3(-0.3, 0.8, 0.6).norm();
    let sel = app.hero_pos;
    light.add_light(v3(hero_px(sel), 3.0, 1.0), 4.0, rgb(0xFFE7B0));
    app.gl.light(&light, cam.eye);
    let stage = STAGE.with(|s| {
        *s.get_or_init(|| {
            let mut b = Builder::default();
            b.cylinder(v3(0.0, -0.2, 0.0), 1.0, 0.2, 24, rgb(0x8B5A3C), rgb(0xE2B98E));
            b.upload(false)
        })
    });
    let a = crate::assets::get();
    let wood = Some(a.texture(a.tex("counter")));
    let mut placements = [(M4::ID, Look::default(), false); HEROES.len()];
    app.gl.with_lit(|| {
        for i in 0..HEROES.len() {
            let px = hero_px(i as f32);
            let chosen = i == app.hero_sel;
            let lift = if chosen { 0.08 } else { 0.0 };
            let disc = M4::scale(0.5, 1.0, 0.5).then(&M4::translate(v3(px, lift, 0.0)));
            app.gl.draw(stage, wood, &disc, &Look { emissive: if chosen { 0.25 } else { 0.0 }, ..Look::default() });
            let open = app.save.hero_unlocked(i);
            let yaw = if chosen { (app.t * 0.6).sin() * 0.3 } else { (px * -0.25) + (app.t * 0.4 + i as f32).sin() * 0.1 };
            let m = app.heroes[i].place(v3(px, lift, 0.0), yaw, HEROES[i].height);
            let look = if open {
                Look { rim: if chosen { 1.0 } else { 0.4 }, ..Look::default() }
            } else {
                Look { tint: (rgb(0x0E0D18), 0.9), rim: 0.8, ..Look::default() }
            };
            placements[i] = (m, look, chosen);
        }
    });
    for i in 0..HEROES.len() {
        let (m, look, chosen) = placements[i];
        if chosen {
            app.heroes[i].draw(&app.gl, &m, &look, Some(2.0));
        }
    }
    app.gl.with_lit(|| {
        for i in 0..HEROES.len() {
            let (m, look, chosen) = placements[i];
            if !chosen {
                app.heroes[i].draw(&app.gl, &m, &look, None);
            }
        }
    });
}

pub fn draw(app: &App) {
    if app.icon {
        icon(app);
        return;
    }
    match app.screen {
        Screen::Title => title(app),
        Screen::Heroes => heroes(app),
        Screen::Levels => levels(app),
        Screen::Dining => dining(app),
        Screen::Result => result(app),
        Screen::Album => album(app),
    }
    app.fx.draw_banner();
    if app.stats_on && !crate::prof::skip("stats") {
        stats(app);
    }
    if app.fade > 0.0 {
        cover(fade(INK, app.fade * app.fade));
    }
}

impl App {
    pub fn fx_offset(&self) -> (f32, f32) {
        self.fx.peek_offset()
    }
}

// ---- Title ---------------------------------------------------------------

fn logo(app: &App, cx: f32, y: f32, size: f32) {
    let t = app.t;
    let name = app.tr(tx::TITLE);
    let chars: Vec<char> = name.chars().collect();
    let cjk = app.lang == Lang::Zh;
    if cjk {
        let step = size * 1.02;
        let x0 = cx - step * (chars.len() as f32 - 1.0) / 2.0;
        for (i, ch) in chars.iter().enumerate() {
            let k = ((t * 3.2 - i as f32 * 0.5).sin()).max(0.0);
            let x = x0 + i as f32 * step;
            let yy = y - k * 10.0;
            let s = ch.to_string();
            let big = i >= 2;
            let sz = if big { size } else { size * 0.78 };
            let dy = if big { 0.0 } else { size * 0.2 };
            gfx::text(&s, x + 4.0, yy + dy + 6.0, sz, fade(rgb(0x7A2416), 0.6), Align::Center);
            gfx::text_outlined(&s, x, yy + dy, sz, if big { CREAM } else { MUSTARD }, INK, 4.0, Align::Center);
        }
    } else {
        gfx::text(name, cx + 4.0, y + 6.0, size * 0.9, fade(rgb(0x7A2416), 0.6), Align::Center);
        gfx::text_outlined(name, cx, y - ((t * 3.0).sin().max(0.0)) * 6.0, size * 0.9, CREAM, INK, 4.0, Align::Center);
    }
}

fn title(app: &App) {
    if !VIEW_OVERLAY_DONE.get() {
        gfx::grad_v(0.0, 0.0, gfx::W, 220.0, fade(INK, 0.75), fade(INK, 0.0));
    }
    rrect(16.0, 16.0, 120.0, 30.0, 15.0, fade(INK, 0.7));
    rrect(504.0, 16.0, 120.0, 30.0, 15.0, fade(INK, 0.7));
    ui::star(522.0, 31.0, 9.0, 1.0, GOLD, fade(CREAM, 0.3));
    rrect(16.0, 408.0, 608.0, 24.0, 12.0, fade(INK, 0.55));
    if !blit_title_header(app) {
        logo(app, 320.0, 30.0, TITLE_LOGO_SIZE);
        let sub = if app.lang == Lang::Zh { "OVEREATEN" } else { "自助大胃王" };
        gfx::text_outlined(sub, 320.0, 128.0, 24.0, MUSTARD, INK, 2.5, Align::Center);
        gfx::text_outlined(app.tr(tx::TAGLINE), 320.0, 160.0, 18.0, CREAM, INK, 2.0, Align::Center);
    }
    let owned = CARDS.iter().filter(|c| app.save.has(c.id)).count();
    gfx::text(&format!("{} {owned}/{}", app.tr(tx::COLLECTED), CARDS.len()), 76.0, 20.0, 17.0, CREAM, Align::Center);
    gfx::text(&format!("{}", app.save.total_stars()), 572.0, 20.0, 17.0, CREAM, Align::Center);
    gfx::text(app.tr(tx::CREDITS), 320.0, 411.0, 15.0, fade(CREAM, 0.85), Align::Center);
    let [a, _, x] = app.labels;
    ui::prompts(&[(a, app.tr(tx::START)), (x, app.tr(tx::ALBUM)), ("Y", app.tr(tx::STATS)), ("Select", app.tr(tx::LANGUAGE))], true);
}

fn icon(app: &App) {
    ui::dotted_backdrop(rgb(0xEA6A3F), rgb(0xC4402A), 0.0);
    gfx::glow(320.0, 240.0, 230.0, fade(rgb(0xFFD08A), 0.55));
    if let Some(p) = app.portraits.get(Art::Dish(GOLDEN)) {
        cards::blit(p, 120.0, 60.0, 400.0, 400.0 * cards::PH as f32 / cards::PW as f32, WHITE);
    }
    gfx::text_outlined("吃", 320.0, 330.0, 110.0, CREAM, INK, 6.0, Align::Center);
}

// ---- Heroes ---------------------------------------------------------------

fn heroes(app: &App) {
    gfx::text_outlined(app.tr(tx::PICK_HERO), 320.0, 18.0, 30.0, CREAM, INK, 3.0, Align::Center);
    let i = app.hero_sel;
    let h = &HEROES[i];
    let open = app.save.hero_unlocked(i);
    for k in 0..HEROES.len() {
        let x = hero_screen_x(k);
        let sel = k == i;
        let c = if sel { MUSTARD } else { fade(CREAM, 0.6) };
        if app.save.hero_unlocked(k) {
            gfx::text_outlined(HEROES[k].name.get(app.lang), x, 294.0, if sel { 20.0 } else { 16.0 }, c, INK, 2.0, Align::Center);
        } else {
            ui::lock(x, 306.0, fade(CREAM, 0.8));
        }
    }
    ui::panel(24.0, 322.0, 592.0, 112.0);
    let accent = rgb(h.accent);
    rrect(36.0, 334.0, 6.0, 88.0, 3.0, accent);
    let name = if open { h.name.get(app.lang) } else { app.tr(tx::LOCKED) };
    gfx::text(name, 52.0, 330.0, 24.0, CREAM, Align::Left);
    let desc = if open {
        h.perk.get(app.lang).to_string()
    } else {
        match h.unlock {
            Unlock::Stars(n) => format!("{}（{}/{n}）", tx::fill(app.tr(tx::NEED_STARS), n), app.save.total_stars()),
            Unlock::Hospital => app.tr(tx::NEED_HOSPITAL).to_string(),
            Unlock::Start => String::new(),
        }
    };
    gfx::text_wrapped(&desc, 52.0, 362.0, 300.0, 15.0, 19.0, fade(CREAM, 0.9), Align::Left);
    for (k, label) in tx::RATING.iter().enumerate() {
        let y = 338.0 + k as f32 * 22.0;
        gfx::text(label.get(app.lang), 372.0, y, 15.0, fade(CREAM, 0.85), Align::Left);
        for p in 0..5 {
            let on = open && (p as u8) < h.ratings[k];
            rrect(450.0 + p as f32 * 30.0, y + 3.0, 26.0, 11.0, 5.0, if on { accent } else { fade(CREAM, 0.15) });
        }
    }
    let [a, b, x] = app.labels;
    ui::prompts(&[(a, app.tr(tx::CHOOSE)), (b, app.tr(tx::BACK)), (x, app.tr(tx::ALBUM))], true);
}

const HERO_STEP: f32 = 1.2;

fn hero_cam() -> Camera {
    Camera { eye: v3(0.0, 2.2, 9.6), target: v3(0.0, 0.62, 0.0), fovy: 0.6 }
}

/// Where hero `i` stands on the stage, in metres from the middle.
fn hero_px(i: f32) -> f32 {
    (i - (HEROES.len() as f32 - 1.0) / 2.0) * HERO_STEP
}

fn hero_screen_x(i: usize) -> f32 {
    let c = hero_cam().view_proj(4.0 / 3.0).project(v3(hero_px(i as f32), 0.0, 0.0));
    (c[0] / c[3] + 1.0) * 320.0
}

// ---- Rooms ----------------------------------------------------------------

/// Where room `i`'s stop sits on the map: a winding path along the bottom.
pub fn stop_at(i: usize) -> (f32, f32) {
    let x = 62.0 + i as f32 * 73.7;
    let y = if i % 2 == 0 { 418.0 } else { 372.0 };
    (x, y)
}

/// The rooms as stops on a path: the hero stands on the chosen one, and a
/// small ticket over it shows the room, its three tasks and GO.
fn levels(app: &App) {
    let (el, et, er, eb) = gfx::edges();
    // The room behind, dimmed toward the bottom so the path reads.
    if !VIEW_OVERLAY_DONE.get() {
        gfx::grad_v(el, 250.0, er - el, eb - 250.0, fade(INK, 0.0), fade(INK, 0.55));
    }
    // The path: a road of cream dashes between the stops.
    for i in 0..LEVELS.len() - 1 {
        let (x0, y0) = stop_at(i);
        let (x1, y1) = stop_at(i + 1);
        gfx::line(x0, y0 + 3.0, x1, y1 + 3.0, 14.0, fade(INK, 0.35));
        gfx::line(x0, y0, x1, y1, 12.0, rgb(0xF6E7CF));
        for k in 1..4 {
            let t = k as f32 / 4.0;
            gfx::circle(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t, 2.2, rgb(0xD8B98E));
        }
    }
    let accent = rgb(RESTAURANTS[0].accent);
    let sel = app.level_sel;
    // Precompute stop layout once, then batch by texture:
    // Pass 1 (ShapeAtlas): glows, stop bases, and star badges (0 texture switches).
    // Pass 2 (HUD_ATLAS): stop rims and open stop numbers in one single texture bind.
    // Pass 3 (ShapeAtlas): lock icons on locked stops.
    let mut stops = [(0.0f32, 0.0f32, 0.0f32, false, false); LEVELS.len()];
    for (i, slot) in stops.iter_mut().enumerate() {
        let (x, y) = stop_at(i);
        let chosen = i == sel;
        let open = app.save.level_open(i);
        let bounce = if chosen { (app.t * 5.0).sin().abs() * -5.0 } else { 0.0 };
        let r = if chosen { 25.0 } else { 20.0 };
        let y = y + bounce;
        *slot = (x, y, r, chosen, open);
        if chosen {
            gfx::glow(x, y, 46.0, fade(GOLD, 0.5));
        }
        gfx::circle(x + 1.5, y + 5.0, r + 3.0, fade(INK, 0.35));
        gfx::circle(x, y, r + 3.0, WHITE);
        let face = if !open { rgb(0x8A8494) } else if chosen { rgb(0x4A90C2) } else { accent };
        gfx::circle(x, y, r, face);
        let st = app.save.stars_of(i);
        for k in 0..3 {
            let sx = x + (k as f32 - 1.0) * 11.0;
            let sy = y - r - 9.0 + if k == 1 { -3.0 } else { 0.0 };
            ui::star(sx, sy, 6.0, if (k as u32) < st { 1.0 } else { 0.0 }, GOLD, fade(WHITE, 0.55));
        }
    }
    for (i, &(x, y, r, _, open)) in stops.iter().enumerate() {
        let scale = r / 25.0;
        if !blit_hud(SPR_STOP_RIM, x, y, scale) {
            for k in 0..12 {
                let a0 = k as f32 * 30.0;
                gfx::ring(x, y, r * 0.72, r, a0, a0 + 15.0, fade(WHITE, 0.55));
            }
            gfx::circle(x - r * 0.3, y - r * 0.35, r * 0.3, fade(WHITE, 0.3));
        }
        if open && (i >= 8 || !blit_hud(spr_stop_num(i), x, y, scale)) {
            sticker_text(&format!("{}", i + 1), x, y - r * 0.62, r * 1.15, WHITE, Align::Center);
        }
    }
    for &(x, y, _, _, open) in &stops {
        if !open {
            ui::lock(x, y + 3.0, WHITE);
        }
    }
    // The hero on the chosen stop, eased between stops as the choice moves.
    let lo = app.level_pos.floor().clamp(0.0, (LEVELS.len() - 1) as f32) as usize;
    let hi = (lo + 1).min(LEVELS.len() - 1);
    let f = app.level_pos - lo as f32;
    let (ax, ay) = stop_at(lo);
    let (bx, by) = stop_at(hi);
    let (hx, hy) = (ax + (bx - ax) * f, ay + (by - ay) * f - (f * PI).sin() * 26.0);
    if let Some(p) = app.portraits.get(Art::Hero(app.hero_sel)) {
        let hop = (app.t * 5.0).sin().abs() * 5.0;
        gfx::circle(hx, hy - 4.0, 14.0, fade(INK, 0.25));
        cards::blit(p, hx - 34.0, hy - 80.0 - hop, 68.0, 62.0, WHITE);
    }
    level_ticket(app, sel, hx);
    // Top left: the hero; top right: every star won.
    if let Some(p) = app.portraits.get(Art::Hero(app.hero_sel)) {
        let (x, y) = (el + 34.0, et + 32.0);
        gfx::circle(x + 1.5, y + 4.0, 25.0, fade(INK, 0.3));
        gfx::circle(x, y, 25.0, WHITE);
        gfx::circle(x, y, 22.0, rgb(HEROES[app.hero_sel].accent));
        cards::blit(p, x - 26.0, y - 30.0, 52.0, 48.0, WHITE);
    }
    let total: u32 = (0..LEVELS.len()).map(|i| app.save.stars_of(i)).sum();
    let (x, y) = (er - 92.0, et + 14.0);
    rrect(x + 1.5, y + 4.0, 80.0, 36.0, 18.0, fade(INK, 0.3));
    rrect(x, y, 80.0, 36.0, 18.0, WHITE);
    rrect(x + 3.0, y + 3.0, 74.0, 30.0, 15.0, rgb(0xFFF1C9));
    ui::star(x + 20.0, y + 18.0, 12.0, 1.0, GOLD, GOLD);
    if !blit_hud_numbers(&[(0, x + 54.0, y + 18.0, 0.0, 1.0)]) {
        sticker_text(&format!("{total}"), x + 54.0, y + 4.0, 22.0, rgb(0x5A3A12), Align::Center);
    }
    let [a, b, _] = app.labels;
    ui::prompts(&[(a, "GO"), (b, "←")], true);
}

/// The ticket over the chosen stop: the room's picture, tasks and GO.
fn level_ticket(app: &App, i: usize, cx: f32) {
    let d = &LEVELS[i];
    let (w, h) = (464.0, 144.0);
    let pop = gfx::ease_back((app.screen_t / 0.3).min(1.0));
    let x = (cx - w / 2.0).clamp(gfx::edges().0 + 10.0, gfx::edges().2 - w - 10.0);
    let (sx, sy) = stop_at(i);
    let y = sy.min(stop_at((i + 1).min(LEVELS.len() - 1)).1) - 98.0 - h;
    let _ = sx;
    gfx::transformed(cx, y + h, 0.0, pop, pop, || {
        let (x, y) = (x - cx, -h);
        gfx::rrect_lines(x + 2.0, y + 5.0, w, h, 14.0, 9.0, fade(INK, 0.35));
        rrect(x + 3.0, y + 3.0, w - 6.0, h - 6.0, 11.0, PAPER);
        gfx::rrect_lines(x, y, w, h, 13.0, 4.5, rgb(0xFFE3EA));
        gfx::rrect_lines(x - 3.0, y - 3.0, w + 6.0, h + 6.0, 16.0, 3.5, WHITE);
        // The notches of a ticket and its pointer down to the stop.
        gfx::circle(x - 1.0, y + h / 2.0, 7.0, fade(INK, 0.55));
        gfx::circle(x + w + 1.0, y + h / 2.0, 7.0, fade(INK, 0.55));
        let px = (cx - (cx - w / 2.0).clamp(gfx::edges().0 + 10.0, gfx::edges().2 - w - 10.0)) + x;
        gfx::tri((px - 10.0, h + y - 1.0), (px + 10.0, h + y - 1.0), (px, h + y + 12.0), WHITE);
        // The room's picture.
        rrect(x + 10.0, y + 10.0, 104.0, 124.0, 9.0, rgb(0xF4D9B8));
        if let Some(p) = app.portraits.get(Art::Level(i)) {
            cards::blit(p, x + 10.0, y + 24.0, 104.0, 95.0, WHITE);
        }
        // The room's name, then its tasks.
        gfx::text(d.name.get(app.lang), x + 126.0, y + 10.0, 18.0, INK, Align::Left);
        for (row, goal) in std::iter::once(&d.main).chain(&app.ticket_goals).enumerate() {
            goal_line(app, goal, State::Open, None, x + 126.0, y + 41.0 + row as f32 * 23.0, w - 140.0, INK);
        }
        let open = app.save.level_open(i);
        let (bx, by, bw, bh) = (x + w - 104.0, y + 107.0, 90.0, 26.0);
        if open {
            let pulse = 1.0 + 0.04 * (app.t * 6.0).sin();
            gfx::transformed(bx + bw / 2.0, by + bh / 2.0, 0.0, pulse, pulse, || {
                rrect(-bw / 2.0 + 1.0, -bh / 2.0 + 4.0, bw, bh, bh / 2.0, rgb(0x2F7A2F));
                rrect(-bw / 2.0, -bh / 2.0, bw, bh, bh / 2.0, rgb(0x5BC24A));
                rrect(-bw / 2.0 + 6.0, -bh / 2.0 + 4.0, bw - 12.0, bh / 2.0 - 4.0, 6.0, fade(WHITE, 0.35));
                if !blit_hud(SPR_GO, 0.0, 0.0, 1.0) {
                    sticker_text("GO", 0.0, -11.0, 19.0, WHITE, Align::Center);
                }
            });
        } else {
            rrect(bx, by, bw, bh, bh / 2.0, rgb(0x8A8494));
            ui::lock(bx + bw / 2.0, by + bh / 2.0 + 3.0, WHITE);
        }
    });
}

// ---- The meal --------------------------------------------------------------

fn dining(app: &App) {
    let Some(r) = &app.round else { return };
    if !crate::prof::skip("hud") {
        hud(app, r);
    }
    if let Some(sel) = app.paused {
        pause(app, sel);
    }
}

/// A goal's icon and text, with its count so far on the right when `tally`
/// is given and the goal counts something.
#[allow(clippy::too_many_arguments)]
fn goal_line(app: &App, goal: &Goal, state: State, tally: Option<&Tally>, x: f32, y: f32, width: f32, color: Color) {
    goal_icon(goal, x + 9.0, y, 7.0, state);
    let mut width = width;
    if let Some(count) = tally.and_then(|t| goal.tally_text(t, app.lang)) {
        let shown = if state == State::Done { MINT } else { MUSTARD };
        let used = gfx::text(&count, x + width, y - 8.0, 16.0, shown, Align::Right);
        width -= used + 12.0;
    }
    let label = goal.text(app.lang);
    let size = 15.0;
    let size = size * ((width - 23.0) / gfx::measure(&label, size)).min(1.0);
    gfx::text(&label, x + 23.0, y - size / 2.0, size, color, Align::Left);
}

/// The food cards in the top left: one for each plate on a belt, oldest
/// first, its bar running down until the kitchen takes the plate back.
pub const CARD_W: f32 = 64.0;
pub const CARD_H: f32 = 80.0;
pub const FOOD_CARDS: usize = 6;

pub fn card_slot(i: usize) -> f32 {
    gfx::edges().0 + 12.0 + i as f32 * (CARD_W + 6.0)
}

/// The radius of the two discs in the bottom left, the belly and the
/// tasks, and of the money coin beside them.
const DISC: f32 = 30.0;
const COIN: f32 = 27.0;

/// Centres of the belly, the task disc and the money coin, bottom left.
pub fn rings_at() -> [(f32, f32); 3] {
    let (l, _, _, b) = gfx::edges();
    let y = b - 48.0;
    let task = l + 46.0 + 2.0 * DISC + 14.0;
    [(l + 46.0, y), (task, y), (task + DISC + 22.0 + COIN, y)]
}

/// Darkens or fades the whole window, past the canvas too.
fn cover(c: Color) {
    let (l, t, r, b) = gfx::edges();
    gfx::rect(l, t, r - l, b - t, c);
}

pub fn full_bleed(app: &App) -> bool {
    !app.icon && app.scene.is_some() && matches!(app.screen, Screen::Title | Screen::Levels | Screen::Dining | Screen::Result)
}

fn hud(app: &App, r: &Round) {
    let (el, et, er, eb) = gfx::edges();
    // The danger: red edges and a countdown over the visitor.
    if let Some(t) = r.danger {
        if !VIEW_OVERLAY_DONE.get() {
            let pulse = 0.5 + 0.5 * (app.t * 2.0 * PI).sin();
            let a = 0.25 + 0.3 * pulse;
            let (w, h) = (er - el, eb - et);
            gfx::vignette_frame(el, et, w, h, 54.0, fade(RED, a));
        }
        let left = (r.hero_def().hospital_s - t).max(0.0);
        let floor = r.layout.floor_at(r.player.pos);
        let (x, y) = app.on_canvas(r.player.pos, floor + 200.0);
        gfx::circle(x, y, 22.0, fade(INK, 0.8));
        gfx::ring(x, y, 17.0, 21.0, -90.0, -90.0 + 360.0 * left / r.hero_def().hospital_s, RED);
        gfx::text(&format!("{:.0}", left.ceil()), x, y - 13.0, 24.0, CREAM, Align::Center);
    }
    // The plate in reach: just what it is worth.
    if let Some(i) = r.reachable() {
        let p = &r.plates[i];
        let b = &r.layout.belts[p.belt];
        let (x, y) = app.on_canvas(b.point(p.s).0, b.top() + 45.0);
        let seen = r.visible(p);
        let chained = r.last_dish().is_some_and(|l| l != p.dish) && r.combo_left() > 0.0;
        let next = if chained { r.combo + 1 } else { 1 };
        let label = if seen { format!("+{}", r.points_of(p.dish, next)) } else { "?".to_string() };
        let bw = gfx::measure(&label, 18.0) + 30.0;
        let (bx, by) = ((x - bw / 2.0).clamp(el + 8.0, er - 8.0 - bw), (y - 38.0).max(et + 106.0));
        rrect(bx, by, bw, 28.0, 14.0, fade(INK, 0.88));
        gfx::tri((x - 6.0, by + 27.0), (x + 6.0, by + 27.0), (x, by + 34.0), fade(INK, 0.88));
        let col = if seen { rgb(DISHES[p.dish].hue.plate()) } else { fade(CREAM, 0.6) };
        gfx::circle(bx + 14.0, by + 14.0, 6.0, col);
        gfx::text(&label, bx + 24.0, by + 3.0, 18.0, if chained { BLUSH } else { GOLD }, Align::Left);
    }
    food_cards(app, r);
    let [belly_at, task_at, money_at] = rings_at();
    let n0 = belly_ring(app, r, belly_at.0, belly_at.1);
    let n1 = task_disc(app, r, task_at.0, task_at.1);
    let n2 = money(app, r, money_at.0, money_at.1);
    let n3 = clock(app, r);
    let nums = [n0, n1, n2, n3];
    if !blit_hud_numbers(&nums) {
        let specs = hud_number_specs(app, r);
        for &(slot, x, y, deg, scale) in &nums {
            let (ref text, size, color) = specs[slot];
            gfx::transformed(x, y, deg, scale, scale, || {
                bold_number(text, 0.0, 0.0, size, color);
            });
        }
    }
    if r.lean.abs() > 0.05 {
        let dir = if r.lean > 0.0 { "→" } else { "←" };
        let s = 1.0 + 0.1 * (app.t * 8.0).sin();
        gfx::transformed(320.0, 120.0, 0.0, s, s, || {
            gfx::text_outlined(dir, 0.0, -22.0, 44.0, rgb(0x9FD8FF), INK, 3.0, Align::Center);
        });
    }
    // Coins fly from the visitor into the money.
    for c in &app.coins {
        if c.t < 0.0 {
            continue;
        }
        let k = gfx::ease_out(c.t / crate::app::COIN_S);
        let x = c.from.0 + (money_at.0 - c.from.0) * k;
        let y = c.from.1 + (money_at.1 - c.from.1) * k - (k * PI).sin() * 50.0;
        coin(x, y, 7.0 * (1.0 - 0.3 * k), (c.t * 14.0).sin());
    }
    app.fx.draw_world();
}

fn food_cards(app: &App, r: &Round) {
    let top = gfx::edges().1 + 12.0;
    let reach = r.reachable().map(|i| r.plates[i].id);
    // Collect visible cards once so all ShapeAtlas card frames/bars batch before portrait blits.
    struct Item {
        x: f32,
        y: f32,
        a: f32,
        sx: f32,
        grey: f32,
        near: bool,
        golden: bool,
        dish: usize,
        left: f32,
        seen: bool,
        gone: bool,
    }
    let mut items: Vec<Item> = Vec::with_capacity(FOOD_CARDS);
    for c in &app.food {
        if c.slot >= FOOD_CARDS || c.x.is_nan() {
            continue;
        }
        let age = ((app.t - c.born) / 0.35).clamp(0.0, 1.0);
        let mut y = top - (1.0 - gfx::ease_back(age)) * 80.0;
        let mut x = c.x;
        let (mut a, mut sx, mut grey) = (1.0, 1.0, 0.0);
        match c.gone {
            Some((at, eaten)) => {
                let g = ((app.t - at) / 0.4).clamp(0.0, 1.0);
                a = 1.0 - g;
                if eaten {
                    sx = (1.0 - g * 2.0).abs();
                    y -= 14.0 * g;
                } else {
                    y += 30.0 * g * g;
                    grey = 1.0;
                }
            }
            None if c.left < 0.25 => {
                let k = 1.0 - c.left / 0.25;
                x += (app.t * 40.0).sin() * 1.6 * k;
            }
            None => {}
        }
        let near = reach == Some(c.id) && c.gone.is_none();
        if near {
            y += 6.0;
        }
        items.push(Item {
            x,
            y,
            a,
            sx,
            grey,
            near,
            golden: c.dish == GOLDEN,
            dish: c.dish,
            left: c.left,
            seen: c.seen,
            gone: c.gone.is_some(),
        });
    }
    // Pass 1: all card glows, shadows, faces, bars, and price pills in one ShapeAtlas batch.
    for it in &items {
        if it.near {
            gfx::glow(it.x + CARD_W / 2.0, it.y + CARD_H / 2.0, 56.0, fade(GOLD, 0.45));
        }
        gfx::transformed(it.x + CARD_W / 2.0, it.y + CARD_H / 2.0, 0.0, it.sx, 1.0, || {
            let (x, y, w, h) = (-CARD_W / 2.0, -CARD_H / 2.0, CARD_W, CARD_H);
            rrect(x + 2.0, y + 4.0, w, h, 9.0, fade(INK, 0.35 * it.a));
            let face = if it.golden { rgb(0xFFE9A8) } else { PAPER };
            rrect(x, y, w, h, 9.0, fade(mix(face, rgb(0x9A968E), it.grey), it.a));
            let bar = if it.left > 0.5 { MINT } else if it.left > 0.25 { MUSTARD } else { RED };
            rrect(x + 5.0, y + 5.0, w - 10.0, 6.0, 3.0, fade(INK, 0.18 * it.a));
            if !it.gone {
                rrect(x + 5.0, y + 5.0, ((w - 10.0) * it.left).max(6.0), 6.0, 3.0, fade(bar, it.a));
            }
            rrect(x + 9.0, y + h - 9.0, w - 18.0, 5.0, 2.5, fade(rgb(DISHES[it.dish].hue.plate()), it.a));
            if it.golden || it.near {
                gfx::rrect_lines(x, y, w, h, 9.0, 2.0, fade(if it.golden { rgb(0xD9A21B) } else { GOLD }, it.a));
            }
        });
    }
    // Pass 2: all seen dish portraits from the single Portraits atlas (one flush), then unseen '?'.
    for it in &items {
        if it.seen {
            gfx::transformed(it.x + CARD_W / 2.0, it.y + CARD_H / 2.0, 0.0, it.sx, 1.0, || {
                let (x, y, w) = (-CARD_W / 2.0, -CARD_H / 2.0, CARD_W);
                if let Some(p) = app.portraits.get(Art::Food(it.dish)) {
                    cards::blit(p, x + 3.0, y + 13.0, w - 6.0, (w - 6.0) * 176.0 / 192.0, fade(mix(WHITE, rgb(0x8A8A8A), it.grey), it.a));
                }
            });
        }
    }
    for it in &items {
        if !it.seen {
            gfx::transformed(it.x + CARD_W / 2.0, it.y + CARD_H / 2.0, 0.0, it.sx, 1.0, || {
                let y = -CARD_H / 2.0;
                gfx::text("?", 0.0, y + 22.0, 32.0, fade(INK, 0.5 * it.a), Align::Center);
            });
        }
    }
}

/// The sides of the two discs in the bottom left: cut like the coin, not round.
const SIDES: i32 = 10;
/// The band each disc shows its progress in, inside its rim.
const BAND: (f32, f32) = (DISC - 9.0, DISC - 2.0);

/// A disc in the HUD, like a thick ten-sided token: a shadow, a dark side
/// under it, a rim, a dark face and the empty band.
fn disc(x: f32, y: f32) {
    if blit_hud(SPR_DISC_BASE, x, y, 1.0) {
        return;
    }
    draw_disc_raw(x, y);
}

fn draw_disc_raw(x: f32, y: f32) {
    gfx::poly(x + 1.0, y + 8.0, SIDES, DISC, 0.0, fade(INK, 0.3));
    let mut k = 5.0;
    while k > 0.0 {
        gfx::poly(x, y + k, SIDES, DISC, 0.0, rgb(0x17121F));
        k -= 1.0;
    }
    gfx::poly(x, y, SIDES, DISC, 0.0, rgb(0x221B2E));
    gfx::poly(x, y, SIDES, DISC - 1.5, 0.0, rgb(0x3B3050));
    gfx::poly_ring(x, y, SIDES, BAND.0, BAND.1, 0.0, 0.0, 360.0, fade(CREAM, 0.12));
}

/// Light over a disc once its band is drawn: the band lit from the top left
/// and shaded to the bottom right, and a lip where the face sinks in.
fn disc_light(x: f32, y: f32) {
    if blit_hud(SPR_DISC_LIGHT, x, y, 1.0) {
        return;
    }
    draw_disc_light_raw(x, y);
}

fn draw_disc_light_raw(x: f32, y: f32) {
    let (r0, r1) = BAND;
    gfx::poly_ring(x, y, SIDES, r0, r1, 0.0, 150.0, 300.0, fade(WHITE, 0.22));
    gfx::poly_ring(x, y, SIDES, r0, r1, 0.0, 330.0, 480.0, fade(INK, 0.22));
    gfx::poly_ring(x, y, SIDES, r0 - 1.5, r0, 0.0, 0.0, 360.0, fade(INK, 0.55));
    gfx::poly_ring(x, y, SIDES, r0 - 4.0, r0 - 1.5, 0.0, 150.0, 300.0, fade(INK, 0.3));
    gfx::poly_ring(x, y, SIDES, r0 - 3.0, r0 - 1.5, 0.0, 330.0, 480.0, fade(WHITE, 0.1));
    gfx::circle(x - DISC * 0.6, y - DISC * 0.5, 1.6, fade(WHITE, 0.75));
}

/// A big chunky number centred on `(x, y)`: white with a thick brown
/// outline, a pale lower edge that gives it depth, and a drop under it.
fn bold_number(s: &str, x: f32, y: f32, size: f32, c: Color) {
    gfx::text_bold(s, x, y, size, c, fade(INK, 0.55), rgb(0x5A2E12), mix(c, rgb(0x9C8F86), 0.45));
}

/// A bubbly number: a white rim and a dark drop under it, like a sticker.
fn sticker_text(s: &str, x: f32, y: f32, size: f32, c: Color, align: Align) {
    gfx::text_sticker(s, x, y, size, c, fade(INK, 0.55), WHITE, INK, align);
}

/// How full the stomach is: a disc whose band fills green, then orange,
/// then red and beating past full, with the percentage in the middle.
fn belly_ring(app: &App, r: &Round, x: f32, y: f32) -> (usize, f32, f32, f32, f32) {
    let shown = app.shown_fullness;
    let danger = r.danger.is_some();
    let over = shown > RULES.capacity;
    let beat = if danger { 3.0 } else if over { 1.2 } else { 0.0 };
    let pulse = if beat > 0.0 { (0.5 + 0.5 * (app.t * beat * 2.0 * PI).sin()).powi(2) } else { 0.0 };
    let (x, y) = if danger { (x + (app.t * 47.0).sin() * 1.5, y + (app.t * 39.0).cos() * 1.2) } else { (x, y) };
    if over {
        gfx::glow(x, y, DISC * 2.4, fade(RED, 0.3 + 0.4 * pulse));
    }
    disc(x, y);
    let (r0, r1) = BAND;
    let arc = |a0: f32, a1: f32, ra: f32, rb: f32, c: Color| gfx::poly_ring(x, y, SIDES, ra, rb, 0.0, a0, a1, c);
    let k = (shown / RULES.capacity).clamp(0.0, 1.0);
    let col = if over { mix(RED, rgb(0xFF6B6B), pulse) } else { mix(rgb(0x6BD36B), rgb(0xFF9F43), k * k) };
    if k > 0.005 {
        arc(-90.0, -90.0 + 360.0 * k, r0, r1, col);
    }
    if over {
        let e = ((shown - RULES.capacity) / (RULES.red_line - RULES.capacity)).clamp(0.0, 1.0);
        arc(-90.0, -90.0 + 360.0 * e, r0 - 6.5, r0 - 3.0, rgb(0xFF4D5E));
    }
    if let Some(i) = r.reachable() {
        let p = &r.plates[i];
        if r.visible(p) {
            let add = r.fill_of(p.dish);
            let bad = r.fullness + add > RULES.red_line;
            let a = 0.35 + 0.25 * (app.t * 6.0).sin();
            let k1 = ((shown + add) / RULES.capacity).min(1.0);
            if k1 > k {
                arc(-90.0 + 360.0 * k, -90.0 + 360.0 * k1, r0, r1, fade(CREAM, a));
            }
            if bad {
                arc(0.0, 360.0, r0 - 6.5, r0 - 3.0, fade(RED, a));
            }
        }
    }
    disc_light(x, y);
    (0, x, y, 8.0, 1.0 + 0.08 * pulse)
}

/// The meal's tasks as segments of the band: the room's task fills as it
/// goes and each one done lights up, with how many are done in the middle;
/// all of them done turns it gold.
fn task_disc(app: &App, r: &Round, x: f32, y: f32) -> (usize, f32, f32, f32, f32) {
    let (now, target) = r.def().main.progress(&r.tally);
    let mut segs = vec![(r.main_state, (now / target.max(1e-3)).clamp(0.0, 1.0))];
    segs.extend(r.goal_state.iter().map(|s| (*s, 0.0)));
    let n = segs.len();
    let done = segs.iter().filter(|s| s.0 == State::Done).count();
    let all = done == n;
    let shine = 0.5 + 0.5 * (app.t * 3.0).sin();
    if all {
        gfx::glow(x, y, DISC * 2.4, fade(GOLD, 0.3 + 0.3 * shine));
    }
    disc(x, y);
    let span = 360.0 / n as f32;
    for (i, (st, k)) in segs.iter().enumerate() {
        let a0 = -90.0 + i as f32 * span + 4.0;
        let a1 = a0 + span - 8.0;
        let flash = app.task_flash.get(i).copied().unwrap_or(0.0);
        let (r0, r1) = (BAND.0 - flash * 2.0, BAND.1 + flash * 3.0);
        let arc = |b: f32, c: Color| gfx::poly_ring(x, y, SIDES, r0, r1, 0.0, a0, b, c);
        match st {
            State::Done => arc(a1, if all { mix(GOLD, rgb(0xFFF3C0), shine * 0.6) } else { MINT }),
            State::Failed => arc(a1, fade(RED, 0.6)),
            State::Open if *k > 0.0 => arc(a0 + (a1 - a0) * k, MUSTARD),
            State::Open => {}
        }
        if flash > 0.0 {
            let m = ((a0 + a1) / 2.0).to_radians();
            let c = if *st == State::Failed { RED } else { MINT };
            gfx::glow(x + m.cos() * DISC, y + m.sin() * DISC, 26.0 * flash + 8.0, fade(c, flash * 0.8));
        }
    }
    // The gaps between the tasks, cut through the band.
    for i in 0..n {
        let a = -90.0 + i as f32 * span;
        gfx::poly_ring(x, y, SIDES, BAND.0, BAND.1, 0.0, a - 4.0, a + 4.0, rgb(0x3B3050));
    }
    disc_light(x, y);
    (1, x, y, 5.0, 1.0)
}

/// A task's kind as a round sticker of radius `r`: lit while open or done,
/// grey and crossed out once failed, ticked once done.
pub fn goal_icon(g: &Goal, x: f32, y: f32, r: f32, st: State) {
    let kind = g.kind();
    let failed = st == State::Failed;
    let base = if failed { rgb(0x8A8494) } else { rgb(kind.color()) };
    gfx::circle(x + 0.8, y + 1.6, r + 1.6, fade(INK, 0.35));
    gfx::circle(x, y, r + 1.6, WHITE);
    gfx::circle(x, y, r, base);
    gfx::circle(x - r * 0.3, y - r * 0.35, r * 0.35, fade(WHITE, 0.35));
    let ink = INK;
    let u = r / 8.0;
    match kind {
        Kind::Quantity => {
            for k in 0..3 {
                let yy = y + 3.0 * u - k as f32 * 2.6 * u;
                gfx::rrect(x - 4.5 * u, yy - 1.0 * u, 9.0 * u, 2.2 * u, 1.1 * u, ink);
            }
        }
        Kind::Collect => {
            for (k, c) in [0xE4572E, 0xFFF4E0, 0xF2B134].iter().enumerate() {
                let a = (k as f32 * 120.0 - 90.0).to_radians();
                gfx::circle(x + a.cos() * 3.2 * u, y + a.sin() * 3.2 * u, 2.4 * u, ink);
                gfx::circle(x + a.cos() * 3.2 * u, y + a.sin() * 3.2 * u, 1.6 * u, rgb(*c));
            }
        }
        Kind::Order => {
            gfx::line(x - 4.5 * u, y, x + 3.0 * u, y, 1.8 * u, ink);
            gfx::tri((x + 5.0 * u, y), (x + 1.5 * u, y - 3.2 * u), (x + 1.5 * u, y + 3.2 * u), ink);
        }
        Kind::Restraint => {
            gfx::ring(x, y, 3.6 * u, 5.2 * u, 0.0, 360.0, ink);
            gfx::line(x - 3.4 * u, y - 3.4 * u, x + 3.4 * u, y + 3.4 * u, 1.6 * u, ink);
        }
        Kind::Efficiency => {
            gfx::tri((x + 1.5 * u, y - 5.5 * u), (x - 3.5 * u, y + 0.8 * u), (x + 0.2 * u, y + 0.8 * u), ink);
            gfx::tri((x - 1.5 * u, y + 5.5 * u), (x + 3.5 * u, y - 0.8 * u), (x - 0.2 * u, y - 0.8 * u), ink);
        }
        Kind::Timing => {
            gfx::ring(x, y, 3.8 * u, 5.2 * u, 0.0, 360.0, ink);
            gfx::line(x, y, x, y - 3.2 * u, 1.4 * u, ink);
            gfx::line(x, y, x + 2.4 * u, y, 1.4 * u, ink);
        }
        Kind::Precision => {
            gfx::ring(x, y, 3.8 * u, 5.2 * u, 0.0, 360.0, ink);
            gfx::circle(x, y, 1.8 * u, ink);
        }
        Kind::Risk => {
            gfx::circle(x, y + 1.8 * u, 3.4 * u, ink);
            gfx::tri((x - 3.3 * u, y + 1.2 * u), (x + 3.3 * u, y + 1.2 * u), (x + 0.6 * u, y - 5.8 * u), ink);
            gfx::circle(x, y + 2.4 * u, 1.6 * u, base);
        }
        Kind::Space => {
            for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                gfx::rrect(x + dx * 2.6 * u - 2.0 * u, y + dy * 2.6 * u - 2.0 * u, 4.0 * u, 4.0 * u, 1.0 * u, ink);
            }
        }
        Kind::Combo => {
            gfx::ring(x - 1.8 * u, y, 2.4 * u, 3.8 * u, 0.0, 360.0, ink);
            gfx::ring(x + 1.8 * u, y, 2.4 * u, 3.8 * u, 0.0, 360.0, ink);
        }
    }
    match st {
        State::Done => {
            gfx::circle(x + r * 0.75, y + r * 0.7, r * 0.5, WHITE);
            gfx::circle(x + r * 0.75, y + r * 0.7, r * 0.38, MINT);
            gfx::line(x + r * 0.55, y + r * 0.72, x + r * 0.7, y + r * 0.88, 1.6, WHITE);
            gfx::line(x + r * 0.7, y + r * 0.88, x + r * 0.98, y + r * 0.5, 1.6, WHITE);
        }
        State::Failed => {
            gfx::line(x - r * 0.7, y - r * 0.7, x + r * 0.7, y + r * 0.7, 2.2, RED);
            gfx::line(x + r * 0.7, y - r * 0.7, x - r * 0.7, y + r * 0.7, 2.2, RED);
        }
        State::Open => {}
    }
}

/// A thick twelve-sided gold coin of radius `r` at the origin: its edge
/// below, a rim, a bevel lit from the top left, a sunken face and a shine.
fn coin_face(r: f32) {
    let t = (r * 0.2).max(1.5);
    let mut k = t;
    while k > 0.0 {
        gfx::poly(0.0, k, 12, r, 15.0, rgb(0x8E5A08));
        k -= 1.0;
    }
    gfx::poly(0.0, 0.0, 12, r, 15.0, rgb(0xB87C10));
    gfx::poly(0.0, 0.0, 12, r - 1.6, 15.0, rgb(0xF4B832));
    let (b0, b1) = (r * 0.74, (r - 1.6) * 0.95);
    gfx::ring(0.0, 0.0, b0, b1, 150.0, 300.0, fade(rgb(0xFFF0A8), 0.75));
    gfx::ring(0.0, 0.0, b0, b1, 330.0, 480.0, fade(rgb(0xB9790E), 0.7));
    gfx::poly(0.0, 0.0, 12, r * 0.75, 15.0, rgb(0xC48612));
    gfx::poly(0.0, 0.9, 12, r * 0.71, 15.0, rgb(0xFFDB66));
    gfx::poly(0.0, 0.0, 12, r * 0.69, 15.0, rgb(0xF9C23A));
    gfx::ring(0.0, 0.0, r * 0.52, r * 0.62, 200.0, 250.0, fade(WHITE, 0.55));
    gfx::circle(-r * 0.62, -r * 0.5, r * 0.07, fade(WHITE, 0.8));
}

/// A small gold coin, `spin` from -1 to 1 squashing it as it turns.
fn coin(x: f32, y: f32, r: f32, spin: f32) {
    let sx = 0.35 + 0.65 * spin.abs();
    gfx::transformed(x, y, 0.0, sx, 1.0, || {
        if !blit_hud(SPR_COIN, 0.0, 0.0, r / COIN) {
            gfx::circle(1.0, r * 0.35 + 1.5, r, fade(INK, 0.3));
            coin_face(r);
        }
    });
}

/// What the meal has eaten, in money: the amount on a big gold coin, which
/// glows once it pays back the ticket.
fn money(app: &App, r: &Round, x: f32, y: f32) -> (usize, f32, f32, f32, f32) {
    let ticket = r.def().admission as f32;
    let shown = app.shown_score;
    let paid = shown >= ticket.max(1.0);
    let shine = 0.5 + 0.5 * (app.t * 4.0).sin();
    if paid {
        let a = 0.25 + 0.15 * shine + app.paid_flash * 0.4;
        gfx::glow(x, y, COIN * 2.2 + app.paid_flash * 40.0, fade(GOLD, a));
    }
    let bump = 1.0 + app.bump_score * 0.12 + app.paid_flash * 0.3;
    let coin_angle = -6.0;
    gfx::transformed(x, y, coin_angle, bump, bump, || {
        if !blit_hud(SPR_COIN, 0.0, 0.0, 1.0) {
            gfx::circle(1.5, COIN * 0.2 + 5.0, COIN, fade(INK, 0.3));
            coin_face(COIN);
        }
    });
    // The combo: a flame and its multiplier, burning down, over the coin.
    if r.combo >= 2 && r.combo_left() > 0.0 {
        let k = r.combo_left() / RULES.combo_window;
        let (fx, fy) = (x - 8.0, y - COIN - 18.0);
        let flick = (app.t * 18.0).sin() * 1.5;
        gfx::circle(fx, fy + 3.0, 7.0, rgb(0xFF6B2C));
        gfx::tri((fx - 7.0, fy + 2.0), (fx + 7.0, fy + 2.0), (fx + flick, fy - 13.0), rgb(0xFF6B2C));
        gfx::circle(fx, fy + 4.5, 4.0, rgb(0xFFD15C));
        gfx::tri((fx - 4.0, fy + 4.0), (fx + 4.0, fy + 4.0), (fx - flick * 0.6, fy - 5.0), rgb(0xFFD15C));
        let m = format!("{:.2}", r.multiplier());
        let s = format!("×{}", m.trim_end_matches('0').trim_end_matches('.'));
        gfx::text_outlined(&s, fx + 11.0, fy - 10.0, 17.0, BLUSH, INK, 2.0, Align::Left);
        rrect(fx + 12.0, fy + 9.0, 44.0 * k, 3.0, 1.5, fade(BLUSH, 0.85));
    }
    (2, x, y, 11.0, bump)
}

fn draw_clock_body_raw() {
    let rr = 32.0;
    let (edge, side, dark, light) = (rgb(0x46525F), rgb(0x5C6976), rgb(0x8795A3), rgb(0xB9C5D0));
    let face = rgb(0xF6F7F9);
    gfx::circle(1.5, 9.0, rr + 3.0, fade(INK, 0.3));
    // The ring on top, the stem and a button at the side, each with a
    // darker side under it.
    let knob = |dy: f32, c: Color, c2: Color| {
        gfx::ring(0.0, -rr - 12.0 + dy, 4.0, 8.5, 0.0, 360.0, c);
        gfx::rrect(-5.5, -rr - 6.0 + dy, 11.0, 9.0, 3.0, c);
        gfx::ring(0.0, -rr - 12.0 + dy, 5.3, 7.3, 0.0, 360.0, c2);
        gfx::rrect(-3.8, -rr - 4.5 + dy, 7.6, 5.5, 2.0, c2);
    };
    knob(2.0, edge, side);
    knob(0.0, edge, light);
    for (dy, c, c2) in [(2.0, edge, side), (0.0, edge, light)] {
        gfx::transformed(0.0, dy, -42.0, 1.0, 1.0, || {
            gfx::rrect(-7.0, -rr - 8.0, 14.0, 11.0, 3.5, c);
            gfx::rrect(-5.2, -rr - 6.5, 10.4, 7.5, 2.5, c2);
        });
    }
    // The case: its side, a dark rim, and steel lit from the top left.
    gfx::circle(0.0, 5.0, rr + 2.0, side);
    gfx::circle(0.0, 5.0, rr + 2.0, fade(edge, 0.5));
    gfx::circle(0.0, 0.0, rr + 2.0, edge);
    gfx::circle(0.0, 0.0, rr, dark);
    gfx::circle(-2.0, -2.5, rr - 2.5, light);
    gfx::ring(0.0, 0.0, rr - 5.0, rr - 2.5, 200.0, 320.0, fade(WHITE, 0.55));
    // The dial, sunk into the case.
    let fr = rr * 0.74;
    gfx::circle(0.0, 0.0, fr + 2.0, rgb(0x5E6C7A));
    gfx::circle(0.0, 0.0, fr, face);
    gfx::ring(0.0, 0.0, fr - 3.0, fr, 190.0, 350.0, fade(INK, 0.16));
    for i in 0..12 {
        let a = (i as f32 * 30.0).to_radians();
        let (c, s) = (a.cos(), a.sin());
        gfx::line(c * fr * 0.78, s * fr * 0.78, c * fr * 0.92, s * fr * 0.92, 1.6, rgb(0xAEB8C2));
    }
    gfx::ring(0.0, 0.0, fr * 0.55, fr * 0.72, 210.0, 255.0, fade(WHITE, 0.7));
}

/// The time left: a chunky steel stopwatch in the bottom right with the
/// minutes and seconds written across it.
fn clock(app: &App, r: &Round) -> (usize, f32, f32, f32, f32) {
    let (_, _, er, eb) = gfx::edges();
    let (x, y) = (er - 54.0, eb - 50.0);
    let d = r.def();
    let left = r.time_left();
    let late = left < 10.0 && left > 0.0;
    let tick = if late { (1.0 - left.fract()).powi(3) } else { 0.0 };
    let s = 1.0 + 0.12 * tick;
    let rr = 32.0;
    gfx::transformed(x, y, 0.0, s, s, || {
        if !blit_hud(SPR_CLOCK, 0.0, 0.0, 1.0) {
            draw_clock_body_raw();
        }
        if late && tick > 0.01 {
            gfx::circle(0.0, 0.0, rr * 0.74, fade(rgb(0xFF5A5A), 0.32 * tick));
        }
    });
    let ds = 1.0 + 0.2 * tick;
    // When the next golden plate comes, if the task or an open side goal wants one.
    let wants_golden = matches!(d.main, Goal::Golden { .. })
        || r.goals.iter().zip(&r.goal_state).any(|(g, s)| matches!(g, Goal::GoldenAny(_)) && *s == State::Open);
    if let Some(g) = r.next_golden() {
        if wants_golden && g - r.t < 30.0 {
            let (cx, cy) = (x, y - rr - 38.0);
            let b = 1.0 + 0.15 * (app.t * 6.0).sin().max(0.0);
            gfx::glow(cx, cy, 26.0, fade(GOLD, 0.35));
            coin(cx - 10.0, cy, 9.0 * b, 1.0);
            let secs = format!("{:.0}", (g - r.t).max(0.0).ceil());
            gfx::text_outlined(&secs, cx + 2.0, cy - 10.0, 18.0, GOLD, INK, 2.0, Align::Left);
        }
    }
    (3, x, y + 6.0, -5.0, ds)
}

/// The pause screen's panel on the canvas: x, y, width, height.
const PAUSE: (f32, f32, f32, f32) = (22.0, 18.0, 596.0, 444.0);
/// The width of its menu column on the right.
const PAUSE_MENU_W: f32 = 150.0;

/// The pause screen: on the left the main task with its progress and how to
/// do it, then the side goals with a hint each; on the right the menu.
fn pause(app: &App, sel: usize) {
    let Some(round) = &app.round else { return };
    let lang = app.lang;
    cover(fade(INK, 0.6));
    let (px, py, pw, ph) = PAUSE;
    ui::panel(px, py, pw, ph);
    let (lx, lw) = (px + 20.0, pw - 60.0 - PAUSE_MENU_W);
    let (rx, rw) = (px + pw - 20.0 - PAUSE_MENU_W, PAUSE_MENU_W);
    let title = gfx::text(app.tr(tx::PAUSED), lx, py + 10.0, 26.0, CREAM, Align::Left);
    let room = format!("{} · {}", tx::fill(app.tr(tx::ROOM), round.level + 1), round.def().name.get(lang));
    gfx::text(&room, lx + title + 12.0, py + 21.0, 15.0, MUSTARD, Align::Left);

    let main = &round.def().main;
    let main_state = round.main_state;
    // A rule that binds the whole meal keeps its hint once the score is reached.
    let settled = main_state == State::Done && !matches!(main, Goal::NoRepeat { .. });
    let (prefix, rest, accent) = if settled {
        (app.tr(tx::TASK_DONE), app.tr(tx::TASK_DONE_HOW).to_string(), MINT)
    } else {
        (app.tr(tx::HOW), main.how(lang), MUSTARD)
    };
    let how = format!("{prefix}  {rest}");
    let sides: Vec<(Goal, State)> = round.goals.iter().copied().zip(round.goal_state.iter().copied()).collect();
    let side_hints: Vec<String> = sides.iter().map(|(g, _)| g.how(lang)).collect();
    let (bx, by, bw) = (lx, py + 66.0, lw);
    // Hint sizes and line heights for the main task and the side goals, a
    // step smaller when the longest hints would not fit the panel.
    let fit = [(13.0, 19.0, 12.0, 16.0), (12.0, 17.0, 11.0, 14.0)]
        .into_iter()
        .map(|(hs, hl, ss, sl)| {
            let main_lines = gfx::wrap(&how, bw - 24.0, hs);
            let side_lines: Vec<Vec<String>> = side_hints.iter().map(|h| gfx::wrap(h, lw - 23.0, ss)).collect();
            let box_h = 78.0 + main_lines.len() as f32 * hl + 10.0;
            let bottom = by + box_h + 38.0 + side_lines.iter().map(|l| 29.0 + l.len() as f32 * sl).sum::<f32>();
            (hs, hl, ss, sl, main_lines, side_lines, box_h, bottom)
        })
        .collect::<Vec<_>>();
    let pick = fit.iter().position(|f| f.7 <= py + ph - 6.0).unwrap_or(fit.len() - 1);
    let (hs, hl, ss, sl, main_lines, side_lines, box_h, _) = &fit[pick];

    // The main task: what it is, how far along, how to do it.
    gfx::text(app.tr(tx::MAIN_TASK), lx, py + 47.0, 12.0, fade(CREAM, 0.6), Align::Left);
    rrect(bx, by, bw, *box_h, 12.0, fade(CREAM, 0.07));
    let done = main_state == State::Done;
    gfx::rrect_lines(
        bx,
        by,
        bw,
        *box_h,
        12.0,
        if done { 2.0 } else { 1.5 },
        if done { fade(MINT, 0.75) } else { fade(CREAM, 0.14) },
    );
    goal_icon(main, bx + 22.0, by + 22.0, 10.0, main_state);
    let label = main.text(lang);
    let size = 18.0 * ((bw - 50.0) / gfx::measure(&label, 18.0)).min(1.0);
    gfx::text(&label, bx + 40.0, by + 22.0 - size * 0.62, size, CREAM, Align::Left);
    task_meter(app, round, bx + 12.0, by + 56.0, bw - 24.0);
    for (i, line) in main_lines.iter().enumerate() {
        let y = by + 76.0 + i as f32 * hl;
        let mut x = bx + 12.0;
        let mut line = line.as_str();
        if i == 0 {
            if let Some(after) = line.strip_prefix(prefix) {
                x += gfx::text(prefix, x, y, *hs, accent, Align::Left) + 6.0;
                line = after.trim_start();
            }
        }
        gfx::text(line, x, y, *hs, fade(CREAM, 0.92), Align::Left);
    }

    // The side goals, each with its count and a hint.
    let mut y = by + box_h + 12.0;
    let heading = format!("{} · {}", app.tr(tx::SIDE_GOALS), tx::fill(app.tr(tx::EACH_GOAL), RULES.bonus));
    gfx::text(&heading, lx, y, 12.0, fade(CREAM, 0.6), Align::Left);
    y += 35.0;
    for ((goal, state), lines) in sides.iter().zip(side_lines) {
        let failed = *state == State::Failed;
        goal_line(app, goal, *state, Some(&round.tally), lx, y, lw, if failed { fade(CREAM, 0.5) } else { CREAM });
        if failed {
            let w = gfx::measure(&goal.text(lang), 15.0).min(lw - 80.0);
            gfx::line(lx + 23.0, y + 1.0, lx + 23.0 + w, y + 1.0, 1.6, fade(RED, 0.9));
        }
        for (i, line) in lines.iter().enumerate() {
            gfx::text(line, lx + 23.0, y + 11.0 + i as f32 * sl, *ss, fade(CREAM, 0.66), Align::Left);
        }
        y += 29.0 + lines.len() as f32 * sl;
    }

    // The menu on the right.
    let items = app.pause_items();
    let resume = tx::fill(app.tr(tx::RESUME_HINT), app.labels[1]);
    let quit = app.tr(tx::QUIT_HINT);
    let labels: Vec<&str> = items.iter().map(|t| t.get(lang)).collect();
    gfx::ui_glyphs(labels.iter().copied().chain([resume.as_str(), quit]));
    for (index, label) in labels.iter().enumerate() {
        let y = by + index as f32 * 42.0;
        let size = 17.0 * ((rw - 18.0) / gfx::measure(label, 17.0)).min(1.0);
        if index == sel {
            gfx::ui_rrect(rx, y, rw, 34.0, 17.0, MUSTARD);
        }
        gfx::ui_text(
            label,
            rx + rw / 2.0,
            y + 17.0 - size * 0.62,
            size,
            if index == sel { INK } else { CREAM },
            Align::Center,
        );
    }
    gfx::ui_text(&resume, rx + rw / 2.0, py + ph - 52.0, 13.0, fade(CREAM, 0.75), Align::Center);
    gfx::ui_text(quit, rx + rw / 2.0, py + ph - 32.0, 13.0, fade(CREAM, 0.75), Align::Center);
}

/// A small mint tick on a white disc, for what is done.
fn tick(x: f32, y: f32) {
    gfx::circle(x, y, 6.0, WHITE);
    gfx::circle(x, y, 4.6, MINT);
    gfx::line(x - 2.4, y + 0.2, x - 0.6, y + 2.0, 1.6, WHITE);
    gfx::line(x - 0.6, y + 2.0, x + 2.6, y - 2.0, 1.6, WHITE);
}

/// The main task's progress along a row centred on `y`, from `x` and `w`
/// wide, in the form that suits it: the sushi still to eat, the colours in
/// order, the plates left, the golden coins, the dish just eaten, the
/// fullness ruler or the seconds above the red line; a bar otherwise.
fn task_meter(app: &App, r: &Round, x: f32, y: f32, w: f32) {
    let goal = &r.def().main;
    let t = &r.tally;
    let lang = app.lang;
    let done = r.main_state == State::Done;
    let ink = if done { MINT } else { MUSTARD };
    let count = |s: &str, at: f32, align: Align| gfx::text(s, at, y - 9.0, 16.0, ink, align);
    let fraction = |now: f32, of: f32| format!("{:.0}/{of:.0}", now.min(of).floor());
    let tally = goal.tally_text(t, lang).unwrap_or_default();
    let thumb = |d: usize, at: f32, tint: Color| {
        if let Some(p) = app.portraits.get(Art::Food(d)) {
            cards::blit(p, at, y - 15.0, 33.0, 30.0, tint);
        }
    };
    let (now, target) = goal.progress(t);
    match *goal {
        Goal::Collect => {
            for (d, &n) in t.eaten.iter().enumerate().take(EVERYDAY) {
                let at = x + d as f32 * 38.0;
                let eaten = n > 0;
                thumb(d, at, if eaten { WHITE } else { fade(rgb(0x8A8494), 0.45) });
                if eaten {
                    tick(at + 29.0, y + 10.0);
                }
            }
            count(&tally, x + EVERYDAY as f32 * 38.0 + 6.0, Align::Left);
        }
        Goal::Sequence(n) => {
            let step = if t.seq >= n * 3 { 3 } else { t.seq % 3 };
            let pulse = 0.5 + 0.5 * (app.t * 6.0).sin();
            for (i, hue) in SEQUENCE.iter().enumerate() {
                let (cx, cy) = (x + 12.0 + i as f32 * 48.0, y - 4.0);
                if i > 0 {
                    gfx::text("→", cx - 24.0, cy - 9.0, 15.0, fade(CREAM, 0.5), Align::Center);
                }
                if i as u32 == step {
                    gfx::circle(cx, cy, 14.5 + 2.0 * pulse, fade(MUSTARD, 0.35 + 0.35 * pulse));
                    gfx::text(app.tr(tx::NEXT), cx, cy + 13.0, 10.0, MUSTARD, Align::Center);
                }
                gfx::circle(cx, cy + 1.5, 11.0, fade(INK, 0.35));
                gfx::circle(cx, cy, 11.0, rgb(hue.plate()));
                gfx::ring(cx, cy, 6.0, 7.5, 0.0, 360.0, fade(INK, 0.15));
                if (i as u32) < step {
                    tick(cx + 8.0, cy + 7.0);
                }
            }
            count(&tally, x + w, Align::Right);
        }
        Goal::Efficiency { plates, .. } => {
            ui::bar(x, y - 5.0, 104.0, 10.0, now / target, ink);
            count(&fraction(now, target), x + 112.0, Align::Left);
            let used = count(&tally, x + w, Align::Right);
            let pips = x + w - used - 8.0 - plates as f32 * 10.0;
            for i in 0..plates {
                let cx = pips + i as f32 * 10.0 + 4.0;
                if i < t.plates {
                    gfx::circle(cx, y, 4.0, CREAM);
                } else {
                    gfx::ring(cx, y, 2.6, 4.0, 0.0, 360.0, fade(CREAM, 0.55));
                }
            }
        }
        Goal::Golden { count: n, .. } => {
            for i in 0..n {
                let cx = x + 10.0 + i as f32 * 24.0;
                if i < t.golden_quick {
                    coin(cx, y, 9.0, 1.0);
                } else {
                    gfx::ring(cx, y, 7.6, 9.0, 0.0, 360.0, fade(CREAM, 0.4));
                }
            }
            count(&tally, x + n as f32 * 24.0 + 6.0, Align::Left);
            if let Some(g) = r.next_golden().filter(|_| !done) {
                let secs = (g - r.t).max(0.0).ceil();
                gfx::text(&tx::fill(app.tr(tx::NEXT_GOLDEN), secs), x + w, y - 8.0, 14.0, GOLD, Align::Right);
            }
        }
        Goal::NoRepeat { .. } => {
            ui::bar(x, y - 5.0, 130.0, 10.0, now / target, ink);
            count(&fraction(now, target), x + 138.0, Align::Left);
            if let Some(d) = r.last_dish() {
                let at = x + w - 33.0;
                thumb(d, at, WHITE);
                gfx::line(at - 1.0, y + 9.0, at + 34.0, y - 9.0, 5.0, WHITE);
                gfx::line(at - 1.0, y + 9.0, at + 34.0, y - 9.0, 3.0, INK);
                gfx::text(app.tr(tx::JUST_ATE), at - 6.0, y - 7.0, 13.0, fade(CREAM, 0.8), Align::Right);
            }
        }
        Goal::Precision { lo, hi, .. } => {
            let (rw, top) = (200.0, RULES.red_line);
            let at = |pct: f32| x + rw * (pct / top).clamp(0.0, 1.0);
            rrect(x, y - 5.0, rw, 10.0, 5.0, fade(INK, 0.55));
            rrect(x, y - 5.0, (at(r.fullness) - x).max(10.0), 10.0, 5.0, fade(MUSTARD, 0.7));
            rrect(at(lo), y - 7.0, at(hi) - at(lo), 14.0, 3.0, fade(MINT, 0.85));
            gfx::rect(x + rw - 1.0, y - 8.0, 2.0, 16.0, RED);
            let m = at(r.fullness);
            gfx::tri((m - 5.0, y - 15.0), (m + 5.0, y - 15.0), (m, y - 8.0), CREAM);
            gfx::text(&format!("{:.0}%", r.fullness), x + rw + 8.0, y - 9.0, 16.0, CREAM, Align::Left);
            count(&tally, x + w, Align::Right);
        }
        Goal::Risk { secs, score } => {
            // Two meters side by side; their bars share what the labels and counts leave of `w`.
            let (red_line, points) = (app.tr(tx::RED_LINE), app.tr(tx::POINTS));
            let ok = t.score >= score;
            let scored = fraction(t.score as f32, score as f32);
            let scored_w = gfx::measure(&scored, 16.0);
            let words = gfx::measure(red_line, 12.0) + gfx::measure(&tally, 16.0) + gfx::measure(points, 12.0) + scored_w;
            let bar_w = ((w - words - 38.0) / 2.0).clamp(16.0, 64.0);
            let mut at = x;
            at += gfx::text(red_line, at, y - 7.0, 12.0, fade(CREAM, 0.7), Align::Left) + 6.0;
            ui::bar(at, y - 5.0, bar_w, 10.0, t.red_secs / secs, RED);
            at += bar_w + 6.0;
            at += count(&tally, at, Align::Left) + 14.0;
            at += gfx::text(points, at, y - 7.0, 12.0, fade(CREAM, 0.7), Align::Left) + 6.0;
            ui::bar(at, y - 5.0, bar_w, 10.0, t.score as f32 / score as f32, if ok { MINT } else { MUSTARD });
            let end = (at + bar_w + 6.0).min(x + w - scored_w);
            gfx::text(&scored, end, y - 9.0, 16.0, if ok { MINT } else { MUSTARD }, Align::Left);
        }
        _ => {
            let label = if tally.is_empty() { fraction(now, target) } else { tally };
            let used = gfx::measure(&label, 16.0);
            ui::bar(x, y - 5.0, (w - used - 10.0).min(200.0), 10.0, now / target.max(1e-3), ink);
            count(&label, x + (w - used - 10.0).min(200.0) + 8.0, Align::Left);
        }
    }
}

// ---- The bill ----------------------------------------------------------------

/// The size of the rack's cards and how many fit in a row, for `n` new cards.
pub fn rack_layout(n: usize) -> (f32, f32, usize) {
    if n <= 4 {
        (68.0, 96.0, 4)
    } else if n <= 10 {
        (54.0, 76.0, 5)
    } else {
        (44.0, 62.0, 6)
    }
}

/// Where card `i` of `n` new cards sits in the rack: its top left.
pub fn rack_slot(i: usize, n: usize) -> (f32, f32) {
    let (w, h, per_row) = rack_layout(n);
    let gap = 6.0;
    let in_row = n.min(per_row);
    let total = in_row as f32 * w + (in_row.max(1) - 1) as f32 * gap;
    let x0 = 478.0 - total / 2.0;
    let (row, col) = (i / per_row, i % per_row);
    (x0 + col as f32 * (w + gap), 244.0 + row as f32 * (h + 8.0))
}

fn result(app: &App) {
    let Some(s) = &app.summary else { return };
    let lang = app.lang;
    if !VIEW_OVERLAY_DONE.get() {
        cover(fade(INK, 0.45));
    }
    // The receipt on the left.
    let (x, y, w, h) = (24.0, 20.0, 290.0, 410.0);
    let slide = ease_out(s.t * 2.5);
    let y = y - (1.0 - slide) * 300.0;
    rrect(x + 3.0, y + 5.0, w, h, 6.0, fade(INK, 0.4));
    rrect(x, y, w, h, 6.0, PAPER);
    for k in 0..19 {
        gfx::tri((x + k as f32 * 15.3, y + h), (x + k as f32 * 15.3 + 15.3, y + h), (x + k as f32 * 15.3 + 7.6, y + h + 7.0), PAPER);
    }
    let d = &LEVELS[s.level];
    gfx::text(app.tr(tx::BILL), x + w / 2.0, y + 10.0, 22.0, INK, Align::Center);
    gfx::text(&format!("{} · {} · {}", RESTAURANTS[0].name.get(lang), tx::fill(app.tr(tx::ROOM), s.level + 1), d.name.get(lang)), x + w / 2.0, y + 38.0, 14.0, fade(INK, 0.6), Align::Center);
    let mut yy = y + 64.0;
    let line = |yy: f32, a: &str, b: String, c: Color| {
        gfx::text(a, x + 18.0, yy, 16.0, fade(INK, 0.85), Align::Left);
        gfx::text(&b, x + w - 18.0, yy, 16.0, c, Align::Right);
    };
    line(yy, app.tr(tx::ADMISSION), format!("-{}", d.admission), fade(INK, 0.6));
    yy += 24.0;
    line(yy, app.tr(tx::FOOD), format!("{}  ({} {})", s.food, s.plates, app.tr(tx::PLATES)), INK);
    yy += 24.0;
    line(yy, app.tr(tx::COMBO_BONUS), format!("+{}", s.combo_bonus), BLUSH);
    yy += 24.0;
    line(yy, app.tr(tx::PEAK), format!("{:.0}%", s.peak), if s.peak > RULES.red_line { RED } else { fade(INK, 0.7) });
    yy += 24.0;
    gfx::text(app.tr(tx::GOALS), x + 18.0, yy, 16.0, fade(INK, 0.85), Align::Left);
    yy += 22.0;
    for (g, st) in &s.goals {
        ui::mark(x + 28.0, yy + 8.0, 7.0, Some(*st == State::Done));
        gfx::text(&g.text(lang), x + 42.0, yy, 14.0, fade(INK, 0.8), Align::Left);
        if *st == State::Done {
            gfx::text(&format!("+{}", RULES.bonus), x + w - 18.0, yy, 14.0, rgb(0x2F8F83), Align::Right);
        }
        yy += 20.0;
    }
    if s.goals.is_empty() || s.bonus == 0 {
        yy += 0.0;
    }
    yy += 6.0;
    for k in 0..26 {
        gfx::rect(x + 14.0 + k as f32 * 10.0, yy, 6.0, 2.0, fade(INK, 0.3));
    }
    yy += 10.0;
    gfx::text(app.tr(tx::TOTAL), x + 18.0, yy + 6.0, 20.0, INK, Align::Left);
    gfx::text(&format!("{}", s.score), x + w - 18.0, yy, 34.0, if s.outcome.won() { TOMATO } else { fade(INK, 0.5) }, Align::Right);
    if s.outcome == Outcome::Hospital {
        gfx::text(app.tr(tx::VOID), x + w / 2.0, yy + 42.0, 14.0, RED, Align::Center);
    } else if s.outcome.won() && s.best_before.is_none_or(|b| s.score > b) && s.t > 1.0 {
        gfx::text(app.tr(tx::NEW_BEST), x + w - 18.0, yy + 40.0, 16.0, rgb(0x2F8F83), Align::Right);
    }
    // The stamp.
    let stamp = match s.outcome {
        Outcome::Success => (tx::STAMP_WIN, rgb(0x2F8F83)),
        Outcome::Closed => (tx::STAMP_CLOSED, rgb(0x8A8A8A)),
        Outcome::Broke => (tx::STAMP_BROKE, TOMATO),
        Outcome::Hospital => (tx::STAMP_HOSPITAL, RED),
    };
    let k = ((s.t - 0.5) * 4.0).clamp(0.0, 1.0);
    if k > 0.0 {
        let sc = 1.0 + (1.0 - ease_back(k)) * 1.2;
        gfx::transformed(x + w - 70.0, y + h - 60.0, -14.0, sc, sc, || {
            let label = stamp.0.get(lang);
            let sw = gfx::measure(label, 22.0) + 24.0;
            gfx::rrect_lines(-sw / 2.0, -20.0, sw, 40.0, 8.0, 3.0, fade(stamp.1, k));
            gfx::text(label, 0.0, -13.0, 22.0, fade(stamp.1, k), Align::Center);
        });
    }

    // Stars on the right.
    rrect(340.0, 24.0, 276.0, 76.0, 14.0, fade(INK, 0.6));
    for i in 0..3 {
        let at = 0.6 + i as f32 * 0.3;
        let k = ((s.t - at) * 4.0).clamp(0.0, 1.0);
        let on = (i as u32) < s.stars;
        let r = 22.0 * if on { ease_back(k).max(0.3) } else { 1.0 };
        ui::star(410.0 + i as f32 * 68.0, 62.0, r, if on { k } else { 0.0 }, GOLD, fade(CREAM, 0.2));
    }
    for (i, &hi) in s.new_heroes.iter().enumerate() {
        let label = tx::fill(app.tr(tx::NEW_HERO), HEROES[hi].name.get(lang));
        rrect(340.0, 108.0 + i as f32 * 30.0, 276.0, 26.0, 13.0, rgb(HEROES[hi].accent));
        gfx::text(&label, 478.0, 112.0 + i as f32 * 30.0, 16.0, INK, Align::Center);
    }

    // New cards on the right, turning over one by one.
    let ny = 214.0;
    gfx::text(app.tr(tx::NEW_CARDS), 478.0, ny, 18.0, CREAM, Align::Center);
    if s.new_cards.is_empty() {
        gfx::text(app.tr(tx::NO_NEW_CARDS), 478.0, ny + 60.0, 16.0, fade(CREAM, 0.7), Align::Center);
    }
    for (i, &ci) in s.new_cards.iter().enumerate() {
        let start = Summary::reveal_at(i);
        if s.t < start {
            continue;
        }
        let (cx, cy) = rack_slot(i, s.new_cards.len());
        let (cw, chh, _) = rack_layout(s.new_cards.len());
        let drop = ease_out((s.t - start) * 4.0);
        let k = ((s.t - start - 0.25) / 0.4).clamp(0.0, 1.0);
        let card = &CARDS[ci];
        cards::flipping(&app.gl, cx, cy - (1.0 - drop) * 40.0, cw, chh, card, app.portraits.get(card.art), lang, app.t, k);
    }
    if app.save.failed {
        gfx::text(app.tr(tx::SAVE_FAILED), 478.0, 420.0, 14.0, RED, Align::Center);
    }
    app.fx.draw_world();
    let [a, b, x] = app.labels;
    ui::prompts(&[(a, app.tr(tx::AGAIN)), (b, app.tr(tx::ROOMS)), (x, app.tr(tx::ALBUM))], true);
}

// ---- The album ---------------------------------------------------------------

fn album(app: &App) {
    let lang = app.lang;
    gfx::text_outlined(app.tr(tx::ALBUM_TITLE), 24.0, 14.0, 26.0, CREAM, INK, 2.5, Align::Left);
    let owned = CARDS.iter().filter(|c| app.save.has(c.id)).count();
    gfx::text(&format!("{owned}/{}", CARDS.len()), 616.0, 20.0, 18.0, fade(CREAM, 0.8), Align::Right);
    // The books, as tabs.
    let mut x = 24.0;
    for (bi, book) in BOOKS.iter().enumerate() {
        let n = CARDS.iter().filter(|c| c.book == *book).count();
        let got = CARDS.iter().filter(|c| c.book == *book && app.save.has(c.id)).count();
        let label = format!("{} {got}/{n}", book.name().get(lang));
        let w = gfx::measure(&label, 16.0) + 26.0;
        let sel = bi == app.album_book;
        rrect(x, 52.0, w, 30.0, 10.0, if sel { MUSTARD } else { fade(INK, 0.6) });
        gfx::text(&label, x + w / 2.0, 57.0, 16.0, if sel { INK } else { CREAM }, Align::Center);
        if app.save.book_done(*book) {
            ui::star(x + w - 4.0, 54.0, 7.0, 1.0, GOLD, GOLD);
        }
        x += w + 8.0;
    }
    let book = BOOKS[app.album_book];
    let done = app.save.book_done(book);
    let reward = if done { tx::fill(app.tr(tx::BOOK_DONE), BOOK_BONUS) } else { tx::fill(app.tr(tx::BOOK_REWARD), BOOK_BONUS) };
    gfx::text(&reward, 616.0, 58.0, 14.0, if done { GOLD } else { fade(CREAM, 0.6) }, Align::Right);
    let ids = app.book_cards();
    let cols = app.book_cols();
    let (cw, chh, gap) = match cols {
        8 => (66.0, 92.0, 8.0),
        6 => (88.0, 124.0, 12.0),
        _ => (104.0, 146.0, 20.0),
    };
    let total = cols as f32 * cw + (cols - 1) as f32 * gap;
    let x0 = 320.0 - total / 2.0;
    for (k, &ci) in ids.iter().enumerate() {
        let (col, row) = (k % cols, k / cols);
        let (x, y) = (x0 + col as f32 * (cw + gap), 100.0 + row as f32 * (chh + 16.0));
        let card = &CARDS[ci];
        let sel = k == app.album_sel;
        if sel {
            let p = 0.5 + 0.5 * (app.t * 4.0).sin();
            rrect(x - 5.0, y - 5.0, cw + 10.0, chh + 10.0, 12.0, fade(MUSTARD, 0.6 + 0.4 * p));
        }
        if app.save.has(card.id) {
            cards::face(&app.gl, x, y, cw, chh, card, app.portraits.get(card.art), lang, app.t);
        } else {
            cards::back(x, y, cw, chh, true);
        }
    }
    // The selected card's name and condition along the bottom.
    if let Some(&ci) = ids.get(app.album_sel) {
        let card = &CARDS[ci];
        let owned = app.save.has(card.id);
        let hidden = card.rarity == Rarity::Hidden && !owned;
        let name = if hidden { app.tr(tx::HIDDEN_NAME) } else { card.name.get(lang) };
        let cond = if hidden { app.tr(tx::HIDDEN_COND) } else { card.condition.get(lang) };
        ui::panel(24.0, 376.0, 592.0, 56.0);
        gfx::text(name, 38.0, 382.0, 18.0, CREAM, Align::Left);
        let rar = card.rarity.name().get(lang);
        gfx::text(rar, 600.0, 384.0, 14.0, MUSTARD, Align::Right);
        let c = if owned { cond.to_string() } else { format!("{} · {}", app.tr(tx::NOT_YET), cond) };
        gfx::text(&c, 38.0, 406.0, 14.0, fade(CREAM, 0.85), Align::Left);
    }
    if let (Some(ci), Some(t)) = (app.open_card(), app.album_open) {
        open_card(app, ci, t);
    } else {
        let [a, b, _] = app.labels;
        ui::prompts(&[(a, app.tr(tx::VIEW)), ("L1/R1", app.tr(tx::BOOK)), (b, app.tr(tx::BACK))], true);
    }
}

fn open_card(app: &App, ci: usize, t: f32) {
    let lang = app.lang;
    let k = ease_back((t * 4.0).min(1.0));
    cover(fade(rgb(0x14141C), 0.93 * k.min(1.0)));
    let card = &CARDS[ci];
    let owned = app.save.has(card.id);
    let (w, h) = (216.0, 300.0);
    let wobble = (t * 1.3).sin() * 3.0;
    gfx::transformed(200.0, 236.0, wobble * 0.5, k, k, || {
        if owned {
            cards::face(&app.gl, -w / 2.0, -h / 2.0, w, h, card, app.portraits.detail().or(app.portraits.get(card.art)), lang, app.t);
        } else {
            cards::back(-w / 2.0, -h / 2.0, w, h, true);
        }
    });
    let hidden = card.rarity == Rarity::Hidden && !owned;
    let name = if hidden { app.tr(tx::HIDDEN_NAME) } else { card.name.get(lang) };
    let cond = if hidden { app.tr(tx::HIDDEN_COND) } else { card.condition.get(lang) };
    let a = (t * 4.0).min(1.0);
    gfx::text(card.book.name().get(lang), 330.0, 120.0, 16.0, fade(MUSTARD, a), Align::Left);
    gfx::text(name, 330.0, 142.0, 28.0, fade(CREAM, a), Align::Left);
    let (edge, _) = (card.rarity, 0);
    let rar = edge.name().get(lang);
    rrect(330.0, 182.0, gfx::measure(rar, 15.0) + 18.0, 22.0, 11.0, fade(MUSTARD, a));
    gfx::text(rar, 339.0, 185.0, 15.0, INK, Align::Left);
    gfx::text_wrapped(cond, 330.0, 220.0, 280.0, 17.0, 22.0, fade(CREAM, 0.9 * a), Align::Left);
    if !owned {
        gfx::text(app.tr(tx::NOT_YET), 330.0, 290.0, 16.0, fade(rgb(0xFF8A80), a), Align::Left);
    }
    let [a_, b, _] = app.labels;
    ui::prompts(&[(a_, app.tr(tx::CLOSE)), (b, app.tr(tx::BACK))], true);
}

// ---- The stats panel ---------------------------------------------------------

fn stats(app: &App) {
    let s = &app.stats;
    let n = s.now;
    let r = app.round.as_ref().filter(|_| matches!(app.screen, Screen::Result));
    // A compact card in the top right, like a video player's stats for nerds.
    let w = 168.0;
    let (x, y) = (gfx::edges().2 - w - 10.0, gfx::edges().1 + 10.0);
    let h = if r.is_some() { 196.0 } else { 104.0 };
    rrect(x + 1.0, y + 3.0, w, h, 10.0, fade(INK, 0.25));
    rrect(x, y, w, h, 10.0, fade(rgb(0x14131F), 0.72));
    let ms = s.frame_ms();
    let fps = if ms > 0.0 { 1000.0 / ms } else { 0.0 };
    let line = |i: usize, label: &str, v: String| {
        let yy = y + 36.0 + i as f32 * 13.0;
        gfx::text(label, x + 8.0, yy, 10.0, fade(CREAM, 0.6), Align::Left);
        gfx::text(&v, x + w - 8.0, yy, 10.0, CREAM, Align::Right);
    };
    let good = if fps >= 30.0 { MINT } else if fps >= 20.0 { MUSTARD } else { RED };
    gfx::text(&format!("{fps:.0} FPS"), x + 8.0, y + 6.0, 15.0, good, Align::Left);
    gfx::text(&format!("{ms:.1} ms"), x + 8.0, y + 22.0, 10.0, fade(CREAM, 0.7), Align::Left);
    // The frame-time graph: a bar a frame, red past 33 ms.
    let gx = x + w - 8.0;
    for (i, f) in s.frames.iter().rev().take(44).enumerate() {
        let hh = (f / 50.0 * 22.0).clamp(1.0, 22.0);
        let c = if *f > 33.4 { RED } else if *f > 22.0 { MUSTARD } else { MINT };
        gfx::rect(gx - 2.0 - i as f32 * 2.0, y + 30.0 - hh, 1.5, hh, fade(c, 0.85));
    }
    let opt = |v: Option<f32>, unit: &str| v.map_or("—".to_string(), |v| format!("{v:.0}{unit}"));
    line(0, "CPU", format!("{} / {}", opt(n.cpu, "%"), opt(n.cpu_self, "%")));
    line(1, "MEM", format!("{} · free {}", opt(n.mem_self_mb, "M"), opt(n.mem_free_mb, "M")));
    let c = app.gl.last.get();
    let room = app.scene.as_ref().map_or(0, |s| s.tris);
    let _ = room;
    line(2, "GPU", format!("{} draws · {}k tris", c.draws, c.tris / 1000));
    let gl = match unsafe { ffi::rlGetVersion() } {
        v if v == ffi::rlGlVersion::RL_OPENGL_ES_30 as i32 => "GLES 3",
        v if v == ffi::rlGlVersion::RL_OPENGL_ES_20 as i32 => "GLES 2",
        v if v == ffi::rlGlVersion::RL_OPENGL_33 as i32 => "GL 3.3",
        _ => "GL",
    };
    line(3, "SOC", format!("{} · {} · {gl}", opt(n.temp_c, "°C"), opt(n.mhz, "MHz")));
    if let Some(r) = r {
        let hd = r.hero_def();
        let d = r.def();
        line(4, "ROOM", format!("{} · seed {}", d.id, app.save.meals));
        line(5, "HERO", format!("{} ×{:.2} stomach", hd.id, hd.stomach));
        line(6, "DIGEST/WALK", format!("{:.1}%/s · {:.0} cm/s", hd.digest, hd.walk));
        line(7, "FULL/RED", format!("{:.1}% · {:.1}s/{:.0}s", r.fullness, r.danger.unwrap_or(0.0), hd.hospital_s));
        line(8, "BELT", format!("{:.0} cm/s · {} plates", RULES.belt_speed, r.plates.len()));
        line(9, "SCORE", format!("{} + {} bonus · ×{:.2}", r.tally.score, r.bonus, r.multiplier()));
        line(10, "LEAN/DARK", format!("{:+.2} · {:.1}", r.lean, r.layout.dark));
    }
}
