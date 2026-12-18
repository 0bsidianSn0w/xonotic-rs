// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The trace front-ends against the engine's C. The model's trace functions are test callbacks that log every
//! argument and write a result made from them, so both sides must call the model identically and post-process
//! (extension, transforms, plane) identically.
#![cfg(feature = "difftest")]

use std::cell::RefCell;
use xrs::clip::*;
use xrs::matrix::Matrix4x4;
use xrs::sys::{colbrushf_t, frameblend_s, model_t, skeleton_s, trace_t};

extern "C" {
    fn C_Collision_ClipToGenericEntity(t: *mut trace_t, m: *mut model_t, fb: *const frameblend_s, sk: *const skeleton_s, bmin: *const f32, bmax: *const f32, bsc: i32, mat: *const Matrix4x4, inv: *const Matrix4x4, s: *const f32, mins: *const f32, maxs: *const f32, e: *const f32, hit: i32, skip: i32, skipmat: i32, extend: f32);
    fn C_Collision_ClipToWorld(t: *mut trace_t, m: *mut model_t, s: *const f32, mins: *const f32, maxs: *const f32, e: *const f32, hit: i32, skip: i32, skipmat: i32, extend: f32);
    fn C_Collision_ClipLineToGenericEntity(t: *mut trace_t, m: *mut model_t, fb: *const frameblend_s, sk: *const skeleton_s, bmin: *const f32, bmax: *const f32, bsc: i32, mat: *const Matrix4x4, inv: *const Matrix4x4, s: *const f32, e: *const f32, hit: i32, skip: i32, skipmat: i32, extend: f32, hitsurfaces: bool);
    fn C_Collision_ClipLineToWorld(t: *mut trace_t, m: *mut model_t, s: *const f32, e: *const f32, hit: i32, skip: i32, skipmat: i32, extend: f32, hitsurfaces: bool);
    fn C_Collision_ClipPointToGenericEntity(t: *mut trace_t, m: *mut model_t, fb: *const frameblend_s, sk: *const skeleton_s, bmin: *const f32, bmax: *const f32, bsc: i32, mat: *const Matrix4x4, inv: *const Matrix4x4, s: *const f32, hit: i32, skip: i32, skipmat: i32);
    fn C_Collision_ClipPointToWorld(t: *mut trace_t, m: *mut model_t, s: *const f32, hit: i32, skip: i32, skipmat: i32);
    fn C_Collision_CombineTraces(c: *mut trace_t, t: *const trace_t, touch: *mut std::ffi::c_void, isbmodel: bool);
}

thread_local! {
    static LOG: RefCell<Vec<u32>> = const { RefCell::new(Vec::new()) };
}

fn log(tag: u32, v: &[f32]) {
    LOG.with(|l| {
        let mut l = l.borrow_mut();
        l.push(tag);
        l.extend(v.iter().map(|f| f.to_bits()));
    })
}

/// a result made from the inputs: sometimes no hit, sometimes a hit with a slanted plane, sometimes startsolid
unsafe fn fake(t: *mut trace_t, a: &[f32; 3], b: &[f32; 3], masks: [i32; 3]) {
    let t = &mut *t;
    let h = (a[0].to_bits() ^ b[1].to_bits().rotate_left(7) ^ a[2].to_bits().rotate_left(13) ^ masks[0] as u32) % 7;
    t.hitsupercontentsmask = masks[0];
    if h == 0 {
        return;
    }
    t.fraction = (h as f64) / 5.0; // some > 1: past the real end of an extended trace
    let n = [b[0] - a[0], 0.5, (h as f32) - 3.0];
    t.plane.normal_and_dist = [n[0] * 0.001, n[1], n[2], a[2]];
    t.hitsupercontents = h as i32;
    t.hitq3surfaceflags = 3;
    t.startsolid = h == 6;
    t.startdepth = -(h as f64);
}

