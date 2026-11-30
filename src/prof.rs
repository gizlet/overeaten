//! A frame profiler for `OVEREATEN_PROFILE`, after gizlet/little-prince.
//!
//! Every three seconds it prints to stderr the average frame time, the main
//! thread's CPU time, the draw calls and triangles the 3D layer submitted and
//! the render batch flushes a frame. raylib moves its batch to the next of
//! its vertex buffers at every flush, empty or not, so the flushes are read
//! from how far `currentBuffer` moved; run with `OVEREATEN_BATCH` at a prime
//! above the flushes (251) so the count does not wrap. More flushes than
//! buffers means a frame rewrites a buffer the GPU may still read, and
//! Panfrost makes the CPU wait for it.
//!
//! `1` also splits the frame into stages, waiting for the GPU (glFinish) at
//! each mark; `2` prints the totals only. `OVEREATEN_SKIP` names parts to
//! leave out, for measuring their cost.

use raylib_sys::{self as ffi, rlRenderBatch};
use std::cell::RefCell;
use std::sync::atomic::{AtomicPtr, Ordering};

static BATCH: AtomicPtr<rlRenderBatch> = AtomicPtr::new(std::ptr::null_mut());

#[derive(Default)]
struct Prof {
    on: bool,
    split: bool,
    finish: Option<unsafe extern "C" fn()>,
    since: f64,
    last: f64,
    frame_start: f64,
    cpu_start: f64,
    frames: u32,
    worst: f64,
    cpu: f64,
    flushes: u64,
    peak_flushes: u64,
    last_buffer: Option<i32>,
    draws: u64,
    tris: u64,
    stages: Vec<(&'static str, f64)>,
}

thread_local! {
    static P: RefCell<Prof> = RefCell::new(Prof::default());
}

/// The render batch the game draws 2D into, for counting its flushes.
pub fn set_batch(batch: *mut rlRenderBatch) {
    BATCH.store(batch, Ordering::Relaxed);
}

/// Turns the profiler on from `OVEREATEN_PROFILE`.
pub fn enable_from_env() {
    let Ok(v) = std::env::var("OVEREATEN_PROFILE") else { return };
    P.with(|p| {
        let mut p = p.borrow_mut();
        p.on = true;
        p.split = v == "1";
        #[cfg(unix)]
        unsafe {
            let f = libc::dlsym(libc::RTLD_DEFAULT, c"glFinish".as_ptr());
            if !f.is_null() {
                p.finish = Some(std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn()>(f));
            }
        }
        let now = unsafe { ffi::GetTime() };
        p.since = now;
        p.last = now;
    });
}

/// Whether `OVEREATEN_SKIP` (a comma list) names `part`.
pub fn skip(part: &str) -> bool {
    thread_local! {
        static S: Vec<String> = std::env::var("OVEREATEN_SKIP")
            .unwrap_or_default()
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }
    S.with(|s| s.iter().any(|x| x == part))
}

fn thread_cpu() -> f64 {
    #[cfg(unix)]
    unsafe {
        let mut ts: libc::timespec = std::mem::zeroed();
        libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts);
        ts.tv_sec as f64 + ts.tv_nsec as f64 * 1e-9
    }
    #[cfg(not(unix))]
    0.0
}

pub fn start_frame() {
    P.with(|p| {
        let mut p = p.borrow_mut();
        if p.on {
            let now = unsafe { ffi::GetTime() };
            p.frame_start = now;
            p.last = now;
            p.cpu_start = thread_cpu();
        }
    });
}

/// Ends the stage `name` here, after the GPU has finished it.
pub fn mark(name: &'static str) {
    P.with(|p| {
        let mut p = p.borrow_mut();
        if !p.on || !p.split {
            return;
        }
        unsafe {
            ffi::rlDrawRenderBatchActive();
            if let Some(f) = p.finish {
                f();
            }
        }
        let now = unsafe { ffi::GetTime() };
        let dt = now - p.last;
        p.last = now;
        match p.stages.iter_mut().find(|s| s.0 == name) {
            Some(s) => s.1 += dt,
            None => p.stages.push((name, dt)),
        }
    });
}

/// Ends the frame, after it is handed to the display.
pub fn end_frame(draws: u32, tris: u32) {
    P.with(|p| {
        let mut p = p.borrow_mut();
        if !p.on {
            return;
        }
        let now = unsafe { ffi::GetTime() };
        p.worst = p.worst.max(now - p.frame_start);
        p.cpu += thread_cpu() - p.cpu_start;
        let batch = BATCH.load(Ordering::Relaxed);
        if !batch.is_null() {
            let (cur, count) = unsafe { ((*batch).currentBuffer, (*batch).bufferCount.max(1)) };
            if let Some(prev) = p.last_buffer {
                let n = ((cur - prev).rem_euclid(count)) as u64;
                p.flushes += n;
                p.peak_flushes = p.peak_flushes.max(n);
            }
            p.last_buffer = Some(cur);
        }
        p.draws += draws as u64;
        p.tris += tris as u64;
        p.frames += 1;
        if now - p.since >= 3.0 {
            let n = p.frames as f64;
            let ms = (now - p.since) / n * 1000.0;
            let stages: Vec<String> = p.stages.iter().map(|(s, t)| format!("{s} {:.1}", t / n * 1000.0)).collect();
            let line = format!(
                "prof: {:.1} fps {ms:.1} ms (worst {:.1}) | cpu {:.1} ms | {} | {} draws {}k tris | {} flushes (peak {})",
                1000.0 / ms,
                p.worst * 1000.0,
                p.cpu / n * 1000.0,
                if stages.is_empty() { "-".to_string() } else { stages.join(" · ") },
                p.draws / p.frames as u64,
                p.tris / p.frames as u64 / 1000,
                p.flushes / p.frames as u64,
                p.peak_flushes,
            );
            eprintln!("{line}");
            if let Ok(path) = std::env::var("OVEREATEN_PROFILE_FILE") {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                    let _ = writeln!(f, "{line}");
                }
            }
            let last_buffer = p.last_buffer;
            let (on, split, finish) = (p.on, p.split, p.finish);
            *p = Prof { on, split, finish, since: now, last: now, last_buffer, ..Prof::default() };
        }
    });
}
