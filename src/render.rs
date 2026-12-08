//! The 3D look: one toon shader for every surface (texture × vertex colour,
//! a two-step sun, up to six point lights and a rim of light), an ink outline
//! for the hero, soft blob shadows, the camera and the draw counters the
//! stats panel shows.
//!
//! Shaders are written once in GLSL ES 1.00 style and given a prefix for the
//! context raylib made: OpenGL ES 2 or 3 on Gizlet OS, OpenGL 3.3 on the
//! desktop (the same scheme as gizlet/little-prince).

use crate::m3::{v3, M4, V3};
use raylib_sys::{self as ffi, Color, Material, Mesh, Shader, Texture2D};
use std::cell::{Cell, RefCell};
use std::ffi::CString;

const GLES: bool = cfg!(any(feature = "gizlet-os", target_os = "emscripten"));
pub const LIGHTS: usize = 6;
const MAX_INST: usize = 32;

fn source(vertex: bool, body: &str) -> CString {
    let es3 = unsafe { ffi::rlGetVersion() } == ffi::rlGlVersion::RL_OPENGL_ES_30 as i32;
    let head = match (GLES, es3, vertex) {
        (true, false, true) => "#version 100\n",
        (true, false, false) => concat!(
            "#version 100\n#ifdef GL_FRAGMENT_PRECISION_HIGH\nprecision highp float;\n#else\nprecision mediump float;\n#endif\n",
            "#define FRAG gl_FragColor\n"
        ),
        (true, true, true) => "#version 300 es\n#define attribute in\n#define varying out\n#define texture2D texture\n",
        (true, true, false) => concat!(
            "#version 300 es\nprecision highp float;\n#define varying in\n#define texture2D texture\n",
            "out vec4 fragOut;\n#define FRAG fragOut\n"
        ),
        (false, _, true) => "#version 330\n#define attribute in\n#define varying out\n#define texture2D texture\n",
        (false, _, false) => {
            "#version 330\n#define varying in\n#define texture2D texture\nout vec4 fragOut;\n#define FRAG fragOut\n"
        }
    };
    CString::new(format!("{head}{body}")).expect("shader source")
}

fn load_shader(vs: Option<&str>, fs: &str) -> Shader {
    let vs = vs.map(|s| source(true, s));
    let fs = source(false, fs);
    let sh = unsafe { ffi::LoadShaderFromMemory(vs.as_ref().map_or(std::ptr::null(), |s| s.as_ptr()), fs.as_ptr()) };
    if sh.id == unsafe { ffi::rlGetShaderIdDefault() } {
        eprintln!("overeaten: a shader failed to compile; using raylib's default");
    }
    sh
}

