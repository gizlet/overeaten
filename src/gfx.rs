//! Drawing on a 640×480 canvas scaled to the window, and text from atlases
//! that hold only the characters each size has drawn, each rasterized once.
//!
//! Everything is drawn in canvas pixels inside a `Camera2D` that scales and
//! letterboxes the canvas, so the R36S's panel draws it 1:1 and a desktop
//! window draws it larger and still sharp. Text atlases are rasterized at the
//! window's pixel size for each text size, so letters stay crisp too.
//!
//! Interface text can also be measured and drawn by rayui's painter on the
//! same canvas: one of its units is a canvas pixel, and its text is
//! rasterized at the window's pixels per canvas pixel.

use raylib_sys::{self as ffi, Camera2D, Color, Font, GlyphInfo, Image, Rectangle, Texture2D, Vector2};
use rayui::paint::Painter;
use rayui::platform::fonts::{Fonts as SharedFonts, Weight};
use rayui::theme::Theme;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::path::PathBuf;
use std::sync::OnceLock;

pub const W: f32 = 640.0;
pub const H: f32 = 480.0;

/// Noto Sans SC Bold, subset to GB2312 and Latin (SIL Open Font License).
static FONT: &[u8] = include_bytes!("../assets/fonts/NotoSansSC-Bold-subset.otf");

fn font_data() -> &'static [u8] {
    static SHARED: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    SHARED.get_or_init(|| {
        let directory = PathBuf::from(std::env::var_os("GIZLET_FONT_DIR")?);
        std::fs::read(directory.join("GizletSans-Bold.ttf")).ok()
    }).as_deref().unwrap_or(FONT)
}

pub const fn rgb(hex: u32) -> Color {
    Color { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8, a: 255 }
}

pub fn fade(c: Color, a: f32) -> Color {
    Color { a: (c.a as f32 * a.clamp(0.0, 1.0)) as u8, ..c }
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t) as u8;
    Color { r: l(a.r, b.r), g: l(a.g, b.g), b: l(a.b, b.b), a: l(a.a, b.a) }
}

pub fn v(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

pub fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Overshoots a little and settles: for things that pop in.
pub fn ease_back(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0) - 1.0;
    1.0 + t * t * (2.7 * t + 1.7)
}

// ---- The view ----------------------------------------------------------

#[derive(Clone, Copy)]
pub struct View {
    pub zoom: f32,
    pub ox: f32,
    pub oy: f32,
    /// Window pixels per canvas pixel, for text atlases.
    pub px: f32,
}

thread_local! {
    static FONTS: RefCell<Fonts> = RefCell::new(Fonts::default());
    static EDGES: std::cell::Cell<(f32, f32, f32, f32)> = const { std::cell::Cell::new((0.0, 0.0, W, H)) };
    static PAINTER: RefCell<Option<Painter>> = const { RefCell::new(None) };
    static SHAPES: RefCell<Option<Texture2D>> = const { RefCell::new(None) };
    static DOTS: RefCell<Option<Texture2D>> = const { RefCell::new(None) };
}

/// The window's edges in canvas pixels this frame, as (left, top, right,
/// bottom): wider than the canvas when the window is wider than 4:3.
pub fn edges() -> (f32, f32, f32, f32) {
    EDGES.with(|e| e.get())
}

/// The drawing area and window pixels per drawing unit. On macOS a high-DPI
/// window draws in framebuffer pixels; elsewhere raylib scales points itself.
fn surface() -> (f32, f32, f32) {
    unsafe {
        if cfg!(target_os = "macos") {
            (ffi::GetRenderWidth() as f32, ffi::GetRenderHeight() as f32, 1.0)
        } else {
            (ffi::GetScreenWidth() as f32, ffi::GetScreenHeight() as f32, ffi::GetWindowScaleDPI().x.max(1.0))
        }
    }
}

/// Computes this frame's view and releases text textures from the previous frame.
pub fn begin_frame() -> View {
    let (sw, sh, dpi) = surface();
    let zoom = (sw / W).min(sh / H).max(0.05);
    let view = View { zoom, ox: ((sw - W * zoom) / 2.0).floor(), oy: ((sh - H * zoom) / 2.0).floor(), px: zoom * dpi };
    EDGES.with(|e| e.set((-view.ox / zoom, -view.oy / zoom, (sw - view.ox) / zoom, (sh - view.oy) / zoom)));
    FONTS.with(|f| f.borrow_mut().frame(view.px));
    PAINTER.with(|p| frame_painter(&mut p.borrow_mut(), view.px));
    view
}

/// rayui's painter on the canvas: a unit is a canvas pixel, and text is
/// rasterized at `px` window pixels per canvas pixel.
fn painter(fonts: SharedFonts, px: f32) -> Painter {
    let mut painter = Painter::new(fonts, Theme::default());
    painter.scale = 1.0;
    painter.dpi = px;
    painter
}

/// Readies rayui's painter for a frame. A new resolution keeps the fonts but
/// drops their atlases and starts a fresh painter, so no width measured at
/// the old one is reused.
fn frame_painter(slot: &mut Option<Painter>, px: f32) {
    let next = match slot.take() {
        Some(same) if (same.dpi - px).abs() <= 1e-3 => same,
        Some(old) => {
            let mut fonts = old.fonts;
            fonts.clear();
            painter(fonts, px)
        }
        None => painter(SharedFonts::new([]), px),
    };
    slot.insert(next).begin_frame();
}

fn with_painter<R>(f: impl FnOnce(&mut Painter) -> R) -> R {
    let px = FONTS.with(|fonts| fonts.borrow().px).max(1.0);
    PAINTER.with(|p| f(p.borrow_mut().get_or_insert_with(|| painter(SharedFonts::new([]), px))))
}

/// Releases cached 2D textures and font atlases; call before the window closes.
pub fn unload() {
    PAINTER.with(|p| p.borrow_mut().take());
    SHAPES.with(|s| {
        if let Some(t) = s.borrow_mut().take() {
            unsafe { ffi::UnloadTexture(t) };
        }
    });
    DOTS.with(|d| {
        if let Some(t) = d.borrow_mut().take() {
            unsafe { ffi::UnloadTexture(t) };
        }
    });
    FONTS.with(|f| {
        let mut f = f.borrow_mut();
        for t in f.retired.drain(..) {
            unsafe { ffi::UnloadTexture(t) };
        }
        for (_, a) in f.atlases.drain() {
            if let Some(t) = a.texture {
                unsafe { ffi::UnloadTexture(t) };
            }
        }
    });
}

pub fn camera(view: View, shake: (f32, f32)) -> Camera2D {
    Camera2D {
        offset: v(view.ox + shake.0 * view.zoom, view.oy + shake.1 * view.zoom),
        target: v(0.0, 0.0),
        rotation: 0.0,
        zoom: view.zoom,
    }
}

/// Covers whatever lies outside the canvas. Drawn in canvas pixels inside the
/// view's camera: outside a 2D mode raylib scales by the window's DPI on
/// macOS, which would widen the bars over the canvas.
pub fn letterbox(c: Color) {
    let m = 1.0e5;
    rect(-m, -m, m, H + 2.0 * m, c);
    rect(W, -m, m, H + 2.0 * m, c);
    rect(0.0, -m, W, m, c);
    rect(0.0, H, W, m, c);
}

// ---- Shapes (batched through a single 128×128 procedural ShapeAtlas) ------

const ATLAS_SZ: usize = 128;
const TILE_SZ: usize = 64;
const WHITE_UV: (f32, f32) = (32.0 / 128.0, 32.0 / 128.0);
const DISC_R: f32 = 28.5;

