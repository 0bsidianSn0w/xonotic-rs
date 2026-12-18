// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Clip helpers: entity box traces, point-in-box, and the trace extension steps, against the engine's C.
#![cfg(feature = "difftest")]

use xrs::collision::*;
use xrs::sys::{texture_t, trace_t};

extern "C" {
    fn C_Collision_ClipTrace_Box(t: *mut trace_t, cmins: *const f32, cmaxs: *const f32, s: *const f32, mins: *const f32, maxs: *const f32, e: *const f32, hit: i32, skip: i32, skipmat: i32, sc: i32, q3: i32, tex: *const texture_t);
    fn C_Collision_ClipTrace_Point(t: *mut trace_t, cmins: *const f32, cmaxs: *const f32, s: *const f32, hit: i32, skip: i32, skipmat: i32, sc: i32, q3: i32, tex: *const texture_t);
    fn C_Collision_ClipExtendPrepare(x: *mut ExtendTraceInfo, t: *mut trace_t, s: *const f32, e: *const f32, extend: f32);
    fn C_Collision_ClipExtendFinish(x: *mut ExtendTraceInfo);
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
    fn c(&mut self, scale: f32) -> f32 {
        if self.u() % 3 == 0 { (self.f(scale) / 8.0).round() * 8.0 } else { self.f(scale) }
    }
    fn v(&mut self, scale: f32) -> [f32; 3] {
        [self.c(scale), self.c(scale), self.c(scale)]
    }
}

fn bytes<T>(v: &T) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v as *const T as *const u8, std::mem::size_of::<T>()) }
}

#[test]
fn entity_box_and_point_match() {
    let mut rng = Rng(17);
    let tex: texture_t = unsafe { std::mem::zeroed() };
    let mut hits = 0;
    for i in 0..100_000 {
        let c = rng.v(2000.0);
        let cmins = [c[0] - rng.f(64.0).abs(), c[1] - rng.f(64.0).abs(), c[2] - rng.f(64.0).abs()];
        let cmaxs = [c[0] + rng.f(64.0).abs(), c[1] + rng.f(64.0).abs(), c[2] + rng.f(64.0).abs()];
        let (mins, maxs) = if i % 3 == 0 { ([0.0f32; 3], [0.0f32; 3]) } else { ([-16.0, -16.0, -24.0], [16.0, 16.0, 45.0]) };
        let s = [c[0] + rng.c(300.0), c[1] + rng.c(300.0), c[2] + rng.c(300.0)];
        let e = if i % 2 == 0 { [c[0] + rng.f(40.0), c[1] + rng.f(40.0), c[2] + rng.f(40.0)] } else { [c[0] + rng.c(300.0), c[1] + rng.c(300.0), c[2] + rng.c(300.0)] };
        let (hit, sc) = ([1, 1, 2][i % 3], [1, 4, 1, 2][i % 4]);
        let t: *const texture_t = if i % 2 == 0 { &tex } else { std::ptr::null() };
        let mut tc: trace_t = unsafe { std::mem::zeroed() };
        let mut tr: trace_t = unsafe { std::mem::zeroed() };
        unsafe {
            C_Collision_ClipTrace_Box(&mut tc, cmins.as_ptr(), cmaxs.as_ptr(), s.as_ptr(), mins.as_ptr(), maxs.as_ptr(), e.as_ptr(), hit, 0, 0, sc, 5, t);
            xrs_collision_cliptrace_box(&mut tr, cmins.as_ptr(), cmaxs.as_ptr(), s.as_ptr(), mins.as_ptr(), maxs.as_ptr(), e.as_ptr(), hit, 0, 0, sc, 5, t, 0.03125);
        }
        assert_eq!(bytes(&tc), bytes(&tr), "box differs, case {i}");
        if tc.fraction < 1.0 || tc.startsolid {
            hits += 1;
        }
        let p = if i % 2 == 0 { s } else { [cmins[0], c[1], cmaxs[2]] };
        unsafe {
            C_Collision_ClipTrace_Point(&mut tc, cmins.as_ptr(), cmaxs.as_ptr(), p.as_ptr(), hit, i as i32 % 5, 0, sc, 5, t);
            xrs_collision_cliptrace_point(&mut tr, cmins.as_ptr(), cmaxs.as_ptr(), p.as_ptr(), hit, i as i32 % 5, 0, sc);
        }
        assert_eq!(bytes(&tc), bytes(&tr), "point differs, case {i}");
    }
    assert!(hits > 10_000, "{hits} hits");
}