/// A shader and the uniform locations asked for so far.
pub struct Uniforms {
    pub shader: Shader,
    locs: RefCell<Vec<(&'static str, i32)>>,
}

impl Uniforms {
    fn new(shader: Shader) -> Uniforms {
        Uniforms { shader, locs: RefCell::new(Vec::new()) }
    }
    fn loc(&self, name: &'static str) -> i32 {
        if let Some(&(_, l)) = self.locs.borrow().iter().find(|(n, _)| *n == name) {
            return l;
        }
        let c = CString::new(name).unwrap();
        let l = unsafe { ffi::GetShaderLocation(self.shader, c.as_ptr()) };
        self.locs.borrow_mut().push((name, l));
        l
    }
    fn set(&self, name: &'static str, v: *const f32, kind: ffi::ShaderUniformDataType, n: i32) {
        let l = self.loc(name);
        if l >= 0 {
            unsafe { ffi::SetShaderValueV(self.shader, l, v as _, kind as i32, n) };
        }
    }
    pub fn f(&self, name: &'static str, v: f32) {
        self.set(name, &v, ffi::ShaderUniformDataType::SHADER_UNIFORM_FLOAT, 1);
    }
    pub fn v4(&self, name: &'static str, v: [f32; 4]) {
        self.set(name, v.as_ptr(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, 1);
    }
}

const LIT_VS: &str = r#"
attribute vec3 vertexPosition;
attribute vec3 vertexNormal;
attribute vec2 vertexTexCoord;
attribute vec4 vertexColor;
uniform mat4 mvp;
uniform mat4 matModel;
uniform vec4 colDiffuse;
uniform vec2 uvShift;
uniform vec3 sunDir;
uniform vec3 sunCol;
uniform vec3 shadeCol;
uniform vec3 skyCol;
uniform vec3 camPos;
uniform float emissive;
uniform float rim;
uniform vec4 lights[6];
uniform vec3 lightCols[6];
uniform int lightCount;
varying vec2 vUV;
varying vec4 vCol;
varying vec3 vLight;
varying vec3 vRim;
void main() {
    vec3 wPos = (matModel * vec4(vertexPosition, 1.0)).xyz;
    vec3 n = normalize((matModel * vec4(vertexNormal, 0.0)).xyz);
    vUV = vertexTexCoord + uvShift;
    vCol = vertexColor * colDiffuse;
    // Two-step toon sun, sky fill, point lights and rim in the vertex shader:
    // flat room faces are exact and characters/sushi have dense triangles,
    // cutting fragment ALU on Mali-G31 by ~75%.
    float ndl = dot(n, sunDir);
    float lit = smoothstep(-0.05, 0.1, ndl) * 0.55 + smoothstep(0.3, 0.45, ndl) * 0.45;
    vec3 light = mix(shadeCol, sunCol, lit) + skyCol * (0.55 + 0.45 * n.y);
    for (int i = 0; i < 6; i++) {
        if (i >= lightCount) break;
        vec4 l = lights[i];
        vec3 d = l.xyz - wPos;
        float dist = length(d);
        float k = max(0.0, 1.0 - dist / l.w);
        light += lightCols[i] * k * k * 1.7 * (0.45 + 0.55 * max(dot(n, d / max(dist, 0.001)), 0.0));
    }
    vLight = light + vec3(emissive);
    if (rim > 0.0) {
        vec3 v = normalize(camPos - wPos);
        float rr = 1.0 - max(dot(n, v), 0.0);
        vRim = vec3(1.0, 0.93, 0.8) * smoothstep(0.62, 0.78, rr) * rim * (0.4 + 0.6 * lit);
    } else {
        vRim = vec3(0.0);
    }
    gl_Position = mvp * vec4(vertexPosition, 1.0);
}
"#;

const LIT_FS: &str = r#"
#ifdef GL_ES
precision mediump float;
#ifdef GL_FRAGMENT_PRECISION_HIGH
varying highp vec2 vUV;
#else
varying vec2 vUV;
#endif
#else
varying vec2 vUV;
#endif
varying vec4 vCol;
varying vec3 vLight;
varying vec3 vRim;
uniform sampler2D texture0;
uniform vec4 tint;
void main() {
    vec4 tex = texture2D(texture0, vUV);
    vec3 base = tex.rgb * vCol.rgb;
    if (tint.a > 0.0) {
        base = mix(base, tint.rgb, tint.a);
    }
    vec3 c = base * vLight + vRim;
    // Highlights roll off above 0.85 instead of clipping: coloured surfaces
    // scale as one and keep their hue, near-white ones roll off per channel
    // and stay white instead of taking on the light's tint.
    float m = max(c.r, max(c.g, c.b));
    if (m > 0.85) {
        vec3 o = max(c - 0.85, 0.0);
        vec3 each = min(c, vec3(0.85)) + 0.15 * o / (o + 0.15);
        float sat = 1.0 - min(base.r, min(base.g, base.b)) / max(max(base.r, max(base.g, base.b)), 0.001);
        c = mix(each, c * ((0.85 + 0.15 * (m - 0.85) / (m - 0.7)) / m), sat);
    }
    FRAG = vec4(c, tex.a * vCol.a);
}
"#;

/// Uniform-array instanced variant of `LIT_VS` (GL 3.3 / GLES 3.0): draws up to 32 belt plates
/// or belt sushi pieces in one `glDrawElementsInstanced` call with zero VBO uploads.
const INST_LIT_VS: &str = r#"
attribute vec3 vertexPosition;
attribute vec3 vertexNormal;
attribute vec2 vertexTexCoord;
attribute vec4 vertexColor;
uniform mat4 vpM;
uniform mat4 rootM;
uniform vec3 meshOff;
uniform vec4 instTr[32];
uniform vec2 instYaw[32];
uniform vec4 instCol[32];
uniform vec3 sunDir;
uniform vec3 sunCol;
uniform vec3 shadeCol;
uniform vec3 skyCol;
uniform vec3 camPos;
uniform float emissive;
uniform float rim;
uniform vec4 lights[6];
uniform vec3 lightCols[6];
uniform int lightCount;
varying vec2 vUV;
varying vec4 vCol;
varying vec3 vLight;
varying vec3 vRim;
void main() {
    vec4 tr = instTr[gl_InstanceID];
    vec2 sc = instYaw[gl_InstanceID];
    vec3 p = (vertexPosition + meshOff) * tr.w;
    vec3 lp = vec3(p.x * sc.y + p.z * sc.x, p.y, -p.x * sc.x + p.z * sc.y) + tr.xyz;
    vec3 ln = vec3(vertexNormal.x * sc.y + vertexNormal.z * sc.x, vertexNormal.y, -vertexNormal.x * sc.x + vertexNormal.z * sc.y);
    vec3 wPos = (rootM * vec4(lp, 1.0)).xyz;
    vec3 n = normalize((rootM * vec4(ln, 0.0)).xyz);
    vUV = vertexTexCoord;
    vCol = vertexColor * instCol[gl_InstanceID];
    float ndl = dot(n, sunDir);
    float lit = smoothstep(-0.05, 0.1, ndl) * 0.55 + smoothstep(0.3, 0.45, ndl) * 0.45;
    vec3 light = mix(shadeCol, sunCol, lit) + skyCol * (0.55 + 0.45 * n.y);
    for (int i = 0; i < 6; i++) {
        if (i >= lightCount) break;
        vec4 l = lights[i];
        vec3 d = l.xyz - wPos;
        float dist = length(d);
        float k = max(0.0, 1.0 - dist / l.w);
        light += lightCols[i] * k * k * 1.7 * (0.45 + 0.55 * max(dot(n, d / max(dist, 0.001)), 0.0));
    }
    vLight = light + vec3(emissive);
    if (rim > 0.0) {
        vec3 v = normalize(camPos - wPos);
        float rr = 1.0 - max(dot(n, v), 0.0);
        vRim = vec3(1.0, 0.93, 0.8) * smoothstep(0.62, 0.78, rr) * rim * (0.4 + 0.6 * lit);
    } else {
        vRim = vec3(0.0);
    }
    gl_Position = vpM * vec4(wPos, 1.0);
}
"#;

const INK_VS: &str = r#"
attribute vec3 vertexPosition;
attribute vec3 vertexNormal;
uniform mat4 mvp;
uniform float width;
void main() {
    vec4 c = mvp * vec4(vertexPosition, 1.0);
    vec4 dn = mvp * vec4(vertexNormal, 0.0);
    vec2 s = dn.xy * c.w - c.xy * dn.w;
    float l = length(s);
    s = l > 0.000001 ? s / l : vec2(0.0);
    c.xy += s * width * vec2(2.0 / 640.0, 2.0 / 480.0) * c.w;
    gl_Position = c;
}
"#;

const INK_FS: &str = r#"
uniform vec4 colDiffuse;
void main() {
    FRAG = colDiffuse;
}
"#;

/// A rainbow sheen over a card face, for the holographic cards: bands of
/// colour that drift with time and the card's tilt.
const HOLO_FS: &str = r#"
varying vec2 fragTexCoord;
varying vec4 fragColor;
uniform sampler2D texture0;
uniform vec4 colDiffuse;
uniform float time;
uniform float strength;
uniform float tilt;
uniform vec4 uvRect;
void main() {
    vec4 t = texture2D(texture0, fragTexCoord) * fragColor * colDiffuse;
    vec2 uv = (fragTexCoord - uvRect.xy) / max(uvRect.zw, vec2(0.0001));
    float p = uv.x * 1.2 + uv.y * 0.7 - time * 0.25 + tilt;
    vec3 rb = 0.5 + 0.5 * cos(6.2831 * (p + vec3(0.0, 0.33, 0.67)));
    float band = pow(0.5 + 0.5 * sin(p * 16.0), 4.0);
    float sweep = pow(max(0.0, 1.0 - abs(fract(p * 0.5) - 0.5) * 5.0), 2.0);
    vec3 col = t.rgb + rb * strength * (0.25 + 0.5 * band) + vec3(1.0) * sweep * strength * 0.6;
    FRAG = vec4(col * t.a, t.a);
}
"#;

/// The light of a scene.
#[derive(Clone, Copy)]
pub struct Lighting {
    pub sun_dir: V3,
    pub sun: Color,
    pub shade: Color,
    pub sky: Color,
    /// Point lights: position, radius (0 for none) and colour.
    pub lights: [(V3, f32, Color); LIGHTS],
}

impl Lighting {
    /// Warm late-afternoon light through the windows.
    pub fn day() -> Lighting {
        Lighting {
            sun_dir: v3(-0.35, 0.85, 0.4).norm(),
            sun: rgb(0xFFF1DC),
            shade: rgb(0x8D7FA0),
            sky: rgb(0x2A2633),
            lights: [(v3(0.0, 0.0, 0.0), 0.0, rgb(0)); LIGHTS],
        }
    }