fn shape_atlas_pixels() -> Vec<u8> {
    let mut px = vec![0u8; ATLAS_SZ * ATLAS_SZ * 4];
    let mut put = |x: usize, y: usize, a: f32| {
        let i = (y * ATLAS_SZ + x) * 4;
        px[i] = 255;
        px[i + 1] = 255;
        px[i + 2] = 255;
        px[i + 3] = (a.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    };
    // 5-pointed star vertices matching ui::star (top point at -PI/2, inner ratio 0.45).
    let mut star_pts = [(0.0f32, 0.0f32); 10];
    for (i, pt) in star_pts.iter_mut().enumerate() {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        let r = if i % 2 == 0 { DISC_R } else { DISC_R * 0.45 };
        *pt = (a.cos() * r, a.sin() * r);
    }
    for ty in 0..TILE_SZ {
        for tx in 0..TILE_SZ {
            let fx = tx as f32 + 0.5 - 32.0;
            let fy = ty as f32 + 0.5 - 32.0;
            let d = fx.hypot(fy);
            // Tile (0, 0): crisp antialiased disc; center (32, 32) is opaque white.
            let disc_a = if tx >= 2 && tx < TILE_SZ - 2 && ty >= 2 && ty < TILE_SZ - 2 {
                (DISC_R + 0.5 - d).clamp(0.0, 1.0)
            } else {
                0.0
            };
            put(tx, ty, disc_a);
            // Tile (1, 0): linear radial glow matching DrawCircleGradient.
            let glow_a = if tx >= 1 && tx < TILE_SZ - 1 && ty >= 1 && ty < TILE_SZ - 1 {
                (1.0 - d / 30.0).clamp(0.0, 1.0)
            } else {
                0.0
            };
            put(TILE_SZ + tx, ty, glow_a);
            // Tile (1, 1): 5-pointed star SDF.
            let star_a = if tx >= 2 && tx < TILE_SZ - 2 && ty >= 2 && ty < TILE_SZ - 2 {
                let mut inside = false;
                let mut min_d2 = f32::MAX;
                for i in 0..10 {
                    let (ax, ay) = star_pts[i];
                    let (bx, by) = star_pts[(i + 1) % 10];
                    if (ay > fy) != (by > fy) && fx < (bx - ax) * (fy - ay) / (by - ay) + ax {
                        inside = !inside;
                    }
                    let (ex, ey) = (bx - ax, by - ay);
                    let t = (((fx - ax) * ex + (fy - ay) * ey) / (ex * ex + ey * ey).max(1e-6)).clamp(0.0, 1.0);
                    let (dx, dy) = (fx - (ax + ex * t), fy - (ay + ey * t));
                    min_d2 = min_d2.min(dx * dx + dy * dy);
                }
                let sd = if inside { -min_d2.sqrt() } else { min_d2.sqrt() };
                (0.5 - sd).clamp(0.0, 1.0)
            } else {
                0.0
            };
            put(TILE_SZ + tx, TILE_SZ + ty, star_a);
        }
    }
    px
}

fn shape_atlas() -> Option<Texture2D> {
    SHAPES.with(|slot| {
        if let Some(t) = *slot.borrow() {
            return Some(t);
        }
        if !unsafe { ffi::IsWindowReady() } {
            return None;
        }
        let mut px = shape_atlas_pixels();
        let t = unsafe {
            let img = ffi::Image {
                data: px.as_mut_ptr().cast(),
                width: ATLAS_SZ as i32,
                height: ATLAS_SZ as i32,
                mipmaps: 1,
                format: ffi::PixelFormat::PIXELFORMAT_UNCOMPRESSED_R8G8B8A8 as i32,
            };
            let t = ffi::LoadTextureFromImage(img);
            ffi::SetTextureFilter(t, ffi::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
            ffi::SetTextureWrap(t, ffi::TextureWrap::TEXTURE_WRAP_CLAMP as i32);
            t
        };
        *slot.borrow_mut() = Some(t);
        Some(t)
    })
}

fn dot_pattern() -> Option<Texture2D> {
    DOTS.with(|slot| {
        if let Some(t) = *slot.borrow() {
            return Some(t);
        }
        if !unsafe { ffi::IsWindowReady() } {
            return None;
        }
        // 2x supersampled repeating 32x64 staggered dot tile (dots at (0,0) and (16,32), r=2.2).
        let (w, h) = (64usize, 128usize);
        let r = 2.2 * 2.0;
        let mut px = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in 0..w {
                let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                let dist = |cx: f32, cy: f32| {
                    let mut dx = (fx - cx).abs();
                    let mut dy = (fy - cy).abs();
                    if dx > w as f32 * 0.5 {
                        dx = w as f32 - dx;
                    }
                    if dy > h as f32 * 0.5 {
                        dy = h as f32 - dy;
                    }
                    dx.hypot(dy)
                };
                let d = dist(0.0, 0.0).min(dist(32.0, 64.0));
                let a = (r + 0.5 - d).clamp(0.0, 1.0);
                let i = (y * w + x) * 4;
                px[i] = 255;
                px[i + 1] = 255;
                px[i + 2] = 255;
                px[i + 3] = (a * 255.0 + 0.5) as u8;
            }
        }
        let t = unsafe {
            let img = ffi::Image {
                data: px.as_mut_ptr().cast(),
                width: w as i32,
                height: h as i32,
                mipmaps: 1,
                format: ffi::PixelFormat::PIXELFORMAT_UNCOMPRESSED_R8G8B8A8 as i32,
            };
            let t = ffi::LoadTextureFromImage(img);
            ffi::SetTextureFilter(t, ffi::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
            ffi::SetTextureWrap(t, ffi::TextureWrap::TEXTURE_WRAP_REPEAT as i32);
            t
        };
        *slot.borrow_mut() = Some(t);
        Some(t)
    })
}

#[inline]
unsafe fn emit_quad(x0: f32, y0: f32, x1: f32, y1: f32, u0: f32, v0: f32, u1: f32, v1: f32) {
    ffi::rlTexCoord2f(u0, v0);
    ffi::rlVertex2f(x0, y0);
    ffi::rlTexCoord2f(u0, v1);
    ffi::rlVertex2f(x0, y1);
    ffi::rlTexCoord2f(u1, v1);
    ffi::rlVertex2f(x1, y1);
    ffi::rlTexCoord2f(u1, v0);
    ffi::rlVertex2f(x1, y0);
}

#[inline]
unsafe fn emit_solid_quad(p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)) {
    ffi::rlTexCoord2f(WHITE_UV.0, WHITE_UV.1);
    ffi::rlVertex2f(p0.0, p0.1);
    ffi::rlVertex2f(p1.0, p1.1);
    ffi::rlVertex2f(p2.0, p2.1);
    ffi::rlVertex2f(p3.0, p3.1);
}

pub fn rect(x: f32, y: f32, w: f32, h: f32, c: Color) {
    if w <= 0.0 || h <= 0.0 || c.a == 0 {
        return;
    }
    if let Some(atlas) = shape_atlas() {
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlColor4ub(c.r, c.g, c.b, c.a);
            emit_quad(x, y, x + w, y + h, WHITE_UV.0, WHITE_UV.1, WHITE_UV.0, WHITE_UV.1);
            ffi::rlEnd();
        }
        return;
    }
    unsafe { ffi::DrawRectangleRec(Rectangle { x, y, width: w, height: h }, c) }
}

