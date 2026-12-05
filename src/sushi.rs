//! The sushi, made in code. Every piece is shaped from a few smooth sheets:
//! rice pressed into a loaf, a slice of fish draped over it and drooping at
//! the ends, a band of nori round a block of tamago, the lobes of uni in a
//! nori boat, slices of sashimi leaning on a shiso leaf. All of them are
//! painted from one atlas drawn here at load time (rice grains, the fat lines
//! of salmon, the grain of tuna, octopus skin, prawn stripes and tail, the
//! layers of tamago, nori, uni, shiso, wasabi and daikon), so a piece is one
//! mesh on one texture and a plate still costs a single draw.
//!
//! Pieces stand on y = 0 with their length along z, about 0.65 units long;
//! `scene::food_at` scales them to the plate.

use crate::m3::{v3, M4, V3};
use crate::mesh::Builder;
use raylib_sys::Color;
use std::f32::consts::{PI, TAU};

/// The atlas is this many pixels square.
pub const ATLAS: usize = 512;

const WHITE: Color = Color { r: 255, g: 255, b: 255, a: 255 };

const fn shade(r: u8, g: u8, b: u8) -> Color {
    Color { r, g, b, a: 255 }
}

/// Every piece, by the model name its dish uses (full detail, for close-up card portraits).
pub fn models() -> Vec<(&'static str, Builder)> {
    models_lod(false)
}

/// Lighter meshes (~170–320 tris each) for belt plates and shelf props seen across the room.
pub fn belt_models() -> Vec<(&'static str, Builder)> {
    models_lod(true)
}

/// Turned rotational mesh from `(r, y)` profile rings (ordered from outer bottom up & into the
/// center) with a flat center cap, matching `restaurant.png`'s white ceramic patch `(0.55, 0.14)`.
fn lathe(sides: usize, rings: &[(f32, f32, V3)], center_y: f32) -> Builder {
    let mut b = Builder::default();
    let uv = (0.55, 0.14);
    let sc: Vec<(f32, f32)> = (0..=sides).map(|i| (i as f32 / sides as f32 * TAU).sin_cos()).collect();
    for pair in rings.windows(2) {
        let (r0, y0, n0_rz) = pair[0];
        let (r1, y1, n1_rz) = pair[1];
        for i in 0..sides {
            let (s0, c0) = sc[i];
            let (s1, c1) = sc[i + 1];
            let n_at = |s: f32, c: f32, nr: V3| v3(s * nr.x, nr.y, c * nr.x).norm();
            let v0 = b.vert(v3(s0 * r0, y0, c0 * r0), n_at(s0, c0, n0_rz), uv, WHITE);
            let v1 = b.vert(v3(s1 * r0, y0, c1 * r0), n_at(s1, c1, n0_rz), uv, WHITE);
            let v2 = b.vert(v3(s1 * r1, y1, c1 * r1), n_at(s1, c1, n1_rz), uv, WHITE);
            let v3i = b.vert(v3(s0 * r1, y1, c0 * r1), n_at(s0, c0, n1_rz), uv, WHITE);
            b.idx.extend([v0, v1, v2, v0, v2, v3i]);
        }
    }
    let &(ri, yi, _) = rings.last().unwrap();
    let up = v3(0.0, 1.0, 0.0);
    let ctr = b.vert(v3(0.0, center_y, 0.0), up, uv, WHITE);
    for i in 0..sides {
        let (s0, c0) = sc[i];
        let (s1, c1) = sc[i + 1];
        let a = b.vert(v3(s0 * ri, yi, c0 * ri), up, uv, WHITE);
        let c = b.vert(v3(s1 * ri, yi, c1 * ri), up, uv, WHITE);
        b.idx.extend([ctr, a, c]);
    }
    b
}

/// Low-poly belt plate (~60 tris vs 160 in `props.mesh`), exact bounds `r=0.475, h=0.10`.
pub fn plate_lod() -> Builder {
    lathe(
        12,
        &[
            (0.433, 0.0, v3(0.92, -0.38, 0.0)),
            (0.475, 0.10, v3(0.35, 0.94, 0.0)),
            (0.306, 0.03, v3(-0.2, 0.98, 0.0)),
        ],
        0.03,
    )
}

/// Low-poly counter-rim tea bowl (~56 tris vs 256 in `props.mesh`), exact bounds `r=0.375, h=0.30`.
pub fn bowl_lod() -> Builder {
    lathe(
        8,
        &[
            (0.22, 0.0, v3(0.85, -0.52, 0.0)),
            (0.375, 0.28, v3(0.95, 0.30, 0.0)),
            (0.32, 0.30, v3(0.0, 1.0, 0.0)),
            (0.18, 0.05, v3(-0.85, 0.52, 0.0)),
        ],
        0.05,
    )
}

fn models_lod(low: bool) -> Vec<(&'static str, Builder)> {
    vec![
        ("salmon_nigiri", nigiri(Skin::Salmon, 0.4, 0.11, low)),
        ("maguro_nigiri", nigiri(Skin::Tuna, 1.9, 0.09, low)),
        ("octopus_nigiri", octopus(low)),
        ("ebi_nigiri", prawn(low)),
        ("tamago_nigiri", tamago(low)),
        ("uni_gunkan", gunkan(low)),
        ("salmon_sashimi", sashimi(low)),
    ]
}

// ---- The pieces ------------------------------------------------------------

/// The rice under every nigiri: width, length and height.
const RICE: (f32, f32, f32) = (0.3, 0.5, 0.19);