    pub fn add_light(&mut self, p: V3, r: f32, c: Color) {
        if let Some(slot) = self.lights.iter_mut().find(|l| l.1 <= 0.0) {
            *slot = (p, r, c);
        }
    }
}

pub const fn rgb(hex: u32) -> Color {
    Color { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8, a: 255 }
}

pub fn vec3(c: Color) -> [f32; 3] {
    [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0]
}

pub fn scaled(c: Color, k: f32) -> Color {
    let s = |x: u8| (x as f32 * k).clamp(0.0, 255.0) as u8;
    Color { r: s(c.r), g: s(c.g), b: s(c.b), a: c.a }
}

/// How a mesh is drawn beyond its geometry.
#[derive(Clone, Copy)]
pub struct Look {
    pub color: Color,
    /// Mixed over the surface colour: (colour, amount).
    pub tint: (Color, f32),
    pub emissive: f32,
    pub rim: f32,
    pub uv_shift: (f32, f32),
}

impl Default for Look {
    fn default() -> Look {
        Look { color: rgb(0xFFFFFF), tint: (rgb(0), 0.0), emissive: 0.0, rim: 0.0, uv_shift: (0.0, 0.0) }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Counters {
    pub draws: u32,
    pub tris: u32,
}

#[derive(Clone, Copy, PartialEq)]
struct LookCache {
    tint: [f32; 4],
    emissive: f32,
    rim: f32,
    uv_shift: [f32; 2],
}

thread_local! {
    static CURRENT_VP: Cell<M4> = const { Cell::new(M4::ID) };
}

struct LitLocs {
    mvp: i32,
    mat_model: i32,
    col_diffuse: i32,
    tex0: i32,
    tint: i32,
    emissive: i32,
    rim: i32,
    uv_shift: i32,
    sun_dir: i32,
    sun_col: i32,
    shade_col: i32,
    sky_col: i32,
    cam_pos: i32,
    lights: i32,
    light_cols: i32,
    light_count: i32,
}

struct InkLocs {
    mvp: i32,
    col_diffuse: i32,
    width: i32,
}

struct InstShader {
    shader: Shader,
    vp_m: i32,
    root_m: i32,
    mesh_off: i32,
    inst_tr: i32,
    inst_yaw: i32,
    inst_col: i32,
    tex0: i32,
    tint: i32,
    emissive: i32,
    rim: i32,
    sun_dir: i32,
    sun_col: i32,
    shade_col: i32,
    sky_col: i32,
    cam_pos: i32,
    lights: i32,
    light_cols: i32,
    light_count: i32,
}

pub struct Gl {
    pub lit: Uniforms,
    pub ink: Uniforms,
    pub holo: Uniforms,
    inst: Option<InstShader>,
    lit_locs: LitLocs,
    ink_locs: InkLocs,
    last_look: Cell<Option<LookCache>>,
    last_col: Cell<Option<[f32; 4]>>,
    last_ink_width: Cell<f32>,
    lit_scope: Cell<bool>,
    lit_bound: Cell<bool>,
    bound_tex: Cell<u32>,
    bound_vao: Cell<u32>,
    lit_mat: Material,
    ink_mat: Material,
    pub white: Texture2D,
    pub shadow: Texture2D,
    pub halo: Texture2D,
    pub frame: Cell<Counters>,
    pub last: Cell<Counters>,
    pub cam_pos: Cell<V3>,
}

fn material(shader: Shader) -> Material {
    let mut m = unsafe { ffi::LoadMaterialDefault() };
    m.shader = shader;
    m
}

fn solid_texture(size: i32, f: impl Fn(f32, f32) -> (u8, u8, u8, u8)) -> Texture2D {
    let mut px = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (r, g, b, a) = f((x as f32 + 0.5) / size as f32, (y as f32 + 0.5) / size as f32);
            px.extend([r, g, b, a]);
        }
    }
    unsafe {
        let img = ffi::Image {
            data: px.as_mut_ptr().cast(),
            width: size,
            height: size,
            mipmaps: 1,
            format: ffi::PixelFormat::PIXELFORMAT_UNCOMPRESSED_R8G8B8A8 as i32,
        };
        let t = ffi::LoadTextureFromImage(img);
        ffi::SetTextureFilter(t, ffi::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
        t
    }
}

/// A texture made in code from `f(u, v)`, tiling.
pub fn make_texture(size: i32, f: impl Fn(f32, f32) -> (u8, u8, u8, u8)) -> Texture2D {
    let t = solid_texture(size, f);
    unsafe {
        ffi::SetTextureWrap(t, ffi::TextureWrap::TEXTURE_WRAP_REPEAT as i32);
    }
    t
}

fn vec4(c: Color) -> [f32; 4] {
    [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, c.a as f32 / 255.0]
}

impl Gl {
    pub fn new() -> Gl {
        let lit = Uniforms::new(load_shader(Some(LIT_VS), LIT_FS));
        let ink = Uniforms::new(load_shader(Some(INK_VS), INK_FS));
        let holo = Uniforms::new(load_shader(None, HOLO_FS));
        let lit_locs = LitLocs {
            mvp: lit.loc("mvp"),
            mat_model: lit.loc("matModel"),
            col_diffuse: lit.loc("colDiffuse"),
            tex0: lit.loc("texture0"),
            tint: lit.loc("tint"),
            emissive: lit.loc("emissive"),
            rim: lit.loc("rim"),
            uv_shift: lit.loc("uvShift"),
            sun_dir: lit.loc("sunDir"),
            sun_col: lit.loc("sunCol"),
            shade_col: lit.loc("shadeCol"),
            sky_col: lit.loc("skyCol"),
            cam_pos: lit.loc("camPos"),
            lights: lit.loc("lights"),
            light_cols: lit.loc("lightCols"),
            light_count: lit.loc("lightCount"),
        };
        let ink_locs = InkLocs {
            mvp: ink.loc("mvp"),
            col_diffuse: ink.loc("colDiffuse"),
            width: ink.loc("width"),
        };
        let can_inst = !GLES || unsafe { ffi::rlGetVersion() } == ffi::rlGlVersion::RL_OPENGL_ES_30 as i32;
        let inst = can_inst.then(|| {
            let sh = load_shader(Some(INST_LIT_VS), LIT_FS);
            if sh.id == unsafe { ffi::rlGetShaderIdDefault() } {
                return None;
            }
            let u = Uniforms::new(sh);
            Some(InstShader {
                shader: sh,
                vp_m: u.loc("vpM"),
                root_m: u.loc("rootM"),
                mesh_off: u.loc("meshOff"),
                inst_tr: u.loc("instTr"),
                inst_yaw: u.loc("instYaw"),
                inst_col: u.loc("instCol"),
                tex0: u.loc("texture0"),
                tint: u.loc("tint"),
                emissive: u.loc("emissive"),
                rim: u.loc("rim"),
                sun_dir: u.loc("sunDir"),
                sun_col: u.loc("sunCol"),
                shade_col: u.loc("shadeCol"),
                sky_col: u.loc("skyCol"),
                cam_pos: u.loc("camPos"),
                lights: u.loc("lights"),
                light_cols: u.loc("lightCols"),
                light_count: u.loc("lightCount"),
            })
        }).flatten();
        let white = solid_texture(4, |_, _| (255, 255, 255, 255));
        let shadow = solid_texture(64, |u, v| {
            let d = ((u - 0.5) * (u - 0.5) + (v - 0.5) * (v - 0.5)).sqrt() * 2.0;
            let a = (1.0 - d).clamp(0.0, 1.0);
            (20, 14, 24, (a * a * (3.0 - 2.0 * a) * 150.0) as u8)
        });
        let halo = solid_texture(64, |u, v| {
            let d = ((u - 0.5) * (u - 0.5) + (v - 0.5) * (v - 0.5)).sqrt() * 2.0;
            let a = (1.0 - d).clamp(0.0, 1.0);
            (255, 255, 255, (a * a * 255.0) as u8)
        });
        Gl {
            halo,
            lit_mat: material(lit.shader),
            ink_mat: material(ink.shader),
            lit,
            ink,
            holo,
            inst,
            lit_locs,
            ink_locs,
            last_look: Cell::new(None),
            last_col: Cell::new(None),
            last_ink_width: Cell::new(f32::NAN),
            lit_scope: Cell::new(false),
            lit_bound: Cell::new(false),
            bound_tex: Cell::new(0),
            bound_vao: Cell::new(0),
            white,
            shadow,
            frame: Cell::new(Counters::default()),
            last: Cell::new(Counters::default()),
            cam_pos: Cell::new(V3::default()),
        }
    }