fn segs_lines(r: f32) -> i32 {
    // Keep >= 4: raylib rshapes.c:1194 auto-tessellates into 12-20+ segments if < 4.
    ((r * 0.35).ceil() as i32).clamp(4, 6)
}

pub fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
    if w <= 0.0 || h <= 0.0 || c.a == 0 {
        return;
    }
    let rad = r.min(w * 0.5).min(h * 0.5).max(0.0);
    if rad <= 2.5 {
        rect(x, y, w, h, c);
        return;
    }
    if rad <= 42.0 {
        if let Some(atlas) = shape_atlas() {
            // 7-quad rounded rect from Tile (0,0): 4 corners + 3 interior bars = 28 vertices.
            let pad = rad * (1.5 / DISC_R);
            let (u0, um, u1) = (2.0 / 128.0, 32.0 / 128.0, 62.0 / 128.0);
            let (x0, x1, x2, x3) = (x - pad, x + rad, x + w - rad, x + w + pad);
            let (y0, y1, y2, y3) = (y - pad, y + rad, y + h - rad, y + h + pad);
            unsafe {
                ffi::rlSetTexture(atlas.id);
                ffi::rlBegin(ffi::RL_QUADS as i32);
                ffi::rlColor4ub(c.r, c.g, c.b, c.a);
                emit_quad(x0, y0, x1, y1, u0, u0, um, um);
                emit_quad(x2, y0, x3, y1, um, u0, u1, um);
                emit_quad(x0, y2, x1, y3, u0, um, um, u1);
                emit_quad(x2, y2, x3, y3, um, um, u1, u1);
                if x2 > x1 {
                    emit_quad(x1, y, x2, y + h, WHITE_UV.0, WHITE_UV.1, WHITE_UV.0, WHITE_UV.1);
                }
                if y2 > y1 {
                    emit_quad(x, y1, x1, y2, WHITE_UV.0, WHITE_UV.1, WHITE_UV.0, WHITE_UV.1);
                    emit_quad(x2, y1, x + w, y2, WHITE_UV.0, WHITE_UV.1, WHITE_UV.0, WHITE_UV.1);
                }
                ffi::rlEnd();
            }
            return;
        }
    }
    let roundness = (2.0 * rad / w.min(h)).min(1.0);
    unsafe { ffi::DrawRectangleRounded(Rectangle { x, y, width: w, height: h }, roundness, segs_lines(rad), c) }
}

pub fn rrect_lines(x: f32, y: f32, w: f32, h: f32, r: f32, thick: f32, c: Color) {
    if w <= thick || h <= thick || thick <= 0.0 || c.a == 0 {
        return;
    }
    if let Some(atlas) = shape_atlas() {
        let r_out = r.min(w * 0.5).min(h * 0.5).max(0.0);
        let r_in = (r_out - thick).max(0.0);
        let segs = segs_lines(r_out) as usize;
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlColor4ub(c.r, c.g, c.b, c.a);
            // Four straight sides between the corner arcs.
            if w > 2.0 * r_out {
                let (x0, x1) = (x + r_out, x + w - r_out);
                emit_solid_quad((x0, y), (x0, y + thick), (x1, y + thick), (x1, y));
                emit_solid_quad((x0, y + h - thick), (x0, y + h), (x1, y + h), (x1, y + h - thick));
            }
            if h > 2.0 * r_out {
                let (y0, y1) = (y + r_out, y + h - r_out);
                emit_solid_quad((x, y0), (x, y1), (x + thick, y1), (x + thick, y0));
                emit_solid_quad((x + w - thick, y0), (x + w - thick, y1), (x + w, y1), (x + w, y0));
            }
            if r_out > 0.25 {
                let corners = [
                    (x + r_out, y + r_out, std::f32::consts::PI),
                    (x + w - r_out, y + r_out, 1.5 * std::f32::consts::PI),
                    (x + w - r_out, y + h - r_out, 0.0),
                    (x + r_out, y + h - r_out, std::f32::consts::FRAC_PI_2),
                ];
                let step = std::f32::consts::FRAC_PI_2 / segs as f32;
                for (cx, cy, a0) in corners {
                    let (mut s0, mut c0) = a0.sin_cos();
                    for i in 1..=segs {
                        let (s1, c1) = (a0 + step * i as f32).sin_cos();
                        emit_solid_quad(
                            (cx + c0 * r_out, cy + s0 * r_out),
                            (cx + c0 * r_in, cy + s0 * r_in),
                            (cx + c1 * r_in, cy + s1 * r_in),
                            (cx + c1 * r_out, cy + s1 * r_out),
                        );
                        s0 = s1;
                        c0 = c1;
                    }
                }
            }
            ffi::rlEnd();
        }
        return;
    }
    let (x, y, w, h) = (x + thick / 2.0, y + thick / 2.0, w - thick, h - thick);
    let roundness = (2.0 * (r - thick / 2.0).max(0.5) / w.min(h)).min(1.0);
    unsafe {
        ffi::DrawRectangleRoundedLinesEx(Rectangle { x, y, width: w, height: h }, roundness, segs_lines(r), thick, c)
    }
}

pub fn circle(x: f32, y: f32, r: f32, c: Color) {
    if r <= 0.0 || c.a == 0 {
        return;
    }
    if let Some(atlas) = shape_atlas() {
        if r <= 56.0 {
            let half = r * (30.0 / DISC_R);
            let (u0, u1) = (2.0 / 128.0, 62.0 / 128.0);
            unsafe {
                ffi::rlSetTexture(atlas.id);
                ffi::rlBegin(ffi::RL_QUADS as i32);
                ffi::rlColor4ub(c.r, c.g, c.b, c.a);
                emit_quad(x - half, y - half, x + half, y + half, u0, u0, u1, u1);
                ffi::rlEnd();
            }
            return;
        }
        poly(x, y, 24, r, 0.0, c);
        return;
    }
    unsafe { ffi::DrawCircleV(v(x, y), r, c) }
}

/// A regular polygon of `sides` around `(x, y)`, `r` to its corners, turned by `deg`.
pub fn poly(x: f32, y: f32, sides: i32, r: f32, deg: f32, c: Color) {
    if sides < 3 || r <= 0.0 || c.a == 0 {
        return;
    }
    if let Some(atlas) = shape_atlas() {
        let n = sides as usize;
        let base = deg.to_radians();
        let step = std::f32::consts::TAU / n as f32;
        let pt = |i: usize| {
            let a = base + i as f32 * step;
            (x + a.cos() * r, y + a.sin() * r)
        };
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlColor4ub(c.r, c.g, c.b, c.a);
            let mut i = 0;
            while i < n {
                let p0 = pt(i);
                let p1 = pt((i + 1) % n);
                let p2 = if i + 1 < n { pt((i + 2) % n) } else { p1 };
                emit_solid_quad((x, y), p2, p1, p0);
                i += 2;
            }
            ffi::rlEnd();
        }
        return;
    }
    unsafe { ffi::DrawPoly(v(x, y), sides, r, deg, c) }
}