unsafe extern "C" fn cb_box(_m: *mut model_t, _f: *const frameblend_s, _s: *const skeleton_s, t: *mut trace_t, s: *const f32, mins: *const f32, maxs: *const f32, e: *const f32, a: i32, b: i32, c: i32) {
    let (s, e, mn, mx) = (&*(s as *const [f32; 3]), &*(e as *const [f32; 3]), &*(mins as *const [f32; 3]), &*(maxs as *const [f32; 3]));
    log(1, &[s[0], s[1], s[2], e[0], e[1], e[2], mn[0], mn[1], mn[2], mx[0], mx[1], mx[2], a as f32, b as f32, c as f32]);
    fake(t, s, e, [a, b, c]);
}
unsafe extern "C" fn cb_brush(_m: *mut model_t, _f: *const frameblend_s, _s: *const skeleton_s, t: *mut trace_t, bs: *mut colbrushf_t, be: *mut colbrushf_t, a: i32, b: i32, c: i32) {
    let (bs, be) = (&*bs, &*be);
    let mut v = vec![bs.numplanes as f32, bs.numpoints as f32, bs.isaabb as f32, bs.hasaabbplanes as f32];
    for br in [bs, be] {
        v.extend_from_slice(&br.mins);
        v.extend_from_slice(&br.maxs);
        for i in 0..br.numpoints as usize {
            v.extend_from_slice(&(*br.points.add(i)).v);
        }
        for i in 0..br.numplanes as usize {
            v.extend_from_slice(&(*br.planes.add(i)).__bindgen_anon_1.normal_and_dist);
        }
        for i in 0..br.numedgedirs as usize {
            v.extend_from_slice(&(*br.edgedirs.add(i)).v);
        }
    }
    v.extend_from_slice(&[a as f32, b as f32, c as f32]);
    log(2, &v);
    fake(t, &bs.mins, &be.maxs, [a, b, c]);
}
unsafe extern "C" fn cb_line(_m: *mut model_t, _f: *const frameblend_s, _s: *const skeleton_s, t: *mut trace_t, s: *const f32, e: *const f32, a: i32, b: i32, c: i32) {
    let (s, e) = (&*(s as *const [f32; 3]), &*(e as *const [f32; 3]));
    log(3, &[s[0], s[1], s[2], e[0], e[1], e[2], a as f32, b as f32, c as f32]);
    fake(t, s, e, [a, b, c]);
}
unsafe extern "C" fn cb_surf(_m: *mut model_t, _f: *const frameblend_s, _s: *const skeleton_s, t: *mut trace_t, s: *const f32, e: *const f32, a: i32, b: i32, c: i32) {
    let (s, e) = (&*(s as *const [f32; 3]), &*(e as *const [f32; 3]));
    log(4, &[s[0], s[1], s[2], e[0], e[1], e[2], a as f32, b as f32, c as f32]);
    fake(t, e, s, [a, b, c]);
}
unsafe extern "C" fn cb_point(_m: *mut model_t, _f: *const frameblend_s, _s: *const skeleton_s, t: *mut trace_t, p: *const f32, a: i32, b: i32, c: i32) {
    let p = &*(p as *const [f32; 3]);
    log(5, &[p[0], p[1], p[2], a as f32, b as f32, c as f32]);
    fake(t, p, p, [a, b, c]);
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn f(&mut self, scale: f32) -> f32 {
        (self.u() as f32 / u32::MAX as f32 - 0.5) * scale
    }
    fn v(&mut self, scale: f32) -> [f32; 3] {
        [self.f(scale), self.f(scale), self.f(scale)]
    }
}

fn bytes<T>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v as *const T as *const u8, std::mem::size_of::<T>()) }
}

/// an entity matrix and its inverse: rotation about z (or none), translation
fn matrices(rng: &mut Rng, rotated: bool) -> (Matrix4x4, Matrix4x4) {
    let a = if rotated { rng.f(6.3) } else { 0.0 };
    let (s, c) = a.sin_cos();
    let t = rng.v(2000.0);
    let m = Matrix4x4 { m: [[c, -s, 0.0, t[0]], [s, c, 0.0, t[1]], [0.0, 0.0, 1.0, t[2]], [0.0, 0.0, 0.0, 1.0]] };
    let it = [-(c * t[0] + s * t[1]), -(-s * t[0] + c * t[1]), -t[2]];
    let inv = Matrix4x4 { m: [[c, s, 0.0, it[0]], [-s, c, 0.0, it[1]], [0.0, 0.0, 1.0, it[2]], [0.0, 0.0, 0.0, 1.0]] };
    (m, inv)
}

fn model(kind: u32) -> Box<model_t> {
    let mut m: Box<model_t> = unsafe { Box::new(std::mem::zeroed()) };
    // 0: a full BSP model, 1: box and line but no brush or surfaces, 2: line and point only, 3: nothing
    if kind <= 1 {
        m.TraceBox = Some(cb_box);
        m.TraceLine = Some(cb_line);
        m.TracePoint = Some(cb_point);
    }
    if kind == 0 {
        m.TraceBrush = Some(cb_brush);
        m.TraceLineAgainstSurfaces = Some(cb_surf);
    }
    if kind == 2 {
        m.TraceLine = Some(cb_line);
        m.TracePoint = Some(cb_point);
    }
    m
}