/// Salmon or tuna: a slice cut on the slant, draped over the rice.
fn nigiri(skin: Skin, seed: f32, droop: f32, low: bool) -> Builder {
    let mut b = Builder::default();
    let (w, l, h) = RICE;
    rice(&mut b, w, l, h, seed, low);
    let (hw, hl, slant) = (0.165, 0.32, 0.3);
    let reach = hl + slant * hw;
    slab(
        &mut b,
        &Slab {
            edge: &|a| {
                let (x, z) = round_rect(a, 3.0);
                (x * hw, z * hl + x * hw * slant)
            },
            mid: &|x, z| h + 0.012 - droop * (z / hl).abs().powf(2.2) - 0.06 * (x / hw).powi(2),
            thick: (0.03, 0.012),
            rings: if low { (2, 1) } else { (6, 3) },
            sides: if low { 8 } else { 28 },
            paint: &|p| skin.uv(0.5 + p.x / (2.0 * hw), 0.5 + p.z / (2.0 * reach)),
            ..Slab::default()
        },
    );
    b
}

/// Octopus: a rippled slice, cream inside and maroon skin down both edges,
/// with suckers along them.
fn octopus(low: bool) -> Builder {
    let mut b = Builder::default();
    let (w, l, h) = RICE;
    rice(&mut b, w, l, h, 2.7, low);
    let (hw, hl) = (0.17, 0.33);
    let wave = |z: f32| 1.0 + 0.08 * (z / hl * 14.0).sin();
    let mid = move |x: f32, z: f32| {
        h + 0.012 - 0.1 * (z / hl).abs().powf(2.2) - 0.06 * (x / hw).powi(2) + 0.012 * (z / hl * 9.0).sin()
    };
    let top = 0.034;
    slab(
        &mut b,
        &Slab {
            edge: &|a| {
                let (x, z) = round_rect(a, 2.8);
                (x * hw * wave(z * hl), z * hl)
            },
            mid: &mid,
            thick: (top, 0.014),
            rings: if low { (2, 1) } else { (6, 3) },
            sides: if low { 8 } else { 28 },
            paint: &|p| Skin::Octopus.uv(0.5 + p.x / (2.0 * hw), 0.5 + p.z / (2.0 * hl)),
            ..Slab::default()
        },
    );
    if !low {
        for k in 0..8 {
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let z = -0.2 + 0.4 * k as f32 / 7.0;
            let x = side * hw * wave(z) * 0.74;
            let r = ((x.abs() / (hw * wave(z))).powf(2.8) + (z / hl).abs().powf(2.8)).powf(1.0 / 2.8);
            let y = mid(x, z) + top * (1.0 - r.powi(4)).max(0.0).sqrt() - 0.004;
            sucker(&mut b, v3(x, y, z), 0.028 - 0.004 * (z / 0.2).abs());
        }
    }
    b
}

/// One sucker: a pale ring round a dimple.
fn sucker(b: &mut Builder, at: V3, size: f32) {
    let place = move |u: f32, v: f32| {
        let a = u * TAU;
        let lift = (1.0 - v * v).max(0.0).sqrt() * (0.55 + 0.45 * smooth(0.15, 0.6, v));
        at + v3(a.cos() * v * size, 0.5 * size * lift, a.sin() * v * size)
    };
    surface(b, (8, 3), shade(250, 214, 220), &place, &|p| v3(p.x - at.x, 0.4 * size, p.z - at.z), &|_, _, _| {
        Skin::Plain.uv(0.5, 0.5)
    });
}

/// Prawn: a butterflied body striped red, narrowing to a fanned tail that
/// lifts off the rice.
fn prawn(low: bool) -> Builder {
    let mut b = Builder::default();
    let (w, l, h) = RICE;
    rice(&mut b, w, l, h, 4.1, low);
    let (hw, z0, z1) = (0.17, -0.32, 0.2);
    let (zc, hl) = ((z0 + z1) / 2.0, (z1 - z0) / 2.0);
    let width = move |z: f32| hw * (1.0 - 0.45 * ((z - z0) / (z1 - z0)).clamp(0.0, 1.0));
    let mid = move |x: f32, z: f32| {
        let groove = 0.012 * (-(x / 0.03).powi(2)).exp();
        h + 0.012 - 0.1 * (z / 0.3).abs().powf(2.2) - 0.06 * (x / width(z)).powi(2) - groove
    };
    slab(
        &mut b,
        &Slab {
            edge: &|a| {
                let (x, z) = round_rect(a, 3.0);
                let z = zc + z * hl;
                (x * width(z), z)
            },
            mid: &mid,
            thick: (0.026, 0.012),
            rings: if low { (2, 1) } else { (6, 3) },
            sides: if low { 8 } else { 28 },
            paint: &|p| Skin::Prawn.uv(0.5 + p.x / (2.0 * hw), (p.z - z0) / (z1 - z0)),
            ..Slab::default()
        },
    );
    let (tz, tl) = (z1 + 0.06, 0.1);
    let base = mid(0.0, z1 - 0.02) - 0.01;
    slab(
        &mut b,
        &Slab {
            edge: &|a| {
                let (x, z) = round_rect(a, 2.4);
                let fan = 0.03 + 0.075 * ((z + 1.0) / 2.0).powf(0.8);
                let notch = if z > 0.0 { 1.0 - 0.3 * (-(x / 0.3).powi(2)).exp() * z } else { 1.0 };
                (x * fan, z * tl * notch)
            },
            centre: (0.0, tz),
            mid: &|_, z| base + 0.07 * ((z - tz + tl) / (2.0 * tl)).clamp(0.0, 1.2),
            thick: (0.01, 0.008),
            rings: if low { (1, 1) } else { (4, 2) },
            sides: if low { 8 } else { 20 },
            paint: &|p| Skin::Tail.uv(0.5 + p.x / 0.22, (p.z - tz + tl) / (2.0 * tl)),
            ..Slab::default()
        },
    );
    b
}