    #[inline]
    unsafe fn set_u(loc: i32, v: *const std::ffi::c_void, kind: ffi::ShaderUniformDataType, n: i32) {
        if loc >= 0 {
            ffi::rlSetUniform(loc, v, kind as i32, n);
        }
    }

    /// Keeps the `lit` shader, VAO, and slot-0 texture bound across consecutive `draw` calls inside
    /// `f`, avoiding per-mesh `glUseProgram(0)` / `glBindVertexArray(0)` / `glBindTexture(0)` thrashing.
    pub fn with_lit(&self, f: impl FnOnce()) {
        let was = self.lit_scope.replace(true);
        f();
        self.lit_scope.set(was);
        if !was {
            self.unbind_lit();
        }
    }

    fn unbind_lit(&self) {
        if self.lit_bound.replace(false) {
            self.bound_tex.set(0);
            self.bound_vao.set(0);
            unsafe {
                ffi::rlDisableVertexArray();
                ffi::rlActiveTextureSlot(0);
                ffi::rlDisableTexture();
                ffi::rlDisableShader();
            }
        }
    }

    /// Ends the frame's counting; the stats panel reads `last`.
    pub fn end_frame(&self) {
        self.unbind_lit();
        self.last.set(self.frame.replace(Counters::default()));
    }

