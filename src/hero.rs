//! The playable visitors: rigged, animated KayKit characters (Kay Lousberg,
//! CC0) loaded from glTF, after gizlet/little-prince's `hero.rs`.
//!
//! raylib only reads the file. The body parts are merged into one mesh, the
//! bone matrices are worked out here from two blended animations, and the
//! vertices are skinned on the CPU into one of two buffers in turn, so a
//! frame never rewrites the buffer the GPU may still be reading. A full
//! stomach pushes the belly vertices outward before skinning.
//!
//! What skinning needs lives in a `Rig` that holds no raylib pointers, so
//! `animate` poses and skins every figure on screen at once on worker
//! threads (rayon), and only the upload stays on the main thread.

use crate::m3::{v3, M4, V3};
use crate::render::{Gl, Look};
use raylib_sys::{self as ffi, Mesh, Model, Texture2D, Transform};
use std::ffi::CString;
use std::path::Path;

type M = [f32; 16];

/// raymath's MatrixMultiply: `l` applied first, then `r`.
fn mul(l: &M, r: &M) -> M {
    let mut o = [0.0; 16];
    for i in 0..4 {
        for j in 0..4 {
            o[4 * i + j] = (0..4).map(|k| l[4 * i + k] * r[4 * k + j]).sum();
        }
    }
    o
}

fn scale(x: f32, y: f32, z: f32) -> M {
    [x, 0.0, 0.0, 0.0, 0.0, y, 0.0, 0.0, 0.0, 0.0, z, 0.0, 0.0, 0.0, 0.0, 1.0]
}

fn translate(x: f32, y: f32, z: f32) -> M {
    [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, x, y, z, 1.0]
}

/// raymath's QuaternionToMatrix.
fn rot(x: f32, y: f32, z: f32, w: f32) -> M {
    let (a2, b2, c2) = (x * x, y * y, z * z);
    let (ac, ab, bc) = (x * z, x * y, y * z);
    let (ad, bd, cd) = (w * x, w * y, w * z);
    [
        1.0 - 2.0 * (b2 + c2),
        2.0 * (ab + cd),
        2.0 * (ac - bd),
        0.0,
        2.0 * (ab - cd),
        1.0 - 2.0 * (a2 + c2),
        2.0 * (bc + ad),
        0.0,
        2.0 * (ac + bd),
        2.0 * (bc - ad),
        1.0 - 2.0 * (a2 + b2),
        0.0,
        0.0,
        0.0,
        0.0,
        1.0,
    ]
}

fn srt(t: &Transform) -> M {
    let (s, q, p) = (t.scale, t.rotation, t.translation);
    mul(&mul(&scale(s.x, s.y, s.z), &rot(q.x, q.y, q.z, q.w)), &translate(p.x, p.y, p.z))
}

fn srt_inv(t: &Transform) -> M {
    let (s, q, p) = (t.scale, t.rotation, t.translation);
    mul(&mul(&translate(-p.x, -p.y, -p.z), &rot(-q.x, -q.y, -q.z, q.w)), &scale(1.0 / s.x, 1.0 / s.y, 1.0 / s.z))
}

fn blend(a: &Transform, b: &Transform, k: f32) -> Transform {
    let l = |x: f32, y: f32| x + (y - x) * k;
    let (qa, mut qb) = (a.rotation, b.rotation);
    if qa.x * qb.x + qa.y * qb.y + qa.z * qb.z + qa.w * qb.w < 0.0 {
        qb = ffi::Quaternion { x: -qb.x, y: -qb.y, z: -qb.z, w: -qb.w };
    }
    let q = ffi::Quaternion { x: l(qa.x, qb.x), y: l(qa.y, qb.y), z: l(qa.z, qb.z), w: l(qa.w, qb.w) };
    let n = (q.x * q.x + q.y * q.y + q.z * q.z + q.w * q.w).sqrt().max(1e-6);
    Transform {
        translation: ffi::Vector3 {
            x: l(a.translation.x, b.translation.x),
            y: l(a.translation.y, b.translation.y),
            z: l(a.translation.z, b.translation.z),
        },
        rotation: ffi::Quaternion { x: q.x / n, y: q.y / n, z: q.z / n, w: q.w / n },
        scale: ffi::Vector3 { x: l(a.scale.x, b.scale.x), y: l(a.scale.y, b.scale.y), z: l(a.scale.z, b.scale.z) },
    }
}