/// Tamago: a block of layered omelette held on by a band of nori.
fn tamago(low: bool) -> Builder {
    let mut b = Builder::default();
    let (w, l, h) = RICE;
    rice(&mut b, w, l, h, 5.3, low);
    let (hw, hl) = (0.16, 0.31);
    let (top, under) = (0.06, 0.05);
    let mid = move |_: f32, z: f32| h + 0.035 - 0.03 * (z / hl).powi(2);
    slab(
        &mut b,
        &Slab {
            edge: &|a| {
                let (x, z) = round_rect(a, 6.0);
                (x * hw, z * hl)
            },
            mid: &mid,
            thick: (top, under),
            round: (10.0, 0.22),
            rings: if low { (2, 1) } else { (7, 3) },
            sides: if low { 8 } else { 28 },
            paint: &|p| {
                let low = mid(p.x, p.z) - under;
                Skin::Tamago.uv(0.5 + p.z / (2.0 * hl), 1.0 - (p.y - low) / (top + under))
            },
            ..Slab::default()
        },
    );
    band(&mut b, hw + 0.012, mid(0.0, 0.0) + top + 0.006, 0.045, low);
    b
}

/// A band of nori `half` wide each side of z = 0, round a piece `hw` wide
/// whose top is at `top`, down to near the plate on both sides.
fn band(b: &mut Builder, hw: f32, top: f32, half: f32, low: bool) {
    // The ends, at angles -0.12π and 1.12π, come down to `low`.
    let low_y = 0.04;
    let dip = (0.12 * PI).sin().powf(0.22);
    let yh = (top - low_y) / (1.0 + dip);
    let yc = top - yh;
    let at = move |u: f32, v: f32| {
        let a = PI * (-0.12 + 1.24 * u);
        let (s, c) = a.sin_cos();
        let x = hw * c.signum() * c.abs().powf(0.22);
        let y = yc + yh * s.signum() * s.abs().powf(0.22);
        v3(x, y, -half + 2.0 * half * v)
    };
    surface(b, (if low { 8 } else { 22 }, 1), WHITE, &at, &|p| v3(p.x, p.y - yc, 0.0), &|u, v, _| {
        Skin::Nori.uv(1.0 - (2.0 * u - 1.0).abs(), v)
    });
}

/// Uni gunkan: rice in a boat of nori, heaped with lobes of uni.
fn gunkan(low: bool) -> Builder {
    let mut b = Builder::default();
    let (hw, hl, h) = (0.17, 0.235, 0.19);
    let ring = move |a: f32, grow: f32, y: f32| {
        let (x, z) = round_rect(a, 2.3);
        let flare = 1.0 + 0.05 * y / h;
        v3(x * (hw + grow) * flare, y, z * (hl + grow) * flare)
    };
    let nori = |u: f32, v: f32| Skin::Nori.uv(1.0 - (2.0 * u - 1.0).abs(), v);
    let side = if low { 10 } else { 32 };
    let v_outer = if low { 1 } else { 2 };
    surface(&mut b, (side, v_outer), WHITE, &|u, v| ring(u * TAU, 0.0, v * h), &|p| v3(p.x, 0.0, p.z), &|u, v, _| nori(u, v));
    let inner = 0.006;
    surface(
        &mut b,
        (side, 1),
        shade(200, 200, 200),
        &|u, v| ring(u * TAU, -inner, 0.1 + v * (h - 0.1)),
        &|p| v3(-p.x, 0.0, -p.z),
        &|u, v, _| nori(u, v),
    );
    surface(&mut b, (side, 1), WHITE, &|u, v| ring(u * TAU, -inner * v, h), &|_| v3(0.0, 1.0, 0.0), &|u, _, _| {
        nori(u, 1.0)
    });
    let rice_top = 0.12;
    surface(
        &mut b,
        (side, v_outer),
        WHITE,
        &|u, v| {
            let p = ring(u * TAU, -inner, rice_top);
            v3(p.x * v, rice_top + 0.02 * (1.0 - v * v), p.z * v)
        },
        &|_| v3(0.0, 1.0, 0.0),
        &|_, _, p| Skin::Rice.uv(0.5 + p.x, 0.5 + p.z * 0.6),
    );
    for k in 0..5 {
        let z = -0.17 + 0.085 * k as f32;
        let sign = if k % 2 == 0 { 1.0 } else { -1.0 };
        let centre = v3(0.012 * sign, 0.175 + 0.03 * (1.0 - (z / 0.2).powi(2)), z);
        let place = M4::yaw(0.22 * sign + 0.1 * k as f32).then(&M4::translate(centre));
        lobe(&mut b, &place, (0.135 - 0.01 * (k as f32 - 2.0).abs(), 0.06, 0.066), k as f32, low);
    }
    b
}

/// A lobe of uni: a lumpy, bent ellipsoid `size` = (long, high, wide).
fn lobe(b: &mut Builder, place: &M4, (a, c, w): (f32, f32, f32), seed: f32, low: bool) {
    let at = move |u: f32, v: f32| {
        let (t, p) = (u * PI, v * TAU);
        let lump = 1.0 + 0.08 * t.sin() * (4.0 * t + seed).sin() * (3.0 * p + seed * 1.7).sin();
        let local = v3(a * t.cos(), c * t.sin() * p.sin() - 0.018 * t.cos().powi(2), w * t.sin() * p.cos()) * lump;
        place.point(local)
    };
    let centre = place.point(v3(0.0, 0.0, 0.0));
    let segs = if low { (5, 4) } else { (8, 8) };
    surface(b, segs, WHITE, &at, &|p| p - centre, &|u, v, _| Skin::Uni.uv(u, 1.0 - (2.0 * v - 1.0).abs()));
}