#[test]
fn extend_steps_match() {
    let mut rng = Rng(23);
    for i in 0..200_000 {
        let s = rng.v(4000.0);
        let e = match i % 4 {
            0 => s,
            1 => [s[0] + rng.f(0.01), s[1], s[2]],
            _ => [s[0] + rng.c(2000.0), s[1] + rng.c(2000.0), s[2] + rng.c(800.0)],
        };
        let extend = [0.0f32, 1.0, 16.0, rng.f(40.0)][i % 4];
        let mut xc: ExtendTraceInfo = unsafe { std::mem::zeroed() };
        let mut xr: ExtendTraceInfo = unsafe { std::mem::zeroed() };
        let mut tc: trace_t = unsafe { std::mem::zeroed() };
        let mut tr: trace_t = unsafe { std::mem::zeroed() };
        unsafe {
            C_Collision_ClipExtendPrepare(&mut xc, &mut tc, s.as_ptr(), e.as_ptr(), extend);
            xrs_collision_clipextend_prepare(&mut xr, &mut tr, s.as_ptr(), e.as_ptr(), extend);
        }
        assert_eq!(&bytes(&xc)[8..], &bytes(&xr)[8..], "prepare differs, case {i}");
        assert_eq!(bytes(&tc), bytes(&tr));
        // a trace result to finish: none, a hit, a hit past the real end, and odd fractions
        let fr = [1.0f64, rng.f(2.0).abs() as f64, 0.999999, 1.0000001, -0.5, 1.5][i % 6];
        for t in [&mut tc, &mut tr] {
            t.fraction = fr;
            t.hitsupercontents = 1;
            t.hitq3surfaceflags = 9;
            t.plane.normal_and_dist = [0.0, 0.0, 1.0, 5.0];
            t.ent = 8 as *mut _;
        }
        unsafe {
            C_Collision_ClipExtendFinish(&mut xc);
            xrs_collision_clipextend_finish(&xr);
        }
        assert_eq!(bytes(&tc), bytes(&tr), "finish differs, case {i}");
    }
}

extern "C" {
    fn C_Collision_BrushForBox(b: *mut xrs::sys::colboxbrushf_s, mins: *const f32, maxs: *const f32, sc: i32, q3: i32, t: *const texture_t);
    fn C_Collision_TranslateBrush(shift: *const f32, b: *mut xrs::sys::colbrushf_t);
    fn C_Collision_TransformBrush(m: *const xrs::matrix::Matrix4x4, b: *mut xrs::sys::colbrushf_t);
}

/// a rotation (angles in radians), uniform scale and translation, as the engine's entity matrices
fn matrix(rng: &mut Rng) -> xrs::matrix::Matrix4x4 {
    let (p, y, r) = (rng.f(6.3), rng.f(6.3), rng.f(6.3));
    let s = if rng.u() % 3 == 0 { 1.0 + rng.f(1.0) } else { 1.0 };
    let (sp, cp, sy, cy, sr, cr) = (p.sin(), p.cos(), y.sin(), y.cos(), r.sin(), r.cos());
    let t = rng.v(3000.0);
    xrs::matrix::Matrix4x4 {
        m: [
            [cp * cy * s, (sr * sp * cy - cr * sy) * s, (cr * sp * cy + sr * sy) * s, t[0]],
            [cp * sy * s, (sr * sp * sy + cr * cy) * s, (cr * sp * sy - sr * cy) * s, t[1]],
            [-sp * s, sr * cp * s, cr * cp * s, t[2]],
            [0.0, 0.0, 0.0, 1.0],
        ],
    }
}

#[test]
fn brush_transforms_match() {
    let mut rng = Rng(77);
    for i in 0..50_000 {
        let mins = rng.v(2000.0);
        let maxs = if i % 10 == 0 { mins } else { [mins[0] + rng.c(64.0).abs(), mins[1] + rng.c(64.0).abs(), mins[2] + rng.c(64.0).abs()] };
        let mut c: Box<xrs::sys::colboxbrushf_s> = Box::new(unsafe { std::mem::zeroed() });
        let mut r: Box<xrs::sys::colboxbrushf_s> = Box::new(unsafe { std::mem::zeroed() });
        let shift = rng.v(1000.0);
        let m = matrix(&mut rng);
        unsafe {
            C_Collision_BrushForBox(&mut *c, mins.as_ptr(), maxs.as_ptr(), 1, 0, std::ptr::null());
            C_Collision_BrushForBox(&mut *r, mins.as_ptr(), maxs.as_ptr(), 1, 0, std::ptr::null());
            C_Collision_TranslateBrush(shift.as_ptr(), &mut c.brush);
            xrs_collision_translatebrush(shift.as_ptr(), &mut r.brush);
            C_Collision_TransformBrush(&m, &mut c.brush);
            xrs_collision_transformbrush(&m, &mut r.brush);
        }
        for b in [&mut *c, &mut *r] {
            let base = b as *mut _ as usize;
            b.brush.points = (b.brush.points as usize - base) as *mut _;
            b.brush.edgedirs = (b.brush.edgedirs as usize - base) as *mut _;
            b.brush.planes = (b.brush.planes as usize - base) as *mut _;
        }
        assert_eq!(bytes(&*c), bytes(&*r), "transformed brush differs, case {i}");
    }
}