fn take_log() -> Vec<u32> {
    LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

#[test]
fn front_ends_match() {
    let mut rng = Rng(4);
    for i in 0..40_000u32 {
        let kind = i % 5; // 4: NULL model
        let mut m = model(kind.min(3));
        let mp: *mut model_t = if kind == 4 { std::ptr::null_mut() } else { &mut *m };
        let (mat, inv) = matrices(&mut rng, i % 3 != 0);
        let s = rng.v(3000.0);
        let e = if i % 7 == 0 { s } else { rng.v(3000.0) };
        let (mins, maxs) = if i % 4 == 0 { ([0.0f32; 3], [0.0f32; 3]) } else { ([-16.0, -16.0, -24.0], [16.0, 16.0, 45.0]) };
        let bmin = [-30.0f32, -30.0, -10.0];
        let bmax = [30.0f32, 30.0, 70.0];
        let extend = [0.0f32, 1.0, 16.0][(i % 3) as usize];
        let hs = i % 2 == 0;
        let (hit, skip, skipmat) = (1 | ((i % 4) as i32) << 1, (i % 3) as i32, 0);
        let nudge = 0.03125f32;
        macro_rules! both {
            ($c:expr, $r:expr, $what:expr) => {{
                let mut tc: trace_t = unsafe { std::mem::zeroed() };
                let mut tr: trace_t = unsafe { std::mem::zeroed() };
                unsafe { std::ptr::write_bytes(&mut tc, 0x5a, 1); std::ptr::write_bytes(&mut tr, 0x5a, 1); }
                #[allow(clippy::redundant_closure_call)]
                unsafe { ($c)(&mut tc) };
                let lc = take_log();
                #[allow(clippy::redundant_closure_call)]
                unsafe { ($r)(&mut tr) };
                let lr = take_log();
                assert_eq!(lc, lr, "{} calls the model differently, case {i}", $what);
                assert_eq!(bytes(&tc), bytes(&tr), "{} differs, case {i}", $what);
                tc
            }};
        }
        let t1 = both!(
            |t| C_Collision_ClipToGenericEntity(t, mp, std::ptr::null(), std::ptr::null(), bmin.as_ptr(), bmax.as_ptr(), 1, &mat, &inv, s.as_ptr(), mins.as_ptr(), maxs.as_ptr(), e.as_ptr(), hit, skip, skipmat, extend),
            |t| xrs_clip_to_generic_entity(t, mp, std::ptr::null(), std::ptr::null(), bmin.as_ptr(), bmax.as_ptr(), 1, &mat, &inv, s.as_ptr(), mins.as_ptr(), maxs.as_ptr(), e.as_ptr(), hit, skip, skipmat, extend, nudge),
            "box/entity"
        );
        both!(
            |t| C_Collision_ClipToWorld(t, mp, s.as_ptr(), mins.as_ptr(), maxs.as_ptr(), e.as_ptr(), hit, skip, skipmat, extend),
            |t| xrs_clip_to_world(t, mp, s.as_ptr(), mins.as_ptr(), maxs.as_ptr(), e.as_ptr(), hit, skip, skipmat, extend),
            "box/world"
        );
        let t2 = both!(
            |t| C_Collision_ClipLineToGenericEntity(t, mp, std::ptr::null(), std::ptr::null(), bmin.as_ptr(), bmax.as_ptr(), 1, &mat, &inv, s.as_ptr(), e.as_ptr(), hit, skip, skipmat, extend, hs),
            |t| xrs_clip_line_to_generic_entity(t, mp, std::ptr::null(), std::ptr::null(), bmin.as_ptr(), bmax.as_ptr(), 1, &mat, &inv, s.as_ptr(), e.as_ptr(), hit, skip, skipmat, extend, hs, nudge),
            "line/entity"
        );
        both!(
            |t| C_Collision_ClipLineToWorld(t, mp, s.as_ptr(), e.as_ptr(), hit, skip, skipmat, extend, hs),
            |t| xrs_clip_line_to_world(t, mp, s.as_ptr(), e.as_ptr(), hit, skip, skipmat, extend, hs),
            "line/world"
        );
        both!(
            |t| C_Collision_ClipPointToGenericEntity(t, mp, std::ptr::null(), std::ptr::null(), bmin.as_ptr(), bmax.as_ptr(), 1, &mat, &inv, s.as_ptr(), hit, skip, skipmat),
            |t| xrs_clip_point_to_generic_entity(t, mp, std::ptr::null(), std::ptr::null(), bmin.as_ptr(), bmax.as_ptr(), 1, &mat, &inv, s.as_ptr(), hit, skip, skipmat),
            "point/entity"
        );
        both!(
            |t| C_Collision_ClipPointToWorld(t, mp, s.as_ptr(), hit, skip, skipmat),
            |t| xrs_clip_point_to_world(t, mp, s.as_ptr(), hit, skip, skipmat),
            "point/world"
        );
        // combine: one running trace with the two results above
        let mut cc = t2;
        let mut cr = t2;
        cc.fraction = if i % 2 == 0 { 1.0 } else { cc.fraction };
        cr.fraction = cc.fraction;
        let touch = (i as usize * 8) as *mut std::ffi::c_void;
        unsafe {
            C_Collision_CombineTraces(&mut cc, &t1, touch, i % 3 == 0);
            xrs_combine_traces(&mut cr, &t1, touch, i % 3 == 0);
        }
        assert_eq!(bytes(&cc), bytes(&cr), "combine differs, case {i}");
    }
}