/// Golden sashimi: three thick slices of salmon leaning on each other on a
/// shiso leaf, with a heap of daikon and a dab of wasabi.
fn sashimi(low: bool) -> Builder {
    let mut b = Builder::default();
    let (lw, front, back) = (0.19, 0.22, 0.31);
    slab(
        &mut b,
        &Slab {
            edge: &|a| {
                let (s, c) = a.sin_cos();
                let z = if s > 0.0 { s * back } else { s * front };
                let teeth = 1.0 + 0.05 * ((a * 22.0).sin().abs() - 0.5);
                let width = lw * c.signum() * c.abs().powf(0.75) * (1.0 - 0.15 * s) * teeth;
                (width, z)
            },
            centre: (0.0, 0.02),
            mid: &|x, z| 0.01 + 0.04 * (x / lw).powi(2) + 0.015 * (z / back),
            thick: (0.004, 0.004),
            round: (2.0, 0.5),
            rings: if low { (2, 1) } else { (4, 2) },
            sides: if low { 12 } else { 28 },
            paint: &|p| Skin::Shiso.uv(0.5 + p.x / (2.0 * lw), 0.5 + (p.z - 0.02) / (front + back)),
            ..Slab::default()
        },
    );
    mound(&mut b, v3(-0.1, 0.02, 0.17), (0.075, 0.065, 0.07), Skin::Daikon, 0.8, low);
    for k in 0..3 {
        let place = M4::roll(-0.5).then(&M4::yaw(0.07 * (k as f32 - 1.0))).then(&M4::translate(v3(
            -0.1 + 0.095 * k as f32,
            0.09,
            0.0 - 0.02 * k as f32,
        )));
        slab(
            &mut b,
            &Slab {
                edge: &|a| {
                    let (x, z) = round_rect(a, 5.0);
                    (x * 0.085, z * 0.2)
                },
                mid: &|_, _| 0.0,
                thick: (0.032, 0.032),
                round: (6.0, 0.32),
                rings: if low { (2, 1) } else { (5, 4) },
                sides: if low { 10 } else { 24 },
                paint: &|p| Skin::Salmon.uv(0.5 + p.x / 0.17 * 0.8, 0.5 + p.z / 0.4 * 0.8 + 0.06 * k as f32),
                place,
                ..Slab::default()
            },
        );
    }
    mound(&mut b, v3(0.15, 0.025, -0.15), (0.045, 0.05, 0.04), Skin::Wasabi, 2.2, low);
    b
}

/// A small heap (wasabi, daikon) `size` = (wide, high, long), resting on `at`.
fn mound(b: &mut Builder, at: V3, (w, h, l): (f32, f32, f32), skin: Skin, seed: f32, low: bool) {
    let place = move |u: f32, v: f32| {
        let a = u * TAU;
        let r = 1.0 - (1.0 - v).powi(2);
        let twist = 1.0 + 0.1 * (3.0 * a + 6.0 * r + seed).sin() * r;
        let y = h * (1.0 - r * r).max(0.0).powf(0.6) * twist;
        at + v3(a.cos() * r * w, y, a.sin() * r * l)
    };
    let segs = if low { (8, 2) } else { (16, 3) };
    surface(b, segs, WHITE, &place, &|p| p - at + v3(0.0, 0.02, 0.0), &|_, _, p| {
        skin.uv(0.5 + (p.x - at.x) / (2.0 * w), 0.5 + (p.z - at.z) / (2.0 * l))
    });
}

// ---- Shapes ----------------------------------------------------------------

/// `(cos a, sin a)` pushed toward a square: the outline of a superellipse
/// with exponent `n` (2 is a circle).
fn round_rect(a: f32, n: f32) -> (f32, f32) {
    let (s, c) = a.sin_cos();
    (c.signum() * c.abs().powf(2.0 / n), s.signum() * s.abs().powf(2.0 / n))
}

/// Hermite step from 0 at `a` to 1 at `b`.
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A loaf of rice `w` wide, `l` long and `h` high, pressed by hand: a
/// rounded oblong, a little uneven. Its bottom is left open on the plate.
fn rice(b: &mut Builder, w: f32, l: f32, h: f32, seed: f32, low: bool) {
    let lump = move |a: f32| {
        0.5 * (3.0 * a + seed).sin() + 0.3 * (5.0 * a + 2.0 * seed).sin() + 0.2 * (8.0 * a + 3.0 * seed).sin()
    };
    let radius = move |v: f32| 1.0 - (1.0 - v).powi(2);
    let at = move |u: f32, v: f32| {
        let a = u * TAU;
        let r = radius(v);
        let (x, z) = round_rect(a, 2.6);
        let k = r * (1.0 + 0.03 * lump(a));
        let y = h * (1.0 - r.powi(6)).max(0.0).sqrt() * (1.0 + 0.05 * (6.0 * a + 4.0 * r + seed).sin() * r);
        v3(x * w / 2.0 * k, y, z * l / 2.0 * k)
    };
    let round = (w + l) / 4.0;
    let segs = if low { (8, 2) } else { (28, 6) };
    surface(b, segs, WHITE, &at, &|p| v3(p.x, p.y + 0.05, p.z), &|u, v, p| {
        Skin::Rice.uv(u, (p.y + (1.0 - radius(v)) * round) / (h + round))
    });
}