/// `ring` with straight edges: the band between two regular polygons of
/// `sides`, `r0` and `r1` to their corners and turned by `deg` as `poly`
/// is, from `a0` to `a1` degrees (0 is right, clockwise on screen).
#[allow(clippy::too_many_arguments)]
pub fn poly_ring(x: f32, y: f32, sides: i32, r0: f32, r1: f32, deg: f32, a0: f32, a1: f32, c: Color) {
    if a1 <= a0 || sides < 3 || c.a == 0 {
        return;
    }
    let step = 360.0 / sides as f32;
    let half = (step / 2.0).to_radians().cos();
    let at = |a: f32, r: f32| {
        let local = (a - deg).rem_euclid(step) - step / 2.0;
        let k = r * half / local.to_radians().cos();
        let t = a.to_radians();
        (x + t.cos() * k, y + t.sin() * k)
    };
    let mut cuts = [0.0f32; 32];
    let mut len = 0usize;
    cuts[len] = a0;
    len += 1;
    let mut v = deg + ((a0 - deg) / step).floor() * step + step;
    while v < a1 && len + 1 < cuts.len() {
        if v > a0 {
            cuts[len] = v;
            len += 1;
        }
        v += step;
    }
    cuts[len] = a1;
    len += 1;
    if let Some(atlas) = shape_atlas() {
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlColor4ub(c.r, c.g, c.b, c.a);
            for w in cuts[..len].windows(2) {
                let (p0, p1, q0, q1) = (at(w[0], r1), at(w[1], r1), at(w[0], r0), at(w[1], r0));
                emit_solid_quad(p0, q0, q1, p1);
            }
            ffi::rlEnd();
        }
        return;
    }
    for w in cuts[..len].windows(2) {
        let (p0, p1, q0, q1) = (at(w[0], r1), at(w[1], r1), at(w[0], r0), at(w[1], r0));
        tri(p0, p1, q1, c);
        tri(p0, q1, q0, c);
    }
}

/// A ring between two radii, from `a0` to `a1` degrees (0 is right, clockwise on screen).
pub fn ring(x: f32, y: f32, r0: f32, r1: f32, a0: f32, a1: f32, c: Color) {
    let span = (a1 - a0).abs();
    if span <= 0.01 || r1 <= r0 || c.a == 0 {
        return;
    }
    let full = (r1 * 0.65).clamp(12.0, 28.0);
    let segs = ((span / 360.0) * full).ceil().clamp(3.0, 28.0) as usize;
    if let Some(atlas) = shape_atlas() {
        let start = a0.to_radians();
        let step = (a1 - a0).to_radians() / segs as f32;
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlColor4ub(c.r, c.g, c.b, c.a);
            let (mut s0, mut c0) = start.sin_cos();
            for i in 1..=segs {
                let (s1, c1) = (start + step * i as f32).sin_cos();
                emit_solid_quad(
                    (x + c0 * r1, y + s0 * r1),
                    (x + c0 * r0, y + s0 * r0),
                    (x + c1 * r0, y + s1 * r0),
                    (x + c1 * r1, y + s1 * r1),
                );
                s0 = s1;
                c0 = c1;
            }
            ffi::rlEnd();
        }
        return;
    }
    unsafe { ffi::DrawRing(v(x, y), r0, r1, a0, a1, segs as i32, c) }
}

pub fn line(x1: f32, y1: f32, x2: f32, y2: f32, thick: f32, c: Color) {
    if thick <= 0.0 || c.a == 0 {
        return;
    }
    let (dx, dy) = (x2 - x1, y2 - y1);
    let len = dx.hypot(dy);
    if len <= 1e-4 {
        return;
    }
    if let Some(atlas) = shape_atlas() {
        let (nx, ny) = (-dy / len * (thick * 0.5), dx / len * (thick * 0.5));
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlColor4ub(c.r, c.g, c.b, c.a);
            emit_solid_quad((x1 - nx, y1 - ny), (x1 + nx, y1 + ny), (x2 + nx, y2 + ny), (x2 - nx, y2 - ny));
            ffi::rlEnd();
        }
        return;
    }
    unsafe { ffi::DrawLineEx(v(x1, y1), v(x2, y2), thick, c) }
}

/// A filled triangle in any winding.
pub fn tri(a: (f32, f32), b: (f32, f32), c: (f32, f32), col: Color) {
    if col.a == 0 {
        return;
    }
    let cross = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let (b, c) = if cross > 0.0 { (c, b) } else { (b, c) };
    if let Some(atlas) = shape_atlas() {
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlColor4ub(col.r, col.g, col.b, col.a);
            emit_solid_quad(a, b, c, c);
            ffi::rlEnd();
        }
        return;
    }
    unsafe { ffi::DrawTriangle(v(a.0, a.1), v(b.0, b.1), v(c.0, c.1), col) }
}

/// A five-pointed star centred at `(x, y)` with outer radius `r`, drawn from ShapeAtlas.
pub fn star_shape(x: f32, y: f32, r: f32, c: Color) {
    if r <= 0.0 || c.a == 0 {
        return;
    }
    if let Some(atlas) = shape_atlas() {
        let half = r * (30.0 / DISC_R);
        let (u0, u1) = (66.0 / 128.0, 126.0 / 128.0);
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlColor4ub(c.r, c.g, c.b, c.a);
            emit_quad(x - half, y - half, x + half, y + half, u0, u0, u1, u1);
            ffi::rlEnd();
        }
        return;
    }
    circle(x, y, r, c);
}

/// Repeating staggered dot grid (32x64 period) scrolled by `(off, off)` in one quad.
pub fn dot_grid(x: f32, y: f32, w: f32, h: f32, off: f32, c: Color) {
    if w <= 0.0 || h <= 0.0 || c.a == 0 {
        return;
    }
    if let Some(tex) = dot_pattern() {
        let (u0, v0) = ((x - off) / 32.0, (y - off) / 64.0);
        let (u1, v1) = ((x + w - off) / 32.0, (y + h - off) / 64.0);
        unsafe {
            ffi::rlSetTexture(tex.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlColor4ub(c.r, c.g, c.b, c.a);
            emit_quad(x, y, x + w, y + h, u0, v0, u1, v1);
            ffi::rlEnd();
            ffi::rlSetTexture(0);
        }
    }
}

pub fn grad_v(x: f32, y: f32, w: f32, h: f32, top: Color, bottom: Color) {
    if let Some(atlas) = shape_atlas() {
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlTexCoord2f(WHITE_UV.0, WHITE_UV.1);
            ffi::rlColor4ub(top.r, top.g, top.b, top.a);
            ffi::rlVertex2f(x, y);
            ffi::rlColor4ub(bottom.r, bottom.g, bottom.b, bottom.a);
            ffi::rlVertex2f(x, y + h);
            ffi::rlVertex2f(x + w, y + h);
            ffi::rlColor4ub(top.r, top.g, top.b, top.a);
            ffi::rlVertex2f(x + w, y);
            ffi::rlEnd();
        }
        return;
    }
    unsafe { ffi::DrawRectangleGradientEx(Rectangle { x, y, width: w, height: h }, top, bottom, bottom, top) }
}

pub fn grad_h(x: f32, y: f32, w: f32, h: f32, left: Color, right: Color) {
    if let Some(atlas) = shape_atlas() {
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlTexCoord2f(WHITE_UV.0, WHITE_UV.1);
            ffi::rlColor4ub(left.r, left.g, left.b, left.a);
            ffi::rlVertex2f(x, y);
            ffi::rlVertex2f(x, y + h);
            ffi::rlColor4ub(right.r, right.g, right.b, right.a);
            ffi::rlVertex2f(x + w, y + h);
            ffi::rlVertex2f(x + w, y);
            ffi::rlEnd();
        }
        return;
    }
    unsafe { ffi::DrawRectangleGradientEx(Rectangle { x, y, width: w, height: h }, left, left, right, right) }
}