/// What the visitor is doing this frame.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Idle,
    /// Walking at this many metres a second.
    Walk(f32),
    /// Taking a plate and eating, 0..1 through it.
    Eat(f32),
    Cheer,
    /// Knocked over: the hospital, or a skeleton falling apart.
    Down,
    /// A skeleton putting itself back together.
    Rise,
    Hurt,
}

#[derive(Clone, Copy)]
struct Track {
    anim: usize,
    t: f32,
    rate: f32,
    looped: bool,
}

struct Ids {
    idle: usize,
    walk: usize,
    run: usize,
    eat: usize,
    pick: usize,
    cheer: usize,
    down: usize,
    rise: usize,
    hurt: usize,
}

/// A clip's keyframes, `frames` × the rig's bones, copied out of raylib.
struct Clip {
    frames: usize,
    poses: Vec<Transform>,
}

/// Everything skinning needs, in plain memory: the bind pose, the clips, the
/// animation being played and the skinned vertices. It holds no raylib
/// pointers, so figures are posed and skinned on worker threads; only the
/// upload to the GPU stays on the thread that owns the GL context.
pub struct Rig {
    clips: Vec<Clip>,
    /// Each bone's bind pose, for bones or keyframes a clip lacks.
    rest: Vec<Transform>,
    bind_inv: Vec<M>,
    bind_pos: Vec<f32>,
    bind_nrm: Vec<f32>,
    /// How far each vertex moves out at a full belly.
    belly: Vec<f32>,
    bone_ids: Vec<u8>,
    wts: Vec<f32>,
    out_pos: Vec<f32>,
    out_nrm: Vec<f32>,
    bones: usize,
    hand: usize,
    head: Option<usize>,
    ids: Ids,
    cur: Track,
    prev: Option<(Track, f32)>,
    palette: Vec<[f32; 4]>,
    hand_pos: V3,
    head_pos: V3,
    /// Skinned since the mesh was last uploaded.
    fresh: bool,
}

pub struct Hero {
    _model: Model,
    meshes: [Mesh; 2],
    buf: usize,
    tex: Texture2D,
    rig: Rig,
    /// Model units from the feet to the top of the head.
    pub height: f32,
    foot: f32,
    /// The hand's position in model units, as last uploaded.
    pub hand_pos: V3,
    /// The head bone's position in model units, as last uploaded.
    pub head_pos: V3,
    /// Model units from the head bone up to the top of the head, standing.
    pub head_top: f32,
}