/// A slab: a top and a bottom sheet over an outline, meeting at a rounded
/// rim. Slices of fish, tamago, the tail, the leaf.
struct Slab<'a> {
    /// The outline at angle `a`, from `centre`; inside it, scaled by r in 0..1.
    edge: &'a dyn Fn(f32) -> (f32, f32),
    centre: (f32, f32),
    /// The height of the slab's middle at (x, z).
    mid: &'a dyn Fn(f32, f32) -> f32,
    /// Thickness above and below the middle.
    thick: (f32, f32),
    /// The rim's profile: thickness × (1 - r^m)^q.
    round: (f32, f32),
    /// Rings of the top and the bottom sheet, and spokes round them.
    rings: (usize, usize),
    sides: usize,
    /// Atlas coordinates of a point, in the slab's own frame.
    paint: &'a dyn Fn(V3) -> (f32, f32),
    /// Vertex colour underneath.
    under: Color,
    /// Where the slab goes.
    place: M4,
}

impl Default for Slab<'_> {
    fn default() -> Self {
        Slab {
            edge: &circle,
            centre: (0.0, 0.0),
            mid: &level,
            thick: (0.02, 0.02),
            round: (4.0, 0.5),
            rings: (6, 3),
            sides: 28,
            paint: &plain,
            under: shade(205, 205, 205),
            place: M4::ID,
        }
    }
}

fn circle(a: f32) -> (f32, f32) {
    let (s, c) = a.sin_cos();
    (c, s)
}

fn level(_: f32, _: f32) -> f32 {
    0.0
}

fn plain(_: V3) -> (f32, f32) {
    Skin::Plain.uv(0.5, 0.5)
}

fn slab(b: &mut Builder, s: &Slab) {
    for (side, rings, c) in [(1.0, s.rings.0, WHITE), (-1.0f32, s.rings.1, s.under)] {
        let local = |u: f32, v: f32| {
            let r = 1.0 - (1.0 - v).max(0.0).powf(2.5);
            let (ex, ez) = (s.edge)(u * TAU);
            let (x, z) = (s.centre.0 + ex * r, s.centre.1 + ez * r);
            let k = (1.0 - r.powf(s.round.0)).max(0.0).powf(s.round.1);
            let t = if side > 0.0 { s.thick.0 } else { s.thick.1 };
            v3(x, (s.mid)(x, z) + side * k * t, z)
        };
        let at = |u: f32, v: f32| s.place.point(local(u, v));
        let middle = s.place.point(v3(s.centre.0, (s.mid)(s.centre.0, s.centre.1), s.centre.1));
        let up = s.place.dir(v3(0.0, side, 0.0));
        surface(
            b,
            (s.sides, rings),
            c,
            &at,
            &|p| {
                let d = p - middle;
                d - up * d.dot(up) + up * 0.3
            },
            &|u, v, _| (s.paint)(local(u, v)),
        );
    }
}

/// Adds a surface over `(u, v)` in [0, 1]², `nu` × `nv` cells: `at` places
/// each point, `out` says roughly which way is outward from a point and `uv`
/// paints it. Normals come from the surface's slope, worked out just inside
/// `v`'s ends so that poles and knife edges still have one.
fn surface(
    b: &mut Builder,
    (nu, nv): (usize, usize),
    c: Color,
    at: &dyn Fn(f32, f32) -> V3,
    out: &dyn Fn(V3) -> V3,
    uv: &dyn Fn(f32, f32, V3) -> (f32, f32),
) {
    const E: f32 = 1e-3;
    let first = b.verts();
    for j in 0..=nv {
        let v = j as f32 / nv as f32;
        for i in 0..=nu {
            let u = i as f32 / nu as f32;
            let p = at(u, v);
            let w = v.clamp(0.004, 0.996);
            // Tiny differences: normalised here, as `V3::norm` treats anything
            // this short as zero.
            let n = (at(u + E, w) - at(u - E, w)).cross(at(u, w + E) - at(u, w - E));
            let o = out(p);
            let len = n.len();
            let n = if len < 1e-14 { o.norm() } else { n * (1.0 / len) };
            let n = if n.dot(o) < 0.0 { -n } else { n };
            b.vert(p, n, uv(u, v, p), c);
        }
    }
    let row = nu + 1;
    for j in 0..nv {
        for i in 0..nu {
            let a = first + j * row + i;
            face(b, [a, a + 1, a + row + 1]);
            face(b, [a, a + row + 1, a + row]);
        }
    }
}

/// Adds triangle `t`, wound to face the way its vertices' normals do; a
/// triangle with no area (at a pole) is left out.
fn face(b: &mut Builder, t: [usize; 3]) {
    let p = |i: usize| v3(b.pos[i * 3], b.pos[i * 3 + 1], b.pos[i * 3 + 2]);
    let n = |i: usize| v3(b.nrm[i * 3], b.nrm[i * 3 + 1], b.nrm[i * 3 + 2]);
    let f = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
    if f.len() < 1e-12 {
        return;
    }
    let t = if f.dot(n(t[0]) + n(t[1]) + n(t[2])) >= 0.0 { t } else { [t[0], t[2], t[1]] };
    b.idx.extend(t.map(|i| i as u16));
}

// ---- The atlas -------------------------------------------------------------

/// What a surface is painted with: a region of the atlas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Skin {
    Nori,
    Rice,
    Salmon,
    Tuna,
    Octopus,
    Prawn,
    Tamago,
    Uni,
    Shiso,
    Tail,
    Wasabi,
    Daikon,
    Plain,
}

impl Skin {
    const ALL: [Skin; 13] = [
        Skin::Nori,
        Skin::Rice,
        Skin::Salmon,
        Skin::Tuna,
        Skin::Octopus,
        Skin::Prawn,
        Skin::Tamago,
        Skin::Uni,
        Skin::Shiso,
        Skin::Tail,
        Skin::Wasabi,
        Skin::Daikon,
        Skin::Plain,
    ];