/// Mitered 4-edge gradient frame fading from `outer` at the rect perimeter to
/// transparent `band` canvas pixels inward, with zero corner double-overdraw.
pub fn vignette_frame(x: f32, y: f32, w: f32, h: f32, band: f32, outer: Color) {
    let b = band.min(w * 0.5).min(h * 0.5);
    if b <= 0.0 || outer.a == 0 {
        return;
    }
    let inner = Color { a: 0, ..outer };
    if let Some(atlas) = shape_atlas() {
        let (x0, y0, x1, y1) = (x, y, x + w, y + h);
        let (ix0, iy0, ix1, iy1) = (x0 + b, y0 + b, x1 - b, y1 - b);
        unsafe {
            ffi::rlSetTexture(atlas.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlTexCoord2f(WHITE_UV.0, WHITE_UV.1);
            // Top trapezoid
            ffi::rlColor4ub(outer.r, outer.g, outer.b, outer.a);
            ffi::rlVertex2f(x0, y0);
            ffi::rlColor4ub(inner.r, inner.g, inner.b, 0);
            ffi::rlVertex2f(ix0, iy0);
            ffi::rlVertex2f(ix1, iy0);
            ffi::rlColor4ub(outer.r, outer.g, outer.b, outer.a);
            ffi::rlVertex2f(x1, y0);
            // Bottom trapezoid
            ffi::rlColor4ub(inner.r, inner.g, inner.b, 0);
            ffi::rlVertex2f(ix0, iy1);
            ffi::rlColor4ub(outer.r, outer.g, outer.b, outer.a);
            ffi::rlVertex2f(x0, y1);
            ffi::rlVertex2f(x1, y1);
            ffi::rlColor4ub(inner.r, inner.g, inner.b, 0);
            ffi::rlVertex2f(ix1, iy1);
            // Left trapezoid
            ffi::rlColor4ub(outer.r, outer.g, outer.b, outer.a);
            ffi::rlVertex2f(x0, y0);
            ffi::rlVertex2f(x0, y1);
            ffi::rlColor4ub(inner.r, inner.g, inner.b, 0);
            ffi::rlVertex2f(ix0, iy1);
            ffi::rlVertex2f(ix0, iy0);
            // Right trapezoid
            ffi::rlColor4ub(inner.r, inner.g, inner.b, 0);
            ffi::rlVertex2f(ix1, iy0);
            ffi::rlVertex2f(ix1, iy1);
            ffi::rlColor4ub(outer.r, outer.g, outer.b, outer.a);
            ffi::rlVertex2f(x1, y1);
            ffi::rlVertex2f(x1, y0);
            ffi::rlEnd();
        }
        return;
    }
    grad_v(x, y, w, b, outer, inner);
    grad_v(x, y + h - b, w, b, inner, outer);
    grad_h(x, y, b, h, outer, inner);
    grad_h(x + w - b, y, b, h, inner, outer);
}

/// A soft round light that fades to nothing at `r`.
pub fn glow(x: f32, y: f32, r: f32, c: Color) {
    if r <= 0.0 || c.a == 0 {
        return;
    }
    // Medium/small glows: 1 batched quad from ShapeAtlas Tile (1, 0).
    // Giant background glows (> 180): untextured 16-segment fan to save Panfrost fill bandwidth.
    if r <= 180.0 {
        if let Some(atlas) = shape_atlas() {
            let half = r * (31.0 / 30.0);
            let (u0, u1) = (65.0 / 128.0, 127.0 / 128.0);
            let (v0, v1) = (1.0 / 128.0, 63.0 / 128.0);
            unsafe {
                ffi::rlSetTexture(atlas.id);
                ffi::rlBegin(ffi::RL_QUADS as i32);
                ffi::rlColor4ub(c.r, c.g, c.b, c.a);
                emit_quad(x - half, y - half, x + half, y + half, u0, v0, u1, v1);
                ffi::rlEnd();
            }
            return;
        }
    }
    let segs = 16usize;
    let step = std::f32::consts::TAU / segs as f32;
    unsafe {
        ffi::rlSetTexture(ffi::rlGetTextureIdDefault());
        ffi::rlBegin(ffi::RL_QUADS as i32);
        let mut i = 0;
        while i < segs {
            let a0 = i as f32 * step;
            let a1 = (i + 1) as f32 * step;
            let a2 = (i + 2) as f32 * step;
            ffi::rlColor4ub(c.r, c.g, c.b, c.a);
            ffi::rlVertex2f(x, y);
            ffi::rlColor4ub(c.r, c.g, c.b, 0);
            ffi::rlVertex2f(x + a2.cos() * r, y + a2.sin() * r);
            ffi::rlVertex2f(x + a1.cos() * r, y + a1.sin() * r);
            ffi::rlVertex2f(x + a0.cos() * r, y + a0.sin() * r);
            i += 2;
        }
        ffi::rlEnd();
    }
}

/// Draws what `f` draws moved to `(x, y)`, turned by `deg` and scaled.
pub fn transformed(x: f32, y: f32, deg: f32, sx: f32, sy: f32, f: impl FnOnce()) {
    unsafe {
        ffi::rlPushMatrix();
        ffi::rlTranslatef(x, y, 0.0);
        ffi::rlRotatef(deg, 0.0, 0.0, 1.0);
        ffi::rlScalef(sx, sy, 1.0);
    }
    f();
    unsafe { ffi::rlPopMatrix() };
}

/// Converts premultiplied RGBA8 pixels to straight alpha and bleeds opaque neighbor RGB into
/// adjacent transparent pixels so bilinear filtering produces no dark fringe.
pub(crate) fn unpremultiply_and_bleed(rgba: &mut [u8], w: usize, h: usize) {
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a > 0 && a < 255 {
            let a32 = a as u32;
            px[0] = ((px[0] as u32 * 255 + a32 / 2) / a32).min(255) as u8;
            px[1] = ((px[1] as u32 * 255 + a32 / 2) / a32).min(255) as u8;
            px[2] = ((px[2] as u32 * 255 + a32 / 2) / a32).min(255) as u8;
        }
    }
    let src = rgba.to_vec();
    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) * 4;
            if src[i + 3] != 0 {
                continue;
            }
            let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
            for dy in -1isize..=1 {
                let ny = y as isize + dy;
                if ny < 0 || ny >= h as isize {
                    continue;
                }
                for dx in -1isize..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = x as isize + dx;
                    if nx < 0 || nx >= w as isize {
                        continue;
                    }
                    let ni = (ny as usize * w + nx as usize) * 4;
                    if src[ni + 3] > 0 {
                        r += src[ni] as u32;
                        g += src[ni + 1] as u32;
                        b += src[ni + 2] as u32;
                        n += 1;
                    }
                }
            }
            if n > 0 {
                rgba[i] = (r / n) as u8;
                rgba[i + 1] = (g / n) as u8;
                rgba[i + 2] = (b / n) as u8;
            }
        }
    }
}