fn cname(raw: &[std::ffi::c_char]) -> String {
    let bytes: Vec<u8> = raw.iter().take_while(|&&c| c != 0).map(|&c| c as u8).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

impl Hero {
    pub fn load(path: &Path) -> Result<Hero, String> {
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let c = CString::new(path.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
        if !path.is_file() {
            return Err(format!("no model at {}", path.display()));
        }
        unsafe {
            let model = ffi::LoadModel(c.as_ptr());
            let mut count = 0;
            let anims = ffi::LoadModelAnimations(c.as_ptr(), &mut count);
            let bones = model.skeleton.boneCount as usize;
            if bones == 0 || anims.is_null() || count == 0 || bones > 64 {
                return Err(format!("{name}.glb has no usable skeleton or animations ({bones} bones, {count} clips)"));
            }
            let bone_names: Vec<String> = (0..bones).map(|i| cname(&(*model.skeleton.bones.add(i)).name)).collect();
            let (mut pos, mut nrm, mut uv, mut ids, mut w, mut idx) = (vec![], vec![], vec![], vec![], vec![], vec![]);
            let mut col: Vec<u8> = Vec::new();
            let mut tex = None;
            for m in 0..model.meshCount as usize {
                let mesh = *model.meshes.add(m);
                let n = mesh.vertexCount as usize;
                if mesh.boneIndices.is_null()
                    || mesh.boneWeights.is_null()
                    || mesh.normals.is_null()
                {
                    continue;
                }
                let bi = std::slice::from_raw_parts(mesh.boneIndices, n * 4);
                let bw = std::slice::from_raw_parts(mesh.boneWeights, n * 4);
                // Leave out what hangs on the hand slots: weapons and shields.
                if bw[0] == 1.0 && bone_names.get(bi[0] as usize).is_some_and(|b| b.starts_with("handslot")) {
                    continue;
                }
                let base = (pos.len() / 3) as u16;
                pos.extend_from_slice(std::slice::from_raw_parts(mesh.vertices, n * 3));
                nrm.extend_from_slice(std::slice::from_raw_parts(mesh.normals, n * 3));
                if mesh.texcoords.is_null() {
                    uv.extend(std::iter::repeat_n(0.5, n * 2));
                } else {
                    uv.extend_from_slice(std::slice::from_raw_parts(mesh.texcoords, n * 2));
                }
                // Untextured models colour each part with its material, in linear light.
                let c = (*(*model.materials.add(*model.meshMaterial.add(m) as usize)).maps).color;
                let g = |x: u8| ((x as f32 / 255.0).powf(1.0 / 2.2) * 255.0).round() as u8;
                for _ in 0..n {
                    col.extend([g(c.r), g(c.g), g(c.b), 255]);
                }
                ids.extend_from_slice(bi);
                w.extend_from_slice(bw);
                if mesh.indices.is_null() {
                    idx.extend((0..n as u16).map(|i| base + i));
                } else {
                    let tris = std::slice::from_raw_parts(mesh.indices, mesh.triangleCount as usize * 3);
                    idx.extend(tris.iter().map(|&i| base + i));
                }
                if tex.is_none() {
                    let mat = *model.materials.add(*model.meshMaterial.add(m) as usize);
                    tex = Some((*mat.maps).texture);
                }
            }
            let tex = tex.ok_or_else(|| format!("{name}.glb has no textured body"))?;
            ffi::SetTextureFilter(tex, ffi::TextureFilter::TEXTURE_FILTER_BILINEAR as i32);
            if crate::mesh::handheld_lod() {
                let nv = pos.len() / 3;
                let groups: Vec<u16> = (0..nv)
                    .map(|v| {
                        let mut best = 0usize;
                        for k in 1..4 {
                            if w[v * 4 + k] > w[v * 4 + best] {
                                best = k;
                            }
                        }
                        ids[v * 4 + best] as u16
                    })
                    .collect();
                let kept = crate::mesh::simplify(&mut pos, &mut nrm, &mut uv, &mut col, &mut idx, &groups, 0.42, 0.80);
                let mut new_ids = Vec::with_capacity(kept.len() * 4);
                let mut new_w = Vec::with_capacity(kept.len() * 4);
                for &old in &kept {
                    new_ids.extend_from_slice(&ids[old * 4..old * 4 + 4]);
                    new_w.extend_from_slice(&w[old * 4..old * 4 + 4]);
                }
                ids = new_ids;
                w = new_w;
            }
            let ys = pos.chunks(3).map(|p| p[1]);
            let (foot, top) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
            // The belly: vertices bound to the hips, spine and chest, in the
            // middle of the torso, move out, most at the front.
            let lower: Vec<String> = bone_names.iter().map(|b| b.to_lowercase()).collect();
            let torso: Vec<usize> = (0..bones)
                .filter(|&i| ["hips", "spine", "chest", "abdomen", "torso"].iter().any(|k| lower[i].contains(k)))
                .collect();
            let (y0, y1) = (foot + (top - foot) * 0.22, foot + (top - foot) * 0.55);
            let belly: Vec<f32> = (0..pos.len() / 3)
                .flat_map(|v| {
                    let k: f32 =
                        (0..4).filter(|&j| torso.contains(&(ids[v * 4 + j] as usize))).map(|j| w[v * 4 + j]).sum();
                    let (x, y, z) = (pos[v * 3], pos[v * 3 + 1], pos[v * 3 + 2]);
                    let mid = (y0 + y1) / 2.0;
                    let band = (1.0 - ((y - mid) / ((y1 - y0) / 2.0)).powi(2)).max(0.0);
                    let d = (x * x + z * z).sqrt().max(1e-3);
                    let front = 0.6 + 0.4 * (z / d).max(0.0);
                    let s = k * band * front * (top - foot) * 0.11;
                    [x / d * s, 0.0, z / d * s * 1.3]
                })
                .collect();
            let meshes = [0, 1].map(|_| upload(&pos, &nrm, &uv, &col, &idx));
            let rest: Vec<Transform> = (0..bones).map(|i| *model.skeleton.bindPose.add(i)).collect();
            let bind_inv = rest.iter().map(srt_inv).collect();
            let names: Vec<String> = (0..count as usize).map(|i| cname(&(*anims.add(i)).name)).collect();
            // The keyframes in plain memory, so any thread can read them.
            // A clip with fewer bones than the model keeps the rest in their
            // bind pose.
            let clips: Vec<Clip> = (0..count as usize)
                .map(|i| {
                    let a = &*anims.add(i);
                    let frames = a.keyframeCount.max(0) as usize;
                    let have = (a.boneCount.max(0) as usize).min(bones);
                    let mut poses = Vec::with_capacity(frames * bones);
                    for f in 0..frames {
                        poses.extend_from_slice(std::slice::from_raw_parts(*a.keyframePoses.add(f), have));
                        poses.extend_from_slice(&rest[have..]);
                    }
                    Clip { frames, poses }
                })
                .collect();
            ffi::UnloadModelAnimations(anims, count);
            // Clips are matched by name, ignoring case and any armature or
            // character prefix ("CharacterArmature|Idle", "Man_Idle"); an exact
            // name is preferred over a suffix.
            let norm: Vec<String> = names.iter().map(|n| n.rsplit('|').next().unwrap_or(n).to_lowercase()).collect();
            let find = |want: &[&str]| {
                want.iter()
                    .find_map(|w| {
                        let suffix = format!("_{w}");
                        norm.iter().position(|x| x == w).or_else(|| norm.iter().position(|x| x.ends_with(&suffix)))
                    })
                    .unwrap_or(0)
            };
            let ids_ = Ids {
                idle: find(&["idle", "unarmed_idle", "idle_neutral"]),
                walk: find(&["walking_a", "walk"]),
                run: find(&["running_a", "run"]),
                eat: find(&["use_item", "interact", "punch", "yes"]),
                pick: find(&["pickup", "interact", "punch_right", "punch"]),
                cheer: find(&["cheer", "wave", "clapping", "jump"]),
                down: find(&["death_c_skeletons", "lie_down", "death"]),
                rise: find(&["skeletons_awaken_standing", "lie_standup", "standing", "idle"]),
                hurt: find(&["hit_a", "hitrecieve", "hitreact", "no", "idle"]),
            };
            let hand = ["handslot.r", "hand.r", "wrist.r", "palm.r", "fist.r"]
                .iter()
                .find_map(|k| lower.iter().position(|b| b == k))
                .unwrap_or(0);
            let head = lower.iter().position(|b| b == "head");
            let rig = Rig {
                clips,
                rest,
                bind_inv,
                out_pos: pos.clone(),
                out_nrm: nrm.clone(),
                bind_pos: pos,
                bind_nrm: nrm,
                belly,
                bone_ids: ids,
                wts: w,
                bones,
                hand,
                head,
                cur: Track { anim: ids_.idle, t: 0.0, rate: 1.0, looped: true },
                ids: ids_,
                prev: None,
                palette: vec![[0.0; 4]; bones * 4],
                hand_pos: V3::default(),
                head_pos: V3::default(),
                fresh: false,
            };
            let mut h = Hero {
                _model: model,
                meshes,
                buf: 0,
                tex,
                rig,
                height: top - foot,
                foot,
                hand_pos: V3::default(),
                head_pos: V3::default(),
                head_top: 0.0,
            };
            h.rig.pose(0.0);
            h.upload();
            // Measure the standing figure, not the bind pose: the rig carries
            // its own scale.
            let ys = h.rig.out_pos.chunks(3).map(|p| p[1]);
            let (foot, top) = ys.fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(y), b.max(y)));
            h.foot = foot;
            h.height = top - foot;
            h.head_top = if h.rig.head.is_some() { (top - h.head_pos.y).max(0.0) } else { 0.0 };
            Ok(h)
        }
    }

    /// Advances the animation for `act`, with the belly `0..1` round, and
    /// skins and uploads the mesh, all on this thread. `animate` does many
    /// figures at once.
    pub fn update(&mut self, dt: f32, act: Act, belly: f32) {
        self.rig.advance(dt, act);
        self.rig.pose(belly);
        self.upload();
    }

    /// Advances the animation clock without skinning or uploading (used to run
    /// background idle figures at 30 Hz without drifting their animation time).
    pub fn advance_only(&mut self, dt: f32, act: Act) {
        self.rig.advance(dt, act);
    }

    /// Puts what the rig skinned into the buffer the GPU is not reading.
    fn upload(&mut self) {
        if !self.rig.fresh {
            return;
        }
        self.rig.fresh = false;
        self.hand_pos = self.rig.hand_pos;
        self.head_pos = self.rig.head_pos;
        self.buf ^= 1;
        let mesh = self.meshes[self.buf];
        for (slot, data) in [
            (ffi::RL_DEFAULT_SHADER_ATTRIB_LOCATION_POSITION, self.rig.out_pos.as_slice()),
            (ffi::RL_DEFAULT_SHADER_ATTRIB_LOCATION_NORMAL, self.rig.out_nrm.as_slice()),
        ] {
            unsafe {
                ffi::UpdateMeshBuffer(mesh, slot as i32, data.as_ptr().cast(), std::mem::size_of_val(data) as i32, 0)
            };
        }
    }

    /// The model matrix that stands the hero at `feet`, turned by `yaw`, `h` metres tall.
    pub fn place(&self, feet: V3, yaw: f32, h: f32) -> M4 {
        let k = h / self.height.max(1e-3);
        M4::translate(v3(0.0, -self.foot, 0.0))
            .then(&M4::scale(k, k, k))
            .then(&M4::yaw(yaw))
            .then(&M4::translate(feet))
    }

    pub fn draw(&self, gl: &Gl, m: &M4, look: &Look, ink: Option<f32>) {
        let mesh = self.meshes[self.buf];
        if let Some(w) = ink {
            gl.outline(mesh, m, w, crate::render::rgb(0x2A1A22));
        }
        gl.draw(mesh, Some(self.tex), m, look);
    }
}