    /// Its rectangle in the atlas in pixels: x, y, width, height. Rice sits
    /// under nori so that its bottom edge, against the plate, darkens a
    /// little in the smallest mipmaps.
    fn rect(self) -> (f32, f32, f32, f32) {
        match self {
            Skin::Nori => (0.0, 0.0, 512.0, 32.0),
            Skin::Rice => (0.0, 32.0, 512.0, 128.0),
            Skin::Salmon => (0.0, 160.0, 128.0, 256.0),
            Skin::Tuna => (128.0, 160.0, 128.0, 256.0),
            Skin::Octopus => (256.0, 160.0, 128.0, 256.0),
            Skin::Prawn => (384.0, 160.0, 128.0, 256.0),
            Skin::Tamago => (0.0, 416.0, 128.0, 96.0),
            Skin::Uni => (128.0, 416.0, 128.0, 96.0),
            Skin::Shiso => (256.0, 416.0, 128.0, 96.0),
            Skin::Tail => (384.0, 416.0, 64.0, 48.0),
            Skin::Wasabi => (448.0, 416.0, 64.0, 48.0),
            Skin::Daikon => (384.0, 464.0, 64.0, 48.0),
            Skin::Plain => (448.0, 464.0, 64.0, 48.0),
        }
    }

    /// The atlas coordinates of `(s, t)` in the region, kept two pixels off
    /// its edges.
    fn uv(self, s: f32, t: f32) -> (f32, f32) {
        let (x, y, w, h) = self.rect();
        let n = ATLAS as f32;
        ((x + 2.0 + s.clamp(0.0, 1.0) * (w - 4.0)) / n, (y + 2.0 + t.clamp(0.0, 1.0) * (h - 4.0)) / n)
    }

    /// The colour at `(s, t)` in the region, each in 0..1.
    fn paint(self, s: f32, t: f32) -> [f32; 3] {
        let (_, _, w, h) = self.rect();
        match self {
            Skin::Nori => {
                let fibre = fbm(s * 90.0, t * 5.0, 11);
                let fleck = smooth(0.9, 0.97, hash((s * w / 2.0) as i32, (t * h / 2.0) as i32, 12));
                mix(scaled(hex(0x1B271D), 0.75 + 0.55 * fibre), hex(0x3F5C3B), 0.45 * fleck)
            }
            Skin::Rice => rice_grains(s * w, t * h, w),
            Skin::Salmon => {
                let base = mix(hex(0xF0612C), hex(0xFF8A4E), fbm(s * 3.0, t * 5.0, 31));
                let w = (t + (s - 0.5) * 0.6) * 6.5 + 0.35 * fbm(s * 2.0, t * 4.0, 32) + 0.2 * (s * PI).sin();
                let fat = 1.0 - smooth(0.05, 0.1, (w - w.round()).abs());
                let w2 = w + 0.5;
                let thin = (1.0 - smooth(0.012, 0.035, (w2 - w2.round()).abs())) * 0.5;
                let edge = smooth(0.35, 0.5, (s - 0.5).abs()) * 0.15;
                mix(base, hex(0xFFE4D2), (fat.max(thin) * 0.92).max(edge))
            }
            Skin::Tuna => {
                let base = mix(hex(0xA90F2A), hex(0xD42844), fbm(s * 3.0, t * 6.0, 41));
                let w = (t + (s - 0.5) * 0.45) * 10.0 + 0.5 * fbm(s * 2.0, t * 3.0, 42);
                let streak = (1.0 - smooth(0.02, 0.07, (w - w.round()).abs())) * 0.22;
                let sheen = 1.0 - 0.1 * ((s - 0.5) * 2.0).powi(2);
                scaled(mix(base, hex(0xF07A86), streak), sheen)
            }
            Skin::Octopus => {
                let wobble = 0.05 * (t * TAU * 7.0).sin() + 0.14 * (fbm(s * 4.0, t * 8.0, 51) - 0.5);
                let e = (s - 0.5).abs() * 2.0 + wobble;
                let flesh = mix(hex(0xFBF2EC), hex(0xF4D3D2), smooth(0.2, 0.6, e));
                let skin_col = mix(hex(0x962A4C), hex(0x5A1030), smooth(0.45, 0.7, fbm(s * 14.0, t * 28.0, 52)));
                mix(flesh, skin_col, smooth(0.42, 0.66, e))
            }
            Skin::Prawn => {
                let e = (s - 0.5).abs() * 2.0;
                let phase = t * 6.0 + 0.5 * e.powf(1.3);
                let stripe = 0.5 + 0.5 * (phase * TAU).cos();
                let red = smooth(0.3, 0.8, stripe) * smooth(0.03, 0.18, e) * (0.7 + 0.3 * e);
                let base = mix(hex(0xFFF2E8), hex(0xFFD8C0), e * 0.7);
                mix(base, mix(hex(0xF45A30), hex(0xE23A28), e), red)
            }
            Skin::Tail => {
                let ridge = 0.5 + 0.5 * (s * TAU * 4.0).cos();
                let base = mix(hex(0xF8804A), hex(0xD8382E), t.powf(1.4));
                scaled(mix(base, hex(0x701222), smooth(0.78, 0.96, t) * 0.85), 1.0 - 0.14 * ridge)
            }
            Skin::Tamago => {
                let up = 1.0 - t;
                let mut c = mix(hex(0xFAD04A), hex(0xFFE27E), fbm(s * 4.0, up * 3.0, 61));
                for k in 1..6 {
                    let y = k as f32 / 6.0 * 0.84 + 0.012 * (s * 23.0 + k as f32).sin();
                    c = mix(c, hex(0xE2A630), (1.0 - smooth(0.006, 0.022, (up - y).abs())) * 0.75);
                }
                let crust = mix(hex(0xE3A646), hex(0xB8742C), smooth(0.4, 0.75, fbm(s * 10.0, up * 3.0, 62)));
                mix(c, crust, smooth(0.86, 0.95, up))
            }
            Skin::Uni => {
                let bump = 1.0 - smooth(0.2, 0.9, cells(s * w, t * h, 6.0, 71));
                let c = mix(hex(0xE0741C), hex(0xFFB646), bump);
                scaled(c, 0.94 + 0.12 * fbm(s * 5.0, t * 5.0, 72))
            }
            Skin::Shiso => {
                let e = (s - 0.5).abs() * 2.0;
                let base = scaled(
                    mix(hex(0x4E9A35), hex(0x2D6A24), smooth(0.3, 1.0, e)),
                    0.9 + 0.2 * fbm(s * 6.0, t * 6.0, 81),
                );
                let vein = 1.0 - smooth(0.01, 0.03, (s - 0.5).abs());
                let phase = t * 6.0 + e * 1.4;
                let side = (1.0 - smooth(0.03, 0.09, (phase - phase.round()).abs()))
                    * smooth(0.04, 0.12, e)
                    * (1.0 - smooth(0.8, 1.0, e));
                mix(base, hex(0x9ED27A), vein.max(side * 0.6))
            }
            Skin::Wasabi => {
                let speck = smooth(0.85, 0.95, hash((s * w / 2.0) as i32, (t * h / 2.0) as i32, 91)) * 0.3;
                mix(mix(hex(0x86B23E), hex(0xB4D467), fbm(s * 8.0, t * 8.0, 92)), hex(0x55772A), speck)
            }
            Skin::Daikon => {
                let w = s * 14.0 + 0.8 * (t * 5.0 + s * 2.0).sin();
                let strand = (1.0 - smooth(0.05, 0.2, (w - w.round()).abs())) * 0.55;
                mix(hex(0xF8F8F2), hex(0xC7CEC6), strand)
            }
            Skin::Plain => [1.0, 1.0, 1.0],
        }
    }
}