/// Renders 2D shapes into a temporary offscreen FBO with exact premultiplied alpha, then converts
/// once to a straight-alpha top-down `Texture2D` so runtime blits use normal `BLEND_ALPHA` with
/// zero blend-mode flushes. Call once at startup outside `BeginDrawing()`.
pub fn bake_straight_alpha(w: i32, h: i32, f: impl FnOnce()) -> Option<Texture2D> {
    if !unsafe { ffi::IsWindowReady() } {
        return None;
    }
    let rt = unsafe { ffi::LoadRenderTexture(w, h) };
    if !unsafe { ffi::IsRenderTextureValid(rt) } {
        return None;
    }
    bake_premul(rt, f);
    let tex = unsafe {
        let mut img = ffi::LoadImageFromTexture(rt.texture);
        ffi::UnloadRenderTexture(rt);
        if img.data.is_null() {
            return None;
        }
        ffi::ImageFlipVertical(&mut img);
        if img.format == ffi::PixelFormat::PIXELFORMAT_UNCOMPRESSED_R8G8B8A8 as i32 {
            let len = (img.width.max(0) as usize) * (img.height.max(0) as usize) * 4;
            let slice = std::slice::from_raw_parts_mut(img.data as *mut u8, len);
            unpremultiply_and_bleed(slice, img.width as usize, img.height as usize);
        }
        let tex = ffi::LoadTextureFromImage(img);
        ffi::UnloadImage(img);
        ffi::SetTextureFilter(tex, ffi::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
        ffi::SetTextureWrap(tex, ffi::TextureWrap::TEXTURE_WRAP_CLAMP as i32);
        tex
    };
    (tex.id != 0).then_some(tex)
}

/// Blits a sub-rectangle from a straight-alpha top-down `Texture2D` (normal `BLEND_ALPHA`).
#[allow(clippy::too_many_arguments)]
pub fn blit_tex(tex: Texture2D, sx: f32, sy: f32, sw: f32, sh: f32, dx: f32, dy: f32, dw: f32, dh: f32, tint: Color) {
    let src = Rectangle { x: sx, y: sy, width: sw, height: sh };
    let dst = Rectangle { x: dx, y: dy, width: dw, height: dh };
    unsafe {
        ffi::DrawTexturePro(tex, src, dst, v(0.0, 0.0), 0.0, tint);
    }
}

/// Renders 2D shapes into a transparent `RenderTexture2D` with exact premultiplied alpha
/// so semi-transparent shadows and highlights composite identically via `blit_premul`.
pub fn bake_premul(rt: ffi::RenderTexture2D, f: impl FnOnce()) {
    unsafe {
        ffi::BeginTextureMode(rt);
        ffi::ClearBackground(Color { r: 0, g: 0, b: 0, a: 0 });
        ffi::rlSetBlendFactorsSeparate(
            ffi::RL_SRC_ALPHA as i32,
            ffi::RL_ONE_MINUS_SRC_ALPHA as i32,
            1, // GL_ONE
            ffi::RL_ONE_MINUS_SRC_ALPHA as i32,
            ffi::RL_FUNC_ADD as i32,
            ffi::RL_FUNC_ADD as i32,
        );
        ffi::BeginBlendMode(ffi::BlendMode::BLEND_CUSTOM_SEPARATE as i32);
    }
    f();
    unsafe {
        ffi::EndBlendMode();
        ffi::EndTextureMode();
    }
}

/// Clears a single slot `(sx, sy, sw, sh)` inside a premultiplied `RenderTexture2D` and renders
/// fresh content into it without disturbing other slots. Call outside `BeginDrawing()`.
pub fn bake_premul_slot(rt: ffi::RenderTexture2D, sx: f32, sy: f32, sw: f32, sh: f32, f: impl FnOnce()) {
    unsafe {
        ffi::BeginTextureMode(rt);
        ffi::rlDrawRenderBatchActive();
        ffi::rlDisableColorBlend();
        ffi::rlSetTexture(ffi::rlGetTextureIdDefault());
        ffi::rlBegin(ffi::RL_QUADS as i32);
        ffi::rlColor4ub(0, 0, 0, 0);
        ffi::rlVertex2f(sx, sy);
        ffi::rlVertex2f(sx, sy + sh);
        ffi::rlVertex2f(sx + sw, sy + sh);
        ffi::rlVertex2f(sx + sw, sy);
        ffi::rlEnd();
        ffi::rlDrawRenderBatchActive();
        ffi::rlEnableColorBlend();
        ffi::rlSetBlendFactorsSeparate(
            ffi::RL_SRC_ALPHA as i32,
            ffi::RL_ONE_MINUS_SRC_ALPHA as i32,
            1, // GL_ONE
            ffi::RL_ONE_MINUS_SRC_ALPHA as i32,
            ffi::RL_FUNC_ADD as i32,
            ffi::RL_FUNC_ADD as i32,
        );
        ffi::BeginBlendMode(ffi::BlendMode::BLEND_CUSTOM_SEPARATE as i32);
    }
    f();
    unsafe {
        ffi::EndBlendMode();
        ffi::EndTextureMode();
    }
}

/// Blits a rectangle from a premultiplied `RenderTexture2D` assuming the caller already entered
/// `BLEND_ALPHA_PREMULTIPLY`.
#[allow(clippy::too_many_arguments)]
pub fn blit_premul_raw(tex: Texture2D, sx: f32, sy: f32, sw: f32, sh: f32, dx: f32, dy: f32, dw: f32, dh: f32, tint: Color) {
    let src = Rectangle { x: sx, y: tex.height as f32 - sy - sh, width: sw, height: -sh };
    let dst = Rectangle { x: dx, y: dy, width: dw, height: dh };
    unsafe {
        ffi::DrawTexturePro(tex, src, dst, v(0.0, 0.0), 0.0, tint);
    }
}

// ---- Text --------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Clear pixels round each glyph in an atlas, so filtering never reaches a neighbour.
const PAD: i32 = 2;

/// The glyphs one pixel size has drawn, packed in rows on one texture.
///
/// Each glyph is rasterized once on demand for this size. The texture is
/// uploaded again when glyphs are added.
struct Atlas {
    px: i32,
    width: i32,
    height: i32,
    /// Grey and alpha for each pixel, as raylib's own font atlases hold them.
    pixels: Vec<u8>,
    recs: Vec<Rectangle>,
    glyphs: Vec<GlyphInfo>,
    /// Characters asked for so far, including any the font lacks.
    asked: HashSet<char>,
    /// The row being filled: where its next glyph goes, its top and its height so far.
    row: (i32, i32, i32),
    texture: Option<Texture2D>,
    /// Whether glyphs were added since the texture was uploaded.
    stale: bool,
}

impl Atlas {
    fn new(px: i32) -> Atlas {
        Atlas {
            px,
            width: (((px + 2 * PAD) * 8) as u32).next_power_of_two().clamp(64, 2048) as i32,
            height: 0,
            pixels: Vec::new(),
            recs: Vec::new(),
            glyphs: Vec::new(),
            asked: HashSet::new(),
            row: (0, 0, 0),
            texture: None,
            stale: false,
        }
    }

    /// Rasterizes the characters of `s` it has not been asked for before.
    fn add(&mut self, s: &str) {
        let new: Vec<i32> = s.chars().filter(|&c| self.asked.insert(c)).map(|c| c as i32).collect();
        if new.is_empty() {
            return;
        }
        let mut found = 0;
        let font = font_data();
        unsafe {
            let glyphs = ffi::LoadFontData(
                font.as_ptr(),
                font.len() as i32,
                self.px,
                new.as_ptr(),
                new.len() as i32,
                ffi::FontType::FONT_DEFAULT as i32,
                &mut found,
            );
            if !glyphs.is_null() {
                for g in std::slice::from_raw_parts(glyphs, found.max(0) as usize) {
                    self.place(g);
                }
                ffi::UnloadFontData(glyphs, found);
            }
        }
        // raylib draws a character the font lacks as '?'.
        if (found.max(0) as usize) < new.len() {
            self.add("?");
        }
    }

    /// Copies a rasterized glyph into the next free place, growing the atlas downwards.
    fn place(&mut self, g: &GlyphInfo) {
        let (w, h) = (g.image.width.max(0), g.image.height.max(0));
        if self.row.0 > 0 && self.row.0 + w + 2 * PAD > self.width {
            self.row = (0, self.row.1 + self.row.2, 0);
        }
        let bottom = self.row.1 + h + 2 * PAD;
        if bottom > self.height {
            let mut height = self.height.max(16);
            while height < bottom {
                height *= 2;
            }
            let added = ((height - self.height) * self.width) as usize;
            self.pixels.extend([255u8, 0].repeat(added));
            self.height = height;
        }
        let (x0, y0) = (self.row.0 + PAD, self.row.1 + PAD);
        if !g.image.data.is_null() && w > 0 {
            let src = unsafe { std::slice::from_raw_parts(g.image.data as *const u8, (w * h) as usize) };
            for (y, line) in src.chunks_exact(w as usize).enumerate() {
                let at = ((y0 as usize + y) * self.width as usize + x0 as usize) * 2;
                for (x, &alpha) in line.iter().enumerate() {
                    self.pixels[at + x * 2 + 1] = alpha;
                }
            }
        }
        self.recs.push(Rectangle { x: x0 as f32, y: y0 as f32, width: w as f32, height: h as f32 });
        let image = Image { data: std::ptr::null_mut(), width: 0, height: 0, mipmaps: 0, format: 0 };
        self.glyphs.push(GlyphInfo { image, ..*g });
        self.row.0 += w + 2 * PAD;
        self.row.2 = self.row.2.max(h + 2 * PAD);
        self.stale = true;
    }

    /// Uploads the glyphs so far. Returns the texture this replaces.
    fn upload(&mut self) -> Option<Texture2D> {
        if self.glyphs.is_empty() {
            return None;
        }
        let image = Image {
            data: self.pixels.as_mut_ptr().cast(),
            width: self.width,
            height: self.height,
            mipmaps: 1,
            format: ffi::PixelFormat::PIXELFORMAT_UNCOMPRESSED_GRAY_ALPHA as i32,
        };
        let texture = unsafe { ffi::LoadTextureFromImage(image) };
        unsafe { ffi::SetTextureFilter(texture, ffi::TextureFilter::TEXTURE_FILTER_BILINEAR as i32) };
        self.stale = false;
        self.texture.replace(texture)
    }

    /// The atlas as a raylib font, valid until glyphs are next added.
    fn font(&self) -> Font {
        Font {
            baseSize: self.px,
            glyphCount: self.glyphs.len() as i32,
            glyphPadding: PAD,
            texture: self.texture.unwrap_or_default(),
            recs: self.recs.as_ptr().cast_mut(),
            glyphs: self.glyphs.as_ptr().cast_mut(),
        }
    }
}

#[derive(Default)]
struct Fonts {
    px: f32,
    atlases: HashMap<i32, Atlas>,
    /// Textures replaced this frame, which its batch may still draw with.
    retired: Vec<Texture2D>,
}

impl Fonts {
    fn frame(&mut self, px: f32) {
        for t in self.retired.drain(..) {
            unsafe { ffi::UnloadTexture(t) };
        }
        if (px - self.px).abs() > 1e-3 {
            for (_, a) in self.atlases.drain() {
                if let Some(t) = a.texture {
                    unsafe { ffi::UnloadTexture(t) };
                }
            }
            self.px = px;
        }
    }

    /// The font for `size` canvas pixels holding `s`'s characters. Measuring
    /// needs only the glyphs' metrics, so the texture is brought up to date
    /// only to `draw`.
    fn get(&mut self, size: f32, s: &str, draw: bool) -> Font {
        // Sizes snap to steps of about 12%, so text that grows or shrinks
        // in an animation reuses a few atlases instead of rasterizing one
        // for every size it passes through; DrawTextEx scales the rest.
        let want = (size * self.px).max(1.0);
        let px = (2f32.powf((want.log2() * 6.0).round() / 6.0).round() as i32).clamp(8, 240);
        let a = self.atlases.entry(px).or_insert_with(|| Atlas::new(px));
        a.add(s);
        if a.texture.is_none() || (draw && a.stale) {
            self.retired.extend(a.upload());
        }
        a.font()
    }
}

pub fn measure(s: &str, size: f32) -> f32 {
    let Ok(c) = CString::new(s) else { return 0.0 };
    FONTS.with(|f| {
        let font = f.borrow_mut().get(size, s, false);
        unsafe { ffi::MeasureTextEx(font, c.as_ptr(), size, 0.0).x }
    })
}

/// Draws `s` with its top at `y`. Returns its width.
pub fn text(s: &str, x: f32, y: f32, size: f32, color: Color, align: Align) -> f32 {
    let Ok(c) = CString::new(s) else { return 0.0 };
    FONTS.with(|f| {
        let font = f.borrow_mut().get(size, s, true);
        unsafe {
            let w = ffi::MeasureTextEx(font, c.as_ptr(), size, 0.0).x;
            let x = match align {
                Align::Left => x,
                Align::Center => x - w / 2.0,
                Align::Right => x - w,
            };
            ffi::DrawTextEx(font, c.as_ptr(), v(x, y), size, 0.0, color);
            w
        }
    })
}

/// Text with a solid outline, for titles and numbers over busy scenes.
pub fn text_outlined(
    s: &str,
    x: f32,
    y: f32,
    size: f32,
    color: Color,
    outline: Color,
    thick: f32,
    align: Align,
) -> f32 {
    let Ok(c) = CString::new(s) else { return 0.0 };
    FONTS.with(|f| {
        let font = f.borrow_mut().get(size, s, true);
        unsafe {
            let w = ffi::MeasureTextEx(font, c.as_ptr(), size, 0.0).x;
            let bx = match align {
                Align::Left => x,
                Align::Center => x - w / 2.0,
                Align::Right => x - w,
            };
            let d = thick;
            let p = c.as_ptr();
            for (dx, dy) in [
                (-d, 0.0),
                (d, 0.0),
                (0.0, -d),
                (0.0, d),
                (-d * 0.7, -d * 0.7),
                (d * 0.7, -d * 0.7),
                (-d * 0.7, d * 0.7),
                (d * 0.7, d * 0.7),
            ] {
                ffi::DrawTextEx(font, p, v(bx + dx, y + dy), size, 0.0, outline);
            }
            ffi::DrawTextEx(font, p, v(bx, y), size, 0.0, color);
            w
        }
    })
}

/// Chunky outlined HUD number (drop shadow + brown rim + lower edge + fill) in one font lookup.
pub fn text_bold(s: &str, x: f32, y: f32, size: f32, color: Color, shadow: Color, rim: Color, edge: Color) {
    let Ok(c) = CString::new(s) else { return };
    let d = (size * 0.12).max(2.0);
    let top = y - size * 0.62;
    FONTS.with(|f| {
        let font = f.borrow_mut().get(size, s, true);
        unsafe {
            let p = c.as_ptr();
            let w = ffi::MeasureTextEx(font, p, size, 0.0).x;
            let bx = x - w / 2.0;
            // Only the bottom/right shadow offsets peek out below the opaque brown rim.
            let (sx, sy) = (bx + 0.8, top + d * 1.1);
            for (dx, dy) in [(0.0, d), (-d * 0.7, d * 0.7), (d * 0.7, d * 0.7), (d, 0.0)] {
                ffi::DrawTextEx(font, p, v(sx + dx, sy + dy), size, 0.0, shadow);
            }
            for (dx, dy) in [
                (-d, 0.0),
                (d, 0.0),
                (0.0, -d),
                (0.0, d),
                (-d * 0.7, -d * 0.7),
                (d * 0.7, -d * 0.7),
                (-d * 0.7, d * 0.7),
                (d * 0.7, d * 0.7),
            ] {
                ffi::DrawTextEx(font, p, v(bx + dx, top + dy), size, 0.0, rim);
            }
            ffi::DrawTextEx(font, p, v(bx, top + size * 0.06), size, 0.0, edge);
            ffi::DrawTextEx(font, p, v(bx, top), size, 0.0, color);
        }
    });
}

/// Sticker-style outlined text (drop shadow + white rim + thin dark outline + fill) in one lookup.
pub fn text_sticker(s: &str, x: f32, y: f32, size: f32, color: Color, shadow: Color, rim: Color, ink: Color, align: Align) {
    let Ok(c) = CString::new(s) else { return };
    let d = (size * 0.09).max(2.0);
    FONTS.with(|f| {
        let font = f.borrow_mut().get(size, s, true);
        unsafe {
            let p = c.as_ptr();
            let w = ffi::MeasureTextEx(font, p, size, 0.0).x;
            let bx = match align {
                Align::Left => x,
                Align::Center => x - w / 2.0,
                Align::Right => x - w,
            };
            let (sx, sy, sd) = (bx + d * 0.4, y + d * 0.9, d + 1.5);
            for (dx, dy) in [(0.0, sd), (-sd * 0.7, sd * 0.7), (sd * 0.7, sd * 0.7), (sd, 0.0)] {
                ffi::DrawTextEx(font, p, v(sx + dx, sy + dy), size, 0.0, shadow);
            }
            let rd = d + 1.0;
            for (dx, dy) in [
                (-rd, 0.0),
                (rd, 0.0),
                (0.0, -rd),
                (0.0, rd),
                (-rd * 0.7, -rd * 0.7),
                (rd * 0.7, -rd * 0.7),
                (-rd * 0.7, rd * 0.7),
                (rd * 0.7, rd * 0.7),
            ] {
                ffi::DrawTextEx(font, p, v(bx + dx, y + dy), size, 0.0, rim);
            }
            let id = d * 0.45;
            for (dx, dy) in [
                (-id, 0.0),
                (id, 0.0),
                (0.0, -id),
                (0.0, id),
                (-id * 0.7, -id * 0.7),
                (id * 0.7, -id * 0.7),
                (-id * 0.7, id * 0.7),
                (id * 0.7, id * 0.7),
            ] {
                ffi::DrawTextEx(font, p, v(bx + dx, y + dy), size, 0.0, ink);
            }
            ffi::DrawTextEx(font, p, v(bx, y), size, 0.0, color);
        }
    });
}

/// Text in a box `w` wide, broken at spaces (English) or between characters
/// (Chinese). Returns the height used.
pub fn text_wrapped(s: &str, x: f32, y: f32, w: f32, size: f32, line_h: f32, color: Color, align: Align) -> f32 {
    let lines = wrap(s, w, size);
    let ax = match align {
        Align::Left => x,
        Align::Center => x + w / 2.0,
        Align::Right => x + w,
    };
    for (i, l) in lines.iter().enumerate() {
        text(l, ax, y + i as f32 * line_h, size, color, align);
    }
    lines.len() as f32 * line_h
}

/// The lines [`text_wrapped`] breaks `s` into.
pub fn wrap(s: &str, w: f32, size: f32) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    let cjk = s.chars().any(|c| c as u32 >= 0x2E80);
    let pieces: Vec<String> =
        if cjk { s.chars().map(String::from).collect() } else { s.split(' ').map(|p| format!("{p} ")).collect() };
    for p in pieces {
        let trial = format!("{cur}{p}");
        // Closing punctuation stays on the line before rather than starting one.
        let closing = cjk && matches!(p.as_str(), "，" | "。" | "、" | "）" | "」" | "』" | "；" | "：" | "！" | "？" | "%");
        if !cur.is_empty() && !closing && measure(trial.trim_end(), size) > w {
            lines.push(cur.trim_end().to_string());
            cur = p.trim_start().to_string();
        } else {
            cur = trial;
        }
    }
    if !cur.trim().is_empty() {
        lines.push(cur.trim_end().to_string());
    }
    lines
}