impl Rig {
    fn duration(&self, i: usize) -> f32 {
        self.clips.get(i).map_or(1, |c| c.frames.max(1)) as f32 / 60.0
    }

    /// The bones' transforms `tr` puts them in.
    fn sample(&self, tr: &Track) -> Vec<Transform> {
        let Some(c) = self.clips.get(tr.anim).filter(|c| c.frames > 0) else {
            return self.rest.clone();
        };
        let n = c.frames;
        let f = (tr.t * 60.0).max(0.0);
        let (i0, k) = (f.floor() as usize, f.fract());
        let (i0, i1) = if tr.looped { (i0 % n, (i0 + 1) % n) } else { (i0.min(n - 1), (i0 + 1).min(n - 1)) };
        let (p0, p1) = (&c.poses[i0 * self.bones..][..self.bones], &c.poses[i1 * self.bones..][..self.bones]);
        p0.iter().zip(p1).map(|(a, b)| blend(a, b, k)).collect()
    }

    fn play(&mut self, anim: usize, rate: f32, looped: bool, fade: f32) {
        if anim == self.cur.anim {
            self.cur.rate = rate;
            return;
        }
        let t = if looped && self.cur.looped {
            self.cur.t / self.duration(self.cur.anim) * self.duration(anim)
        } else {
            0.0
        };
        self.prev = Some((self.cur, 1.0 - fade.clamp(0.01, 1.0)));
        self.cur = Track { anim, t, rate, looped };
    }