/// Rice at pixel `(x, y)` of its region `width` pixels wide: overlapping
/// grains lit from one side, shadow between them. Tiles across the width.
fn rice_grains(x: f32, y: f32, width: f32) -> [f32; 3] {
    const CELL: f32 = 512.0 / 56.0;
    let across = (width / CELL).round() as i32;
    let (ci, cj) = ((x / CELL).floor() as i32, (y / CELL).floor() as i32);
    let mut best = f32::MAX;
    let mut lit = 0.0;
    for dj in -1..=1 {
        for di in -1..=1 {
            let (i, j) = (ci + di, cj + dj);
            let key = i.rem_euclid(across);
            for g in 0..2u32 {
                let ox = (i as f32 + 0.1 + 0.8 * hash(key, j, 21 + g * 7)) * CELL;
                let oy = (j as f32 + 0.1 + 0.8 * hash(key, j, 22 + g * 7)) * CELL;
                let (sa, ca) = (hash(key, j, 23 + g * 7) * PI).sin_cos();
                let (dx, dy) = (x - ox, y - oy);
                let (u, v) = ((dx * ca + dy * sa) / 6.2, (dy * ca - dx * sa) / 3.0);
                let d = (u * u + v * v).sqrt();
                if d < best {
                    best = d;
                    lit = (-u * 0.4 - v * 0.6) * 0.5;
                }
            }
        }
    }
    let grain = scaled(hex(0xFDFBF4), 1.0 - 0.16 * smooth(0.5, 1.0, best) + 0.05 * lit * (1.0 - best));
    mix(grain, hex(0xC9C6BC), smooth(0.92, 1.08, best))
}

/// The distance from `(x, y)` to the nearest of a jittered grid of points
/// `cell` pixels apart, as a fraction of `cell`.
fn cells(x: f32, y: f32, cell: f32, seed: u32) -> f32 {
    let (ci, cj) = ((x / cell).floor() as i32, (y / cell).floor() as i32);
    let mut best = f32::MAX;
    for dj in -1..=1 {
        for di in -1..=1 {
            let (i, j) = (ci + di, cj + dj);
            let ox = (i as f32 + 0.15 + 0.7 * hash(i, j, seed)) * cell;
            let oy = (j as f32 + 0.15 + 0.7 * hash(i, j, seed + 1)) * cell;
            best = best.min(((x - ox).powi(2) + (y - oy).powi(2)).sqrt() / cell);
        }
    }
    best
}

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h =
        (x as u32).wrapping_mul(0x27d4_eb2d) ^ (y as u32).wrapping_mul(0x1656_67b1) ^ seed.wrapping_mul(0x9e37_79b9);
    h = (h ^ (h >> 15)).wrapping_mul(0x85eb_ca6b);
    h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
    h ^= h >> 16;
    (h >> 8) as f32 / 16_777_216.0
}

fn noise(x: f32, y: f32, seed: u32) -> f32 {
    let (fx, fy) = (x.floor(), y.floor());
    let (i, j) = (fx as i32, fy as i32);
    let ease = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (ease(x - fx), ease(y - fy));
    let top = hash(i, j, seed) + (hash(i + 1, j, seed) - hash(i, j, seed)) * u;
    let low = hash(i, j + 1, seed) + (hash(i + 1, j + 1, seed) - hash(i, j + 1, seed)) * u;
    top + (low - top) * v
}

/// Four octaves of value noise, in 0..1.
fn fbm(x: f32, y: f32, seed: u32) -> f32 {
    let (mut sum, mut amp, mut f) = (0.0, 0.5, 1.0);
    for o in 0..4 {
        sum += amp * noise(x * f, y * f, seed * 4 + o);
        amp *= 0.5;
        f *= 2.0;
    }
    sum / 0.9375
}

fn hex(c: u32) -> [f32; 3] {
    [((c >> 16) & 255) as f32 / 255.0, ((c >> 8) & 255) as f32 / 255.0, (c & 255) as f32 / 255.0]
}