// ---- Interface text through rayui ---------------------------------------

/// Whether rayui draws interface text: it has the Runtime's Gizlet Sans
/// pair, which it reads from `GIZLET_FONT_DIR`. Without the pair rayui
/// would use its own bundled faces, so the game's atlas and its Noto Sans
/// SC Bold draw the text instead, as everywhere else in the game.
fn rayui_text() -> bool {
    static PAIR: OnceLock<bool> = OnceLock::new();
    *PAIR.get_or_init(|| {
        let Some(directory) = std::env::var_os("GIZLET_FONT_DIR").filter(|d| !d.is_empty()) else { return false };
        let directory = PathBuf::from(directory);
        !cfg!(target_os = "emscripten")
            && ["GizletSans-Regular.ttf", "GizletSans-Bold.ttf"].iter().all(|f| directory.join(f).is_file())
    })
}

/// Records the characters of `texts` before any is drawn, so rayui's
/// atlases hold them from the first frame that shows them.
pub fn ui_glyphs<'a>(texts: impl IntoIterator<Item = &'a str>) {
    if rayui_text() {
        with_painter(|p| {
            for t in texts {
                p.fonts.ensure(t);
            }
        });
    }
}

/// [`text`] for interface text: draws `s` in bold with its top at `y`. Returns its width.
pub fn ui_text(s: &str, x: f32, y: f32, size: f32, color: Color, align: Align) -> f32 {
    if !rayui_text() {
        return text(s, x, y, size, color, align);
    }
    with_painter(|p| {
        let w = p.measure(s, size, Weight::Bold);
        let x = match align {
            Align::Left => x,
            Align::Center => x - w / 2.0,
            Align::Right => x - w,
        };
        p.text(s, x, y, size, Weight::Bold, color)
    })
}

