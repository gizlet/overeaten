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

/// Releases rayui's font atlases; call before the window closes.
pub fn unload() {
    PAINTER.with(|p| p.borrow_mut().take());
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

// ---- Shapes ------------------------------------------------------------

pub fn rect(x: f32, y: f32, w: f32, h: f32, c: Color) {
    unsafe { ffi::DrawRectangleRec(Rectangle { x, y, width: w, height: h }, c) }
}

fn segs(r: f32) -> i32 {
    ((r / 1.5) as i32).clamp(6, 24)
}

pub fn rrect(x: f32, y: f32, w: f32, h: f32, r: f32, c: Color) {
    if w <= 0.0 || h <= 0.0 || c.a == 0 {
        return;
    }
    let roundness = (2.0 * r / w.min(h)).min(1.0);
    unsafe { ffi::DrawRectangleRounded(Rectangle { x, y, width: w, height: h }, roundness, segs(r), c) }
}

pub fn rrect_lines(x: f32, y: f32, w: f32, h: f32, r: f32, thick: f32, c: Color) {
    if w <= thick || h <= thick || c.a == 0 {
        return;
    }
    let (x, y, w, h) = (x + thick / 2.0, y + thick / 2.0, w - thick, h - thick);
    let roundness = (2.0 * (r - thick / 2.0).max(0.5) / w.min(h)).min(1.0);
    unsafe { ffi::DrawRectangleRoundedLinesEx(Rectangle { x, y, width: w, height: h }, roundness, segs(r), thick, c) }
}

pub fn circle(x: f32, y: f32, r: f32, c: Color) {
    unsafe { ffi::DrawCircleV(v(x, y), r, c) }
}

/// A regular polygon of `sides` around `(x, y)`, `r` to its corners, turned by `deg`.
pub fn poly(x: f32, y: f32, sides: i32, r: f32, deg: f32, c: Color) {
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
    // Cut at the corners, so every piece is a straight quad.
    let mut cuts = vec![a0];
    let mut v = deg + ((a0 - deg) / step).floor() * step + step;
    while v < a1 {
        if v > a0 {
            cuts.push(v);
        }
        v += step;
    }
    cuts.push(a1);
    for w in cuts.windows(2) {
        let (p0, p1, q0, q1) = (at(w[0], r1), at(w[1], r1), at(w[0], r0), at(w[1], r0));
        tri(p0, p1, q1, c);
        tri(p0, q1, q0, c);
    }
}

/// A ring between two radii, from `a0` to `a1` degrees (0 is right, clockwise on screen).
pub fn ring(x: f32, y: f32, r0: f32, r1: f32, a0: f32, a1: f32, c: Color) {
    unsafe { ffi::DrawRing(v(x, y), r0, r1, a0, a1, segs(r1) * 2, c) }
}

pub fn line(x1: f32, y1: f32, x2: f32, y2: f32, thick: f32, c: Color) {
    unsafe { ffi::DrawLineEx(v(x1, y1), v(x2, y2), thick, c) }
}

/// A filled triangle in any winding.
pub fn tri(a: (f32, f32), b: (f32, f32), c: (f32, f32), col: Color) {
    let cross = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
    let (b, c) = if cross > 0.0 { (c, b) } else { (b, c) };
    unsafe { ffi::DrawTriangle(v(a.0, a.1), v(b.0, b.1), v(c.0, c.1), col) }
}

pub fn grad_v(x: f32, y: f32, w: f32, h: f32, top: Color, bottom: Color) {
    unsafe { ffi::DrawRectangleGradientEx(Rectangle { x, y, width: w, height: h }, top, bottom, bottom, top) }
}

pub fn grad_h(x: f32, y: f32, w: f32, h: f32, left: Color, right: Color) {
    unsafe { ffi::DrawRectangleGradientEx(Rectangle { x, y, width: w, height: h }, left, left, right, right) }
}

/// A soft round light that fades to nothing at `r`.
pub fn glow(x: f32, y: f32, r: f32, c: Color) {
    unsafe { ffi::DrawCircleGradient(v(x, y), r, c, fade(c, 0.0)) }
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
    let d = thick;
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
        text(s, x + dx, y + dy, size, outline, align);
    }
    text(s, x, y, size, color, align)
}

/// Text in a box `w` wide, broken at spaces (English) or between characters
/// (Chinese). Returns the height used.
pub fn text_wrapped(s: &str, x: f32, y: f32, w: f32, size: f32, line_h: f32, color: Color, align: Align) -> f32 {
    let mut lines: Vec<String> = Vec::new();
    let mut cur = String::new();
    let cjk = s.chars().any(|c| c as u32 >= 0x2E80);
    let pieces: Vec<String> =
        if cjk { s.chars().map(String::from).collect() } else { s.split(' ').map(|p| format!("{p} ")).collect() };
    for p in pieces {
        let trial = format!("{cur}{p}");
        if !cur.is_empty() && measure(trial.trim_end(), size) > w {
            lines.push(cur.trim_end().to_string());
            cur = p.trim_start().to_string();
        } else {
            cur = trial;
        }
    }
    if !cur.trim().is_empty() {
        lines.push(cur.trim_end().to_string());
    }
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