    fn count(&self, tris: i32) {
        let mut c = self.frame.get();
        c.draws += 1;
        c.tris += tris.max(0) as u32;
        self.frame.set(c);
    }

    /// Sets the lights for what follows.
    pub fn light(&self, l: &Lighting, cam: V3) {
        self.unbind_lit();
        let loc = &self.lit_locs;
        // Only the lights in use, first: the vertex shader stops at `lightCount`.
        let mut pos = [[0.0f32; 4]; LIGHTS];
        let mut col = [[0.0f32; 3]; LIGHTS];
        let mut count = 0i32;
        for &(p, r, c) in &l.lights {
            if r > 0.0 && (count as usize) < LIGHTS {
                pos[count as usize] = [p.x, p.y, p.z, r];
                col[count as usize] = vec3(c);
                count += 1;
            }
        }
        unsafe {
            ffi::rlEnableShader(self.lit.shader.id);
            Self::set_u(loc.sun_dir, l.sun_dir.arr().as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
            Self::set_u(loc.sun_col, vec3(l.sun).as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
            Self::set_u(loc.shade_col, vec3(l.shade).as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
            Self::set_u(loc.sky_col, vec3(l.sky).as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
            Self::set_u(loc.cam_pos, cam.arr().as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
            Self::set_u(loc.lights, pos.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, LIGHTS as i32);
            Self::set_u(loc.light_cols, col.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, LIGHTS as i32);
            Self::set_u(loc.light_count, (&count as *const i32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_INT, 1);
            if let Some(inst) = &self.inst {
                ffi::rlEnableShader(inst.shader.id);
                Self::set_u(inst.sun_dir, l.sun_dir.arr().as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
                Self::set_u(inst.sun_col, vec3(l.sun).as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
                Self::set_u(inst.shade_col, vec3(l.shade).as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
                Self::set_u(inst.sky_col, vec3(l.sky).as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
                Self::set_u(inst.cam_pos, cam.arr().as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
                Self::set_u(inst.lights, pos.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, LIGHTS as i32);
                Self::set_u(inst.light_cols, col.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, LIGHTS as i32);
                Self::set_u(inst.light_count, (&count as *const i32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_INT, 1);
            }
            ffi::rlDisableShader();
        }
        self.cam_pos.set(cam);
    }

    /// Draws one or more meshes sharing `tex`, `root`, and `look` via hardware instancing
    /// (`glDrawElementsInstanced` with uniform arrays — zero VBO uploads).
    /// Each entry is `(mesh, local_mesh_offset, instances)` where an instance is `(at, scale, yaw, color)`.
    /// Returns `false` if hardware instancing is unavailable (caller should fall back to `draw`).
    pub fn draw_instanced_group(
        &self,
        entries: &[(Mesh, V3, &[(V3, f32, f32, Color)])],
        tex: Option<Texture2D>,
        root: &M4,
        look: &Look,
    ) -> bool {
        let Some(inst) = &self.inst else { return false };
        if entries.iter().all(|(m, _, list)| m.vertexCount == 0 || m.triangleCount <= 0 || list.is_empty()) {
            return true;
        }
        if entries.iter().any(|(m, _, list)| !list.is_empty() && (m.vaoId == 0 || m.indices.is_null())) {
            return false;
        }
        self.unbind_lit();
        let tex_obj = tex.unwrap_or(self.white);
        let (tc, ta) = look.tint;
        let t3 = vec3(tc);
        let tint = [t3[0], t3[1], t3[2], ta];
        let vp = CURRENT_VP.with(Cell::get);
        unsafe {
            ffi::rlEnableShader(inst.shader.id);
            ffi::rlActiveTextureSlot(0);
            ffi::rlEnableTexture(tex_obj.id);
            let zero = 0i32;
            Self::set_u(inst.tex0, (&zero as *const i32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_INT, 1);
            Self::set_u(inst.tint, tint.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, 1);
            Self::set_u(inst.emissive, (&look.emissive as *const f32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_FLOAT, 1);
            Self::set_u(inst.rim, (&look.rim as *const f32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_FLOAT, 1);
            if inst.vp_m >= 0 {
                ffi::rlSetUniformMatrix(inst.vp_m, vp.rl());
            }
            if inst.root_m >= 0 {
                ffi::rlSetUniformMatrix(inst.root_m, root.rl());
            }
            let mut tr_buf = [[0.0f32; 4]; MAX_INST];
            let mut yaw_buf = [[0.0f32; 2]; MAX_INST];
            let mut col_buf = [[0.0f32; 4]; MAX_INST];
            for &(mesh, off, list) in entries {
                if mesh.vertexCount == 0 || mesh.triangleCount <= 0 || list.is_empty() {
                    continue;
                }
                if !ffi::rlEnableVertexArray(mesh.vaoId) {
                    ffi::rlActiveTextureSlot(0);
                    ffi::rlDisableTexture();
                    ffi::rlDisableShader();
                    return false;
                }
                Self::set_u(inst.mesh_off, off.arr().as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC3, 1);
                for chunk in list.chunks(MAX_INST) {
                    let n = chunk.len();
                    for (k, &(at, scale, yaw, color)) in chunk.iter().enumerate() {
                        tr_buf[k] = [at.x, at.y, at.z, scale];
                        let (s, c) = yaw.sin_cos();
                        yaw_buf[k] = [s, c];
                        col_buf[k] = vec4(color);
                    }
                    Self::set_u(inst.inst_tr, tr_buf.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, n as i32);
                    Self::set_u(inst.inst_yaw, yaw_buf.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC2, n as i32);
                    Self::set_u(inst.inst_col, col_buf.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, n as i32);
                    ffi::rlDrawVertexArrayElementsInstanced(0, mesh.triangleCount * 3, std::ptr::null(), n as i32);
                    self.count(mesh.triangleCount * n as i32);
                }
            }
            ffi::rlDisableVertexArray();
            ffi::rlActiveTextureSlot(0);
            ffi::rlDisableTexture();
            ffi::rlDisableShader();
        }
        true
    }

    /// Draws `mesh` with texture `tex` (None for plain colour) placed by `m`.
    pub fn draw(&self, mesh: Mesh, tex: Option<Texture2D>, m: &M4, look: &Look) {
        self.draw_tris(mesh, mesh.triangleCount, tex, m, look);
    }

    /// Draws the first `tris` triangles of `mesh` directly via rlgl, skipping `DrawMesh`'s
    /// unused 4×4 `MatrixInvert`, 12-map texture loop, and per-call shader/VAO teardown.
    pub fn draw_tris(&self, mesh: Mesh, tris: i32, tex: Option<Texture2D>, m: &M4, look: &Look) {
        if mesh.vertexCount == 0 || tris <= 0 {
            return;
        }
        let (tc, ta) = look.tint;
        let t = vec3(tc);
        let next = LookCache {
            tint: [t[0], t[1], t[2], ta],
            emissive: look.emissive,
            rim: look.rim,
            uv_shift: [look.uv_shift.0, look.uv_shift.1],
        };
        let col = vec4(look.color);
        let tex_obj = tex.unwrap_or(self.white);
        let loc = &self.lit_locs;
        if mesh.vaoId != 0 && !mesh.indices.is_null() {
            unsafe {
                if !self.lit_bound.get() {
                    ffi::rlEnableShader(self.lit.shader.id);
                    ffi::rlActiveTextureSlot(0);
                    let zero = 0i32;
                    Self::set_u(loc.tex0, (&zero as *const i32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_INT, 1);
                    self.lit_bound.set(true);
                    self.bound_tex.set(0);
                    self.bound_vao.set(0);
                }
                let vao_ok = if self.bound_vao.get() == mesh.vaoId {
                    true
                } else if ffi::rlEnableVertexArray(mesh.vaoId) {
                    self.bound_vao.set(mesh.vaoId);
                    true
                } else {
                    false
                };
                if vao_ok {
                    let prev = self.last_look.get();
                    if prev.is_none_or(|p| p.tint != next.tint) {
                        Self::set_u(loc.tint, next.tint.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, 1);
                    }
                    if prev.is_none_or(|p| p.emissive != next.emissive) {
                        Self::set_u(loc.emissive, (&next.emissive as *const f32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_FLOAT, 1);
                    }
                    if prev.is_none_or(|p| p.rim != next.rim) {
                        Self::set_u(loc.rim, (&next.rim as *const f32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_FLOAT, 1);
                    }
                    if prev.is_none_or(|p| p.uv_shift != next.uv_shift) {
                        Self::set_u(loc.uv_shift, next.uv_shift.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC2, 1);
                    }
                    self.last_look.set(Some(next));
                    if self.last_col.get() != Some(col) {
                        Self::set_u(loc.col_diffuse, col.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, 1);
                        self.last_col.set(Some(col));
                    }
                    if self.bound_tex.get() != tex_obj.id {
                        ffi::rlActiveTextureSlot(0);
                        ffi::rlEnableTexture(tex_obj.id);
                        self.bound_tex.set(tex_obj.id);
                    }
                    let mvp = CURRENT_VP.with(|vp| vp.get().mul(m));
                    if loc.mvp >= 0 {
                        ffi::rlSetUniformMatrix(loc.mvp, mvp.rl());
                    }
                    if loc.mat_model >= 0 {
                        ffi::rlSetUniformMatrix(loc.mat_model, m.rl());
                    }
                    ffi::rlDrawVertexArrayElements(0, tris * 3, std::ptr::null());
                    if !self.lit_scope.get() {
                        self.unbind_lit();
                    }
                    self.count(tris);
                    return;
                }
                self.unbind_lit();
            }
        }
        // Fallback for non-VAO / unindexed meshes.
        self.unbind_lit();
        let sh = self.lit.shader;
        unsafe {
            ffi::rlEnableShader(sh.id);
            Self::set_u(loc.tint, next.tint.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, 1);
            Self::set_u(loc.emissive, (&next.emissive as *const f32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_FLOAT, 1);
            Self::set_u(loc.rim, (&next.rim as *const f32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_FLOAT, 1);
            Self::set_u(loc.uv_shift, next.uv_shift.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC2, 1);
            ffi::rlDisableShader();
        }
        self.last_look.set(Some(next));
        self.last_col.set(None);
        let mat = self.lit_mat;
        let mut draw_mesh = mesh;
        draw_mesh.triangleCount = tris;
        unsafe {
            (*mat.maps).texture = tex_obj;
            (*mat.maps).color = look.color;
            ffi::DrawMesh(draw_mesh, mat, m.rl());
        }
        self.count(tris);
    }

    /// The ink outline of `mesh`: its back faces pushed out `width` canvas pixels.
    pub fn outline(&self, mesh: Mesh, m: &M4, width: f32, c: Color) {
        if mesh.vertexCount == 0 || mesh.triangleCount <= 0 {
            return;
        }
        self.unbind_lit();
        let loc = &self.ink_locs;
        if mesh.vaoId != 0 && !mesh.indices.is_null() {
            unsafe {
                ffi::rlDrawRenderBatchActive();
                ffi::rlSetCullFace(ffi::rlCullMode::RL_CULL_FACE_FRONT as i32);
                ffi::rlEnableShader(self.ink.shader.id);
                if ffi::rlEnableVertexArray(mesh.vaoId) {
                    if self.last_ink_width.get() != width {
                        Self::set_u(loc.width, (&width as *const f32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_FLOAT, 1);
                        self.last_ink_width.set(width);
                    }
                    let col = vec4(c);
                    Self::set_u(loc.col_diffuse, col.as_ptr().cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_VEC4, 1);
                    let mvp = CURRENT_VP.with(|vp| vp.get().mul(m));
                    if loc.mvp >= 0 {
                        ffi::rlSetUniformMatrix(loc.mvp, mvp.rl());
                    }
                    ffi::rlDrawVertexArrayElements(0, mesh.triangleCount * 3, std::ptr::null());
                    ffi::rlDisableVertexArray();
                    ffi::rlDisableShader();
                    ffi::rlSetCullFace(ffi::rlCullMode::RL_CULL_FACE_BACK as i32);
                    self.count(mesh.triangleCount);
                    return;
                }
                ffi::rlDisableShader();
                ffi::rlSetCullFace(ffi::rlCullMode::RL_CULL_FACE_BACK as i32);
            }
        }
        if self.last_ink_width.get() != width {
            unsafe {
                ffi::rlEnableShader(self.ink.shader.id);
                Self::set_u(loc.width, (&width as *const f32).cast(), ffi::ShaderUniformDataType::SHADER_UNIFORM_FLOAT, 1);
                ffi::rlDisableShader();
            }
            self.last_ink_width.set(width);
        }
        let mat = self.ink_mat;
        unsafe {
            (*mat.maps).color = c;
            ffi::rlDrawRenderBatchActive();
            ffi::rlSetCullFace(ffi::rlCullMode::RL_CULL_FACE_FRONT as i32);
            ffi::DrawMesh(mesh, mat, m.rl());
            ffi::rlDrawRenderBatchActive();
            ffi::rlSetCullFace(ffi::rlCullMode::RL_CULL_FACE_BACK as i32);
        }
        self.count(mesh.triangleCount);
    }

    /// A soft dark ellipse on the ground at `p`, `rx` by `rz` metres.
    pub fn shadow(&self, p: V3, rx: f32, rz: f32, alpha: f32) {
        self.shadows(&[(p, rx, rz, alpha)]);
    }

    /// Batches multiple ground shadow ellipses into one texture bind and quad draw.
    pub fn shadows(&self, ellipses: &[(V3, f32, f32, f32)]) {
        if ellipses.is_empty() {
            return;
        }
        self.unbind_lit();
        unsafe {
            ffi::rlSetTexture(self.shadow.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            ffi::rlNormal3f(0.0, 1.0, 0.0);
            for &(p, rx, rz, alpha) in ellipses {
                let a = (alpha.clamp(0.0, 1.0) * 255.0) as u8;
                let y = p.y + 0.012;
                ffi::rlColor4ub(255, 255, 255, a);
                ffi::rlTexCoord2f(0.0, 0.0);
                ffi::rlVertex3f(p.x - rx, y, p.z - rz);
                ffi::rlTexCoord2f(0.0, 1.0);
                ffi::rlVertex3f(p.x - rx, y, p.z + rz);
                ffi::rlTexCoord2f(1.0, 1.0);
                ffi::rlVertex3f(p.x + rx, y, p.z + rz);
                ffi::rlTexCoord2f(1.0, 0.0);
                ffi::rlVertex3f(p.x + rx, y, p.z - rz);
            }
            ffi::rlEnd();
            ffi::rlSetTexture(0);
        }
    }
}

impl Gl {
    /// Glowing discs facing the camera, each `(at, metres across, colour)`,
    /// added onto what is behind them. One flush for all of them: every
    /// flush takes another of the render batch's buffers, and once a frame
    /// has gone through them all the CPU waits for the GPU.
    pub fn halos(&self, view: &M4, discs: &[(V3, f32, Color)]) {
        if discs.is_empty() {
            return;
        }
        self.unbind_lit();
        let v = &view.0;
        let (right, up) = (v3(v[0], v[4], v[8]), v3(v[1], v[5], v[9]));
        unsafe {
            ffi::rlDrawRenderBatchActive();
            ffi::rlDisableDepthMask();
            ffi::rlEnableColorBlend();
            ffi::BeginBlendMode(ffi::BlendMode::BLEND_ADDITIVE as i32);
            ffi::rlSetTexture(self.halo.id);
            ffi::rlBegin(ffi::RL_QUADS as i32);
            for &(p, size, c) in discs {
                let (r, u) = (right * (size / 2.0), up * (size / 2.0));
                let q = [p - r - u, p + r - u, p + r + u, p - r + u];
                ffi::rlColor4ub(c.r, c.g, c.b, c.a);
                for (k, (tu, tv)) in [(0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.0, 0.0)].iter().enumerate() {
                    ffi::rlTexCoord2f(*tu, *tv);
                    ffi::rlVertex3f(q[k].x, q[k].y, q[k].z);
                }
            }
            ffi::rlEnd();
            ffi::rlSetTexture(0);
            ffi::rlDrawRenderBatchActive();
            ffi::EndBlendMode();
            ffi::rlDisableColorBlend();
            ffi::rlEnableDepthMask();
        }
    }
}

/// A perspective camera drawing into part of the framebuffer.
#[derive(Clone, Copy, Debug)]
pub struct Camera {
    pub eye: V3,
    pub target: V3,
    /// Vertical field of view in radians.
    pub fovy: f32,
}

impl Camera {
    pub fn view(&self) -> M4 {
        M4::look_at(self.eye, self.target, v3(0.0, 1.0, 0.0))
    }

    pub fn proj(&self, aspect: f32) -> M4 {
        M4::perspective(self.fovy, aspect, 0.1, 80.0)
    }

    /// Projection and view together, for placing 2D things over the scene.
    pub fn view_proj(&self, aspect: f32) -> M4 {
        self.proj(aspect).mul(&self.view())
    }
}

/// Starts drawing 3D into the framebuffer rectangle `(x, y, w, h)` (pixels
/// from the top left of a target `fb_h` tall). End with `end3d`.
///
/// Solids are drawn without blending: on Mali a blended draw cannot have its
/// hidden pixels skipped (Forward Pixel Kill) and costs more for each one
/// drawn. `blend_alpha` turns blending on for what needs it.
pub fn begin3d(cam: &Camera, x: i32, y: i32, w: i32, h: i32, fb_h: i32) {
    start3d(&cam.proj(w as f32 / h.max(1) as f32), cam, x, fb_h - y - h, w, h);
}

/// Extends the canvas projection to the full window.
pub fn begin3d_wide(cam: &Camera, x: i32, y: i32, w: i32, h: i32, fb_w: i32, fb_h: i32) {
    let (fw, fh) = (fb_w.max(1) as f32, fb_h.max(1) as f32);
    let sx = w as f32 / fw;
    let sy = h as f32 / fh;
    let tx = (x as f32 + w as f32 / 2.0) * 2.0 / fw - 1.0;
    let ty = 1.0 - (y as f32 + h as f32 / 2.0) * 2.0 / fh;
    let fit = M4([sx, 0.0, 0.0, 0.0, 0.0, sy, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, tx, ty, 0.0, 1.0]);
    let projection = fit.mul(&cam.proj(w as f32 / h.max(1) as f32));
    start3d(&projection, cam, 0, 0, fb_w, fb_h);
}

fn start3d(p: &M4, cam: &Camera, x: i32, y: i32, w: i32, h: i32) {
    let v = cam.view();
    CURRENT_VP.with(|vp| vp.set(p.mul(&v)));
    unsafe {
        ffi::rlDrawRenderBatchActive();
        ffi::rlViewport(x, y, w, h);
        ffi::rlMatrixMode(ffi::RL_PROJECTION as i32);
        ffi::rlPushMatrix();
        ffi::rlLoadIdentity();
        ffi::rlMultMatrixf(p.0.as_ptr());
        ffi::rlMatrixMode(ffi::RL_MODELVIEW as i32);
        ffi::rlLoadIdentity();
        ffi::rlMultMatrixf(v.0.as_ptr());
        ffi::rlEnableDepthTest();
        ffi::rlEnableBackfaceCulling();
        ffi::rlDisableColorBlend();
    }
}

/// Ends `begin3d` and gives the whole target `fb_w`×`fb_h` back.
pub fn end3d(fb_w: i32, fb_h: i32) {
    unsafe {
        ffi::EndMode3D();
        ffi::rlEnableColorBlend();
        ffi::rlViewport(0, 0, fb_w, fb_h);
    }
}

/// Draws what `f` draws blended over the solids, without writing depth.
pub fn blend_alpha(f: impl FnOnce()) {
    unsafe {
        ffi::rlDrawRenderBatchActive();
        ffi::rlDisableDepthMask();
        ffi::rlEnableColorBlend();
    }
    f();
    unsafe {
        ffi::rlDrawRenderBatchActive();
        ffi::rlDisableColorBlend();
        ffi::rlEnableDepthMask();
    }
}