    /// Moves the animation on by `dt` for `act`.
    fn advance(&mut self, dt: f32, act: Act) {
        let ids = (
            self.ids.idle,
            self.ids.walk,
            self.ids.run,
            self.ids.eat,
            self.ids.pick,
            self.ids.cheer,
            self.ids.down,
            self.ids.rise,
            self.ids.hurt,
        );
        match act {
            Act::Idle => self.play(ids.0, 1.0, true, 1.0),
            Act::Walk(v) if v > 2.6 => self.play(ids.2, (v / 4.0).clamp(0.8, 1.3), true, 1.0),
            Act::Walk(v) => self.play(ids.1, (v / 1.7).clamp(0.6, 1.8), true, 1.0),
            Act::Eat(k) => {
                // Reach for the plate, then bring it to the mouth.
                let (anim, rate) =
                    if k < 0.3 { (ids.4, self.duration(ids.4) / 0.7) } else { (ids.3, self.duration(ids.3) / 0.9) };
                self.play(anim, rate, false, 1.0);
            }
            Act::Cheer => self.play(ids.5, 1.0, true, 1.0),
            Act::Down => self.play(ids.6, 1.0, false, 1.0),
            Act::Rise => self.play(ids.7, 1.4, false, 1.0),
            Act::Hurt => self.play(ids.8, 1.0, false, 1.0),
        }
        self.cur.t += dt * self.cur.rate;
        if let Some((p, k)) = &mut self.prev {
            p.t += dt * p.rate;
            *k += dt / 0.16;
            if *k >= 1.0 {
                self.prev = None;
            }
        }
    }