/// [`rrect`] drawn by rayui.
pub fn ui_rrect(x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
    with_painter(|p| p.rect(x, y, w, h, r, c));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shape_atlas_tiles_have_transparent_gutters_and_opaque_centers() {
        let px = shape_atlas_pixels();
        assert_eq!(px.len(), ATLAS_SZ * ATLAS_SZ * 4);
        let alpha = |x: usize, y: usize| px[(y * ATLAS_SZ + x) * 4 + 3];
        // Transparent outer borders on all tiles prevent bilinear bleed.
        for i in 0..ATLAS_SZ {
            assert_eq!(alpha(i, 0), 0);
            assert_eq!(alpha(i, ATLAS_SZ - 1), 0);
            assert_eq!(alpha(0, i), 0);
            assert_eq!(alpha(ATLAS_SZ - 1, i), 0);
        }
        // Disc center (32, 32), glow center (96, 32), and star center (96, 96) are opaque.
        assert_eq!(alpha(32, 32), 255);
        assert!(alpha(96, 32) >= 248);
        assert_eq!(alpha(96, 96), 255);
        // Star tile corners are transparent.
        assert_eq!(alpha(65, 65), 0);
        assert_eq!(alpha(126, 126), 0);
    }

    #[test]
    fn unpremultiply_and_bleed_recovers_rgb_and_prevents_dark_fringe() {
        // 2x1 image: left pixel is 50% premultiplied white (128, 128, 128, 128), right is transparent black.
        let mut px = vec![128, 128, 128, 128, 0, 0, 0, 0];
        unpremultiply_and_bleed(&mut px, 2, 1);
        assert_eq!(&px[0..4], &[255, 255, 255, 128]);
        // Transparent neighbor inherits white RGB while keeping alpha 0.
        assert_eq!(&px[4..8], &[255, 255, 255, 0]);
    }
}