fn mix(a: [f32; 3], b: [f32; 3], k: f32) -> [f32; 3] {
    let k = k.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * k, a[1] + (b[1] - a[1]) * k, a[2] + (b[2] - a[2]) * k]
}

fn scaled(c: [f32; 3], k: f32) -> [f32; 3] {
    [c[0] * k, c[1] * k, c[2] * k]
}

/// The atlas's pixels, RGBA row by row, painted on the skinning workers
/// when there are any.
pub fn atlas() -> Vec<u8> {
    let mut px = vec![255u8; ATLAS * ATLAS * 4];
    let row = |(y, line): (usize, &mut [u8])| {
        for x in 0..ATLAS {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let c = Skin::ALL
                .iter()
                .find_map(|k| {
                    let (rx, ry, rw, rh) = k.rect();
                    (fx >= rx && fx < rx + rw && fy >= ry && fy < ry + rh)
                        .then(|| k.paint((fx - rx) / rw, (fy - ry) / rh))
                })
                .unwrap_or([1.0; 3]);
            for (i, v) in c.iter().enumerate() {
                line[x * 4 + i] = (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        }
    };
    if crate::hero::threads() > 1 {
        use rayon::prelude::*;
        px.par_chunks_mut(ATLAS * 4).enumerate().for_each(row);
    } else {
        px.chunks_mut(ATLAS * 4).enumerate().for_each(row);
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_regions_tile_the_atlas() {
        let area: f32 = Skin::ALL.iter().map(|k| k.rect().2 * k.rect().3).sum();
        assert_eq!(area, (ATLAS * ATLAS) as f32);
        for (i, a) in Skin::ALL.iter().enumerate() {
            let (ax, ay, aw, ah) = a.rect();
            assert!(ax + aw <= ATLAS as f32 && ay + ah <= ATLAS as f32, "{a:?} leaves the atlas");
            for b in &Skin::ALL[i + 1..] {
                let (bx, by, bw, bh) = b.rect();
                let apart = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn pieces_stand_on_the_plate_and_stay_light() {
        for (name, b) in models() {
            let (mut lo, mut hi) = (v3(f32::MAX, f32::MAX, f32::MAX), v3(f32::MIN, f32::MIN, f32::MIN));
            for p in b.pos.chunks(3) {
                lo = v3(lo.x.min(p[0]), lo.y.min(p[1]), lo.z.min(p[2]));
                hi = v3(hi.x.max(p[0]), hi.y.max(p[1]), hi.z.max(p[2]));
            }
            assert!(lo.y.abs() < 0.005, "{name} floats or sinks: lowest point {}", lo.y);
            assert!(hi.z - lo.z >= hi.x - lo.x, "{name} is not long along z");
            assert!((0.45..0.8).contains(&(hi.z - lo.z)), "{name} is {} long", hi.z - lo.z);
            assert!(b.tris() <= 1800, "{name} has {} triangles", b.tris());
            assert!(b.uv.iter().all(|t| (0.0..=1.0).contains(t)), "{name} reads outside the atlas");
        }
    }

    #[test]
    fn round_shapes_are_lit_from_outside() {
        let centre = v3(0.0, 0.2, 0.0);
        let mut lobes = Builder::default();
        lobe(&mut lobes, &M4::translate(centre), (0.13, 0.06, 0.066), 1.0, false);
        let mut loaf = Builder::default();
        rice(&mut loaf, 0.3, 0.5, 0.19, 1.0, false);
        for (name, b, from) in [("lobe", &lobes, centre), ("rice", &loaf, v3(0.0, -0.05, 0.0))] {
            for (p, n) in b.pos.chunks(3).zip(b.nrm.chunks(3)) {
                let d = v3(p[0], p[1], p[2]) - from;
                assert!(d.dot(v3(n[0], n[1], n[2])) > 0.0, "the {name} has a normal facing in at {p:?}");
            }
        }
    }

    #[test]
    fn belt_lod_pieces_stay_under_420_tris_and_face_out() {
        let mut all = belt_models();
        all.push(("plate#lod", plate_lod()));
        all.push(("bowl_small#lod", bowl_lod()));
        for (name, b) in all {
            assert!(b.tris() <= 420, "{name} belt LOD has {} triangles", b.tris());
            let p = |i: u16| v3(b.pos[i as usize * 3], b.pos[i as usize * 3 + 1], b.pos[i as usize * 3 + 2]);
            let n = |i: u16| v3(b.nrm[i as usize * 3], b.nrm[i as usize * 3 + 1], b.nrm[i as usize * 3 + 2]);
            for t in b.idx.chunks(3) {
                let f = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
                assert!(f.dot(n(t[0]) + n(t[1]) + n(t[2])) >= 0.0, "{name} belt LOD has a triangle facing in");
            }
        }
        assert!(plate_lod().tris() <= 64);
        assert!(bowl_lod().tris() <= 64);
    }

    #[test]
    fn triangles_face_out() {
        for (name, b) in models() {
            let p = |i: u16| v3(b.pos[i as usize * 3], b.pos[i as usize * 3 + 1], b.pos[i as usize * 3 + 2]);
            let n = |i: u16| v3(b.nrm[i as usize * 3], b.nrm[i as usize * 3 + 1], b.nrm[i as usize * 3 + 2]);
            for t in b.idx.chunks(3) {
                let f = (p(t[1]) - p(t[0])).cross(p(t[2]) - p(t[0]));
                assert!(f.dot(n(t[0]) + n(t[1]) + n(t[2])) >= 0.0, "{name} has a triangle facing in");
                for &i in t {
                    assert!((n(i).len() - 1.0).abs() < 1e-3, "{name} has a normal of length {}", n(i).len());
                }
            }
        }
    }
}