    /// Works out the bone matrices for the current pose and skins the vertices.
    fn pose(&mut self, belly: f32) {
        let mut pose = self.sample(&self.cur);
        if let Some((p, k)) = self.prev {
            let old = self.sample(&p);
            let k = k * k * (3.0 - 2.0 * k);
            pose = old.iter().zip(&pose).map(|(a, b)| blend(a, b, k)).collect();
        }
        if let Some(h) = pose.get(self.hand) {
            self.hand_pos = v3(h.translation.x, h.translation.y, h.translation.z);
        }
        if let Some(h) = self.head.and_then(|i| pose.get(i)) {
            self.head_pos = v3(h.translation.x, h.translation.y, h.translation.z);
        }
        for (b, t) in pose.iter().enumerate() {
            let m = mul(&self.bind_inv[b], &srt(t));
            for c in 0..4 {
                self.palette[b * 4 + c] = [m[c * 4], m[c * 4 + 1], m[c * 4 + 2], m[c * 4 + 3]];
            }
        }
        self.skin(belly.clamp(0.0, 1.2));
    }

    fn skin(&mut self, belly: f32) {
        let p = &self.palette;
        let has_belly = belly > 0.0;
        for v in 0..self.bind_pos.len() / 3 {
            let v3 = v * 3;
            let x = if has_belly { self.bind_pos[v3] + self.belly[v3] * belly } else { self.bind_pos[v3] };
            let y = self.bind_pos[v3 + 1];
            let z = if has_belly { self.bind_pos[v3 + 2] + self.belly[v3 + 2] * belly } else { self.bind_pos[v3 + 2] };
            let (nx, ny, nz) = (self.bind_nrm[v3], self.bind_nrm[v3 + 1], self.bind_nrm[v3 + 2]);
            let v4 = v * 4;
            let (w0, w1, w2, w3) = (self.wts[v4], self.wts[v4 + 1], self.wts[v4 + 2], self.wts[v4 + 3]);
            let (o, n) = if w1 == 0.0 && w2 == 0.0 && w3 == 0.0 && w0 != 0.0 {
                let b = self.bone_ids[v4] as usize * 4;
                let (c0, c1, c2, c3) = (p[b], p[b + 1], p[b + 2], p[b + 3]);
                (
                    [
                        w0 * (c0[0] * x + c1[0] * y + c2[0] * z + c3[0]),
                        w0 * (c0[1] * x + c1[1] * y + c2[1] * z + c3[1]),
                        w0 * (c0[2] * x + c1[2] * y + c2[2] * z + c3[2]),
                    ],
                    [
                        w0 * (c0[0] * nx + c1[0] * ny + c2[0] * nz),
                        w0 * (c0[1] * nx + c1[1] * ny + c2[1] * nz),
                        w0 * (c0[2] * nx + c1[2] * ny + c2[2] * nz),
                    ],
                )
            } else {
                let (mut o, mut n) = ([0.0f32; 3], [0.0f32; 3]);
                for k in 0..4 {
                    let w = self.wts[v4 + k];
                    if w == 0.0 {
                        continue;
                    }
                    let b = self.bone_ids[v4 + k] as usize * 4;
                    let (c0, c1, c2, c3) = (p[b], p[b + 1], p[b + 2], p[b + 3]);
                    for r in 0..3 {
                        o[r] += w * (c0[r] * x + c1[r] * y + c2[r] * z + c3[r]);
                        n[r] += w * (c0[r] * nx + c1[r] * ny + c2[r] * nz);
                    }
                }
                (o, n)
            };
            let inv_l = 1.0 / (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-6);
            self.out_pos[v3..v3 + 3].copy_from_slice(&o);
            self.out_nrm[v3..v3 + 3].copy_from_slice(&[n[0] * inv_l, n[1] * inv_l, n[2] * inv_l]);
        }
        self.fresh = true;
    }
}

// ---- Many figures at once ------------------------------------------------

/// Worker threads for skinning: `OVEREATEN_THREADS`, 3 by default, which on
/// the R36S's four cores leaves one for the audio thread and the GPU driver.
/// 1 skins on the main thread.
pub fn threads() -> usize {
    if cfg!(target_os = "emscripten") {
        return 1;
    }
    static N: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *N.get_or_init(|| std::env::var("OVEREATEN_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(3).max(1))
}

/// Starts the worker threads; call once at start-up.
pub fn start_threads() {
    if threads() > 1 {
        let built = rayon::ThreadPoolBuilder::new()
            .num_threads(threads())
            .thread_name(|i| format!("overeaten-skin-{i}"))
            .build_global();
        if let Err(e) = built {
            eprintln!("overeaten: no worker threads: {e}");
        }
    }
}

/// Moves each figure's animation on by `dt` and skins it, a figure to a
/// worker thread, then uploads the meshes on this thread, which owns the GL
/// context.
pub fn animate(dt: f32, jobs: &mut [(&mut Hero, Act, f32)]) {
    let mut rigs: Vec<(&mut Rig, Act, f32)> =
        jobs.iter_mut().map(|(h, act, belly)| (&mut h.rig, *act, *belly)).collect();
    animate_rigs(dt, &mut rigs, threads() > 1);
    for (h, _, _) in jobs.iter_mut() {
        h.upload();
    }
}

fn animate_rigs(dt: f32, rigs: &mut [(&mut Rig, Act, f32)], parallel: bool) {
    let work = |(rig, act, belly): &mut (&mut Rig, Act, f32)| {
        rig.advance(dt, *act);
        rig.pose(*belly);
    };
    if parallel && rigs.len() > 1 {
        use rayon::prelude::*;
        rigs.par_iter_mut().with_max_len(1).for_each(work);
    } else {
        rigs.iter_mut().for_each(work);
    }
}

/// `OVEREATEN_BENCH=skin`: poses and skins `figures` for `frames` frames on
/// one thread, then on the worker threads, and prints each one's time a frame.
pub fn bench(figures: &mut [&mut Hero], frames: usize) {
    let verts: Vec<usize> = figures.iter().map(|h| h.rig.bind_pos.len() / 3).collect();
    eprintln!("bench skin: {} figures of {:?} vertices, {frames} frames", figures.len(), verts);
    for parallel in [false, true] {
        let (mut work, mut up) = (0.0f64, 0.0f64);
        let mut longest = 0.0f64;
        for f in 0..frames + 30 {
            let t0 = std::time::Instant::now();
            let mut rigs: Vec<(&mut Rig, Act, f32)> = figures
                .iter_mut()
                .enumerate()
                .map(|(i, h)| (&mut h.rig, if (f / 60 + i) % 2 == 0 { Act::Idle } else { Act::Cheer }, 0.0))
                .collect();
            animate_rigs(1.0 / 60.0, &mut rigs, parallel);
            drop(rigs);
            let t1 = std::time::Instant::now();
            for h in figures.iter_mut() {
                h.upload();
            }
            let t2 = std::time::Instant::now();
            // The first frames warm the caches and start the threads.
            if f >= 30 {
                let w = (t1 - t0).as_secs_f64();
                work += w;
                longest = longest.max(w);
                up += (t2 - t1).as_secs_f64();
            }
        }
        let n = frames as f64;
        eprintln!(
            "bench skin {}: posing and skinning {:.3} ms a frame (longest {:.3}), uploading {:.3} ms",
            if parallel { format!("on {} worker threads", threads()) } else { "on one thread".into() },
            work / n * 1000.0,
            longest * 1000.0,
            up / n * 1000.0
        );
    }
}

fn upload(pos: &[f32], nrm: &[f32], uv: &[f32], col: &[u8], idx: &[u16]) -> Mesh {
    let b = crate::mesh::Builder {
        pos: pos.to_vec(),
        nrm: nrm.to_vec(),
        uv: uv.to_vec(),
        col: col.to_vec(),
        idx: idx.to_vec(),
    };
    b.upload(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A made-up figure: `bones` bones in a chain, `verts` vertices bound to
    /// two of them each, and three clips of wobbling bones, from `seed`.
    fn rig(seed: u32, bones: usize, verts: usize) -> Rig {
        let mut s = seed.wrapping_mul(2_654_435_761).max(1);
        let mut r = move || {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            (s % 10_000) as f32 / 10_000.0
        };
        let v3f = |x: f32, y: f32, z: f32| ffi::Vector3 { x, y, z };
        let tf = |p: ffi::Vector3, a: f32| Transform {
            translation: p,
            rotation: ffi::Quaternion { x: 0.0, y: (a / 2.0).sin(), z: 0.0, w: (a / 2.0).cos() },
            scale: v3f(1.0, 1.0, 1.0),
        };
        let rest: Vec<Transform> = (0..bones).map(|b| tf(v3f(0.0, b as f32 * 0.2, 0.0), 0.0)).collect();
        let clips = (0..3)
            .map(|c| {
                let frames = 20 + c * 7;
                let poses = (0..frames * bones)
                    .map(|i| tf(v3f(r() * 0.1, (i % bones) as f32 * 0.2 + r() * 0.05, r() * 0.1), r() * 1.5 - 0.75))
                    .collect();
                Clip { frames, poses }
            })
            .collect();
        let pos: Vec<f32> = (0..verts * 3).map(|_| r() * 2.0 - 1.0).collect();
        let nrm: Vec<f32> = (0..verts * 3).map(|_| r() * 2.0 - 1.0).collect();
        let bone_ids =
            (0..verts * 4).map(|i| if i % 4 < 2 { (r() * bones as f32) as u8 % bones as u8 } else { 0 }).collect();
        let wts: Vec<f32> = (0..verts)
            .flat_map(|_| {
                let a = r();
                [a, 1.0 - a, 0.0, 0.0]
            })
            .collect();
        Rig {
            clips,
            bind_inv: rest.iter().map(srt_inv).collect(),
            rest,
            belly: (0..verts * 3).map(|_| r() * 0.1).collect(),
            out_pos: pos.clone(),
            out_nrm: nrm.clone(),
            bind_pos: pos,
            bind_nrm: nrm,
            bone_ids,
            wts,
            bones,
            hand: bones - 1,
            head: Some(bones - 1),
            ids: Ids { idle: 0, walk: 1, run: 1, eat: 2, pick: 2, cheer: 1, down: 0, rise: 0, hurt: 2 },
            cur: Track { anim: 0, t: 0.0, rate: 1.0, looped: true },
            prev: None,
            palette: vec![[0.0; 4]; bones * 4],
            hand_pos: V3::default(),
            head_pos: V3::default(),
            fresh: false,
        }
    }

    /// Runs `frames` frames of six figures changing what they do, and returns
    /// every figure's skinned positions and normals as bits.
    fn run(parallel: bool, frames: usize) -> Vec<Vec<u32>> {
        let mut figures: Vec<Rig> = (0..6).map(|i| rig(i + 1, 12 + i as usize, 400 + 50 * i as usize)).collect();
        let acts = [Act::Idle, Act::Walk(1.5), Act::Walk(3.0), Act::Eat(0.2), Act::Eat(0.6), Act::Cheer, Act::Hurt];
        for f in 0..frames {
            let mut jobs: Vec<(&mut Rig, Act, f32)> = figures
                .iter_mut()
                .enumerate()
                .map(|(i, r)| (r, acts[(f / 9 + i) % acts.len()], (f as f32 * 0.01 + i as f32 * 0.1) % 1.2))
                .collect();
            animate_rigs(1.0 / 60.0, &mut jobs, parallel);
        }
        figures.iter().map(|r| r.out_pos.iter().chain(&r.out_nrm).map(|x| x.to_bits()).collect()).collect()
    }

    #[test]
    fn worker_threads_skin_exactly_as_one_thread_does() {
        let serial = run(false, 90);
        let parallel = run(true, 90);
        assert_eq!(serial.len(), parallel.len());
        for (i, (a, b)) in serial.iter().zip(&parallel).enumerate() {
            assert!(a == b, "figure {i} differs");
        }
        // The figures did move: their vertices are not where they were bound.
        let rested = rig(1, 12, 400);
        assert_ne!(serial[0], rested.bind_pos.iter().chain(&rested.bind_nrm).map(|x| x.to_bits()).collect::<Vec<_>>());
    }

    #[test]
    fn a_clip_without_keyframes_holds_the_bind_pose() {
        let mut r = rig(3, 5, 50);
        r.clips[1] = Clip { frames: 0, poses: Vec::new() };
        r.cur = Track { anim: 1, t: 0.3, rate: 1.0, looped: true };
        let pose = r.sample(&r.cur);
        assert_eq!(pose.len(), 5);
        assert_eq!(pose[2].translation.y, r.rest[2].translation.y);
        r.pose(0.5);
        assert!(r.fresh && r.out_pos.iter().all(|x| x.is_finite()));
    }
}
