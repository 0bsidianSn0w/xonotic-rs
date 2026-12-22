// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Model animation: anim.rs against model_alias.c (bone transforms, MD3 and MDL/MD2 morphs) and against both
//! mod_skeletal_animatevertices_generic.c and _sse.c. Random models (bones, blends, vertices, frames) with random
//! frame blends, skeletons, debug settings and sets of wanted outputs. Every output is compared bit for bit, with
//! a guard after it that must stay untouched. NaNs only have to be NaN on both sides: which operand's sign and
//! payload survives depends on the operand order the compiler picks.
#![cfg(feature = "difftest")]

use std::ptr::{null, null_mut};
use xrs::anim::*;
use xrs::sys::{aliasbone_s, blendweights_s, frameblend_s, matrix4x4_s, md3vertex_s, model_s, skeleton_s, texvecvertex_s, trivertx_s};

type Animate = unsafe extern "C" fn(*const model_s, *const frameblend_s, *const skeleton_s, *mut f32, *mut f32, *mut f32, *mut f32);

extern "C" {
    fn C_Mod_Skeletal_BuildTransforms(model: *const model_s, fb: *const frameblend_s, sk: *const skeleton_s, bonepose: *mut f32, relative: *mut f32);
    fn C_Mod_Skeletal_AnimateVertices_Generic(m: *const model_s, fb: *const frameblend_s, sk: *const skeleton_s, v: *mut f32, n: *mut f32, s: *mut f32, t: *mut f32);
    #[cfg(target_arch = "x86_64")]
    fn C_Mod_Skeletal_AnimateVertices_SSE(m: *const model_s, fb: *const frameblend_s, sk: *const skeleton_s, v: *mut f32, n: *mut f32, s: *mut f32, t: *mut f32);
    fn C_Mod_MD3_AnimateVertices(m: *const model_s, fb: *const frameblend_s, sk: *const skeleton_s, v: *mut f32, n: *mut f32, s: *mut f32, t: *mut f32);
    fn C_Mod_MDL_AnimateVertices(m: *const model_s, fb: *const frameblend_s, sk: *const skeleton_s, v: *mut f32, n: *mut f32, s: *mut f32, t: *mut f32);
    fn xrs_test_anim_init();
    fn xrs_test_anim_debugbone(v: f32);
    fn xrs_test_anim_debugbonecomponent(v: f32);
    fn xrs_test_anim_debugbonevalue(v: f32);
    fn xrs_test_anim_debugtranslatex(v: f32);
    fn xrs_test_anim_debugtranslatey(v: f32);
    fn xrs_test_anim_debugtranslatez(v: f32);
}

unsafe extern "C" fn rust_md3(m: *const model_s, fb: *const frameblend_s, _: *const skeleton_s, v: *mut f32, n: *mut f32, s: *mut f32, t: *mut f32) {
    xrs_anim_md3_vertices(m, fb, v, n, s, t)
}
unsafe extern "C" fn rust_mdl(m: *const model_s, fb: *const frameblend_s, _: *const skeleton_s, v: *mut f32, n: *mut f32, s: *mut f32, t: *mut f32) {
    xrs_anim_mdl_vertices(m, fb, v, n, s, t)
}

/// the engine's skeletal functions: name and code
fn skeletal_refs() -> Vec<(&'static str, Animate)> {
    vec![
        ("generic", C_Mod_Skeletal_AnimateVertices_Generic as Animate),
        #[cfg(target_arch = "x86_64")]
        ("sse", C_Mod_Skeletal_AnimateVertices_SSE as Animate),
    ]
}

/// the debug cvars and scratch buffers are global: one test at a time
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn n(&mut self, n: u32) -> usize {
        (self.u() % n) as usize
    }
    fn f(&mut self, scale: f32) -> f32 {
        (self.u() as f32 / 1073741824.0 - 1.0) * scale
    }
    fn floats(&mut self, n: usize, scale: f32) -> Vec<f32> {
        // also exact zeros of both signs
        (0..n).map(|_| match self.n(12) {
            0 => 0.0,
            1 => -0.0,
            _ => self.f(scale),
        }).collect()
    }
}

/// a model and everything it points to
struct Model {
    m: Box<model_s>,
    _floats: Vec<Vec<f32>>,
    _bones: Vec<aliasbone_s>,
    _poses: Vec<i16>,
    _weights: Vec<blendweights_s>,
    _blends: Vec<u16>,
    _md3: Vec<md3vertex_s>,
    _mdl: Vec<trivertx_s>,
    _tex: Vec<texvecvertex_s>,
}

fn model(r: &mut Rng, bones: usize, blends: usize, verts: usize, frames: usize, md2: bool) -> Model {
    let mut m: Box<model_s> = unsafe { Box::new(std::mem::zeroed()) };
    let mut floats = vec![r.floats(12 * bones, 1.0), r.floats(3 * verts, 50.0), r.floats(3 * verts, 1.0), r.floats(3 * verts, 1.0), r.floats(3 * verts, 1.0), r.floats(6 * frames, 9.0)];
    let mut b: Vec<aliasbone_s> = (0..bones).map(|i| aliasbone_s { name: [0; 64], flags: 0, parent: if r.n(10) == 0 { -1 } else { r.n(i as u32 + 1) as i32 - 1 } }).collect();
    let mut poses = vec![0i16; 7 * bones * frames];
    for p in poses.chunks_mut(7) {
        let kind = r.n(40);
        for (k, v) in p.iter_mut().enumerate() {
            *v = match (kind, k) {
                // no rotation at all: division by zero
                (0, 3..) if frames < 4 => 0,
                (1, _) => [i16::MIN, i16::MAX, 0][r.n(3)],
                (2, 3..) => (k == 6) as i16 * 32767,
                _ => r.u() as i16,
            };
        }
    }
    let mut weights: Vec<blendweights_s> = (0..blends).map(|_| {
        let used = 1 + r.n(4);
        blendweights_s { index: std::array::from_fn(|_| r.n(bones.min(256) as u32) as u8), influence: std::array::from_fn(|k| if k < used { r.u() as u8 } else { 0 }) }
    }).collect();
    let mut index: Vec<u16> = (0..verts).map(|_| r.n((bones + blends).max(1) as u32) as u16).collect();
    let mut md3: Vec<md3vertex_s> = (0..verts * frames).map(|_| md3vertex_s { origin: std::array::from_fn(|_| r.u() as i16), pitch: r.u() as u8, yaw: r.u() as u8 }).collect();
    let mut mdl: Vec<trivertx_s> = (0..verts * frames).map(|_| trivertx_s { v: std::array::from_fn(|_| r.u() as u8), lightnormalindex: r.n(162) as u8 }).collect();
    let mut tex: Vec<texvecvertex_s> = (0..verts * frames).map(|_| texvecvertex_s { svec: std::array::from_fn(|_| r.u() as i8), tvec: std::array::from_fn(|_| r.u() as i8) }).collect();
    m.num_bones = bones as i32;
    m.num_poses = frames as i32;
    m.num_posescale = r.f(0.01);
    m.data_bones = b.as_mut_ptr();
    m.data_poses7s = poses.as_mut_ptr();
    m.data_baseboneposeinverse = floats[0].as_mut_ptr();
    let s = &mut m.surfmesh;
    s.num_vertices = verts as i32;
    s.data_vertex3f = floats[1].as_mut_ptr();
    s.data_normal3f = floats[2].as_mut_ptr();
    s.data_svector3f = floats[3].as_mut_ptr();
    s.data_tvector3f = floats[4].as_mut_ptr();
    s.num_blends = blends as i32;
    s.data_blendweights = weights.as_mut_ptr();
    s.blends = index.as_mut_ptr();
    s.num_morphframes = frames as i32;
    s.data_morphmd3vertex = md3.as_mut_ptr();
    s.data_morphmdlvertex = mdl.as_mut_ptr();
    s.data_morphtexvecvertex = tex.as_mut_ptr();
    s.data_morphmd2framesize6f = if md2 { floats[5].as_mut_ptr() } else { null_mut() };
    s.num_morphmdlframescale = std::array::from_fn(|_| r.f(1.0));
    s.num_morphmdlframetranslate = std::array::from_fn(|_| r.f(50.0));
    Model { m, _floats: floats, _bones: b, _poses: poses, _weights: weights, _blends: index, _md3: md3, _mdl: mdl, _tex: tex }
}

/// eight entries, `used` of them with weights, sometimes with gaps, negative weights or NaN
fn frameblend(r: &mut Rng, frames: usize, used: usize, odd: bool) -> [frameblend_s; 8] {
    std::array::from_fn(|i| {
        let lerp = if i < used { r.u() as f32 / 2147483648.0 } else { 0.0 };
        let lerp = if odd { [lerp, 1.0, 0.0, -lerp, f32::NAN, 1e-30, 1e30, lerp][r.n(8)] } else { lerp };
        frameblend_s { subframe: r.n(frames as u32) as i32, lerp }
    })
}

fn skeleton(r: &mut Rng, m: &Model) -> (skeleton_s, Vec<matrix4x4_s>) {
    let mut mats: Vec<matrix4x4_s> = (0..m.m.num_bones).map(|_| {
        let f = r.floats(16, 3.0);
        unsafe { (f.as_ptr() as *const matrix4x4_s).read_unaligned() }
    }).collect();
    (skeleton_s { model: &*m.m, relativetransforms: mats.as_mut_ptr() }, mats)
}

const GUARD: u32 = 0x4bad_cafe;

fn buffer(n: usize) -> Vec<f32> {
    vec![f32::from_bits(GUARD); n + 8]
}

fn same(what: &str, c: &[f32], rs: &[f32]) {
    for (i, (a, b)) in c.iter().zip(rs).enumerate() {
        assert!(a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()), "{what} [{i}]: C {a:e} ({:08x}), Rust {b:e} ({:08x})", a.to_bits(), b.to_bits());
    }
}

/// runs both with the outputs in `wanted` (bits: vertex, normal, svector, tvector); returns how many floats of the
/// C's output were NaN
fn compare(what: &str, c: Animate, rs: Animate, m: &model_s, fb: *const frameblend_s, sk: *const skeleton_s, wanted: usize) -> usize {
    let n = 3 * m.surfmesh.num_vertices as usize;
    let mut a: [Vec<f32>; 4] = std::array::from_fn(|_| buffer(n));
    let mut b = a.clone();
    let run = |f: Animate, o: &mut [Vec<f32>; 4]| {
        let p: [*mut f32; 4] = std::array::from_fn(|k| if wanted >> k & 1 != 0 { o[k].as_mut_ptr() } else { null_mut() });
        unsafe { f(m, fb, sk, p[0], p[1], p[2], p[3]) }
    };
    run(c, &mut a);
    run(rs, &mut b);
    for k in 0..4 {
        same(&format!("{what} outputs {wanted:04b} array {k} vertices {}", n / 3), &a[k], &b[k]);
        assert!(b[k][n..].iter().all(|v| v.to_bits() == GUARD), "{what}: wrote past the end");
    }
    a.iter().flatten().filter(|v| v.is_nan()).count()
}

unsafe fn debug_defaults() {
    xrs_test_anim_init();
    xrs_test_anim_debugbone(-1.0);
    xrs_test_anim_debugbonecomponent(3.0);
    xrs_test_anim_debugbonevalue(100.0);
    xrs_test_anim_debugtranslatex(1.0);
    xrs_test_anim_debugtranslatey(1.0);
    xrs_test_anim_debugtranslatez(1.0);
}

unsafe fn debug_random(r: &mut Rng, bones: usize) {
    debug_defaults();
    if r.n(4) == 0 {
        xrs_test_anim_debugbone(r.n(bones as u32 + 2) as f32);
        xrs_test_anim_debugbonecomponent(r.n(30) as f32);
        xrs_test_anim_debugbonevalue(r.f(100.0));
        xrs_test_anim_debugtranslatex(r.f(2.0));
        xrs_test_anim_debugtranslatey(-0.0);
        xrs_test_anim_debugtranslatez(r.f(2.0));
    }
}

#[test]
fn skeletal_matches() {
    let _lock = LOCK.lock();
    let mut r = Rng(5);
    let (mut floats, mut nans) = (0usize, 0usize);
    for round in 0..6000 {
        let (bones, frames) = (1 + r.n(if round % 8 == 0 { 90 } else { 13 }), 1 + r.n(5));
        let (blends, verts) = (r.n(20), 1 + r.n(40));
        let m = model(&mut r, bones, blends, verts, frames, false);
        let used = 1 + r.n(8);
        let odd = r.n(6) == 0;
        let fb = frameblend(&mut r, frames, used, odd);
        let (mut s, _mats) = skeleton(&mut r, &m);
        // no skeleton, one without matrices, one with (then the frames may be missing)
        let (sk, fb): (*const skeleton_s, *const frameblend_s) = match r.n(4) {
            0 => {
                s.relativetransforms = null_mut();
                (&s, fb.as_ptr())
            }
            1 => (&s, null()),
            _ => (null(), fb.as_ptr()),
        };
        unsafe {
            debug_random(&mut r, bones);
            let mut a = [buffer(12 * bones), buffer(12 * bones)];
            let mut b = a.clone();
            let own = r.n(2) == 0;
            C_Mod_Skeletal_BuildTransforms(&*m.m, fb, sk, if own { a[0].as_mut_ptr() } else { null_mut() }, a[1].as_mut_ptr());
            xrs_anim_build_transforms(&*m.m, fb, sk, if own { b[0].as_mut_ptr() } else { null_mut() }, b[1].as_mut_ptr());
            same(&format!("bonepose, {bones} bones"), &a[0], &b[0]);
            same(&format!("boneposerelative, {bones} bones"), &a[1], &b[1]);
            nans += a[1].iter().filter(|v| v.is_nan()).count();
            floats += 12 * bones;
            for (name, c) in skeletal_refs() {
                compare(name, c, xrs_anim_skeletal_vertices, &m.m, fb, sk, r.n(16));
            }
        }
    }
    // mostly real numbers, or this proves little
    assert!(nans > 0 && nans * 10 < floats, "{nans} NaNs of {floats}");
}

#[test]
fn morph_matches() {
    let _lock = LOCK.lock();
    unsafe { debug_defaults() };
    let mut r = Rng(6);
    for _ in 0..12000 {
        let (verts, frames) = (1 + r.n(30), 1 + r.n(6));
        let md2 = r.n(2) == 0;
        let m = model(&mut r, 1, 0, verts, frames, md2);
        let (used, odd) = (r.n(9), r.n(6) == 0);
        let fb = frameblend(&mut r, frames, used, odd);
        // the C needs tvector3f with svector3f
        let mut wanted = r.n(16);
        if wanted & 4 != 0 {
            wanted |= 8;
        }
        compare("md3", C_Mod_MD3_AnimateVertices, rust_md3, &m.m, fb.as_ptr(), null(), wanted);
        compare("mdl", C_Mod_MDL_AnimateVertices, rust_mdl, &m.m, fb.as_ptr(), null(), wanted);
    }
}

/// Data the C would read out of bounds with: only that nothing breaks, and that what the rest of the model gives
/// is finite. Nothing to compare with.
#[test]
fn bad_indices_are_harmless() {
    let _lock = LOCK.lock();
    unsafe { debug_defaults() };
    let mut r = Rng(7);
    for round in 0..500 {
        let (bones, blends, verts, frames) = (2 + r.n(9), 1 + r.n(5), 1 + r.n(20), 1 + r.n(3));
        let mut m = model(&mut r, bones, blends, verts, frames, round % 2 == 0);
        for v in &mut m._mdl {
            v.lightnormalindex = r.u() as u8;
        }
        for w in &mut m._weights {
            w.index = std::array::from_fn(|_| r.u() as u8);
        }
        for b in &mut m._blends {
            *b = r.u() as u16;
        }
        for (i, b) in m._bones.iter_mut().enumerate() {
            b.parent = [i as i32, i as i32 + 1, i32::MAX, i32::MIN, 0][r.n(5)];
        }
        let mut fb = frameblend(&mut r, frames, 3, false);
        for f in &mut fb {
            f.subframe = [-1, frames as i32, i32::MAX, i32::MIN, 0][r.n(5)];
        }
        fb[0].lerp = 1.0;
        let mut small: Box<model_s> = unsafe { Box::new(std::mem::zeroed()) };
        small.num_bones = 1;
        let mut identity = vec![skeleton(&mut r, &m).1[0]];
        let short = skeleton_s { model: &*small, relativetransforms: identity.as_mut_ptr() };
        unsafe {
            xrs_test_anim_debugbone(0.0);
            xrs_test_anim_debugbonecomponent(-5.0);
            for sk in [null(), &short as *const skeleton_s] {
                let mut o: [Vec<f32>; 4] = std::array::from_fn(|_| buffer(3 * verts));
                let [v, n, s, t] = &mut o;
                xrs_anim_skeletal_vertices(&*m.m, fb.as_ptr(), sk, v.as_mut_ptr(), n.as_mut_ptr(), s.as_mut_ptr(), t.as_mut_ptr());
                xrs_anim_md3_vertices(&*m.m, fb.as_ptr(), v.as_mut_ptr(), n.as_mut_ptr(), s.as_mut_ptr(), null_mut());
                xrs_anim_mdl_vertices(&*m.m, fb.as_ptr(), v.as_mut_ptr(), n.as_mut_ptr(), s.as_mut_ptr(), t.as_mut_ptr());
                assert!(o.iter().all(|a| a[3 * verts..].iter().all(|v| v.to_bits() == GUARD)));
                assert!(o[0].iter().chain(&o[1]).all(|v| v.is_finite()));
            }
        }
    }
}

/// cargo test --release -p xrs --features difftest --test anim_diff bench -- --ignored --nocapture
#[test]
#[ignore]
fn bench() {
    let _lock = LOCK.lock();
    unsafe { debug_defaults() };
    let mut r = Rng(8);
    // a player model is about 60 bones and 5000 vertices
    let m = model(&mut r, 60, 600, 5000, 40, false);
    let small = model(&mut r, 1, 0, 600, 40, true);
    // best of many short runs, the two sides taking turns so both see the same machine load
    let time = |c: &mut dyn FnMut(), rs: &mut dyn FnMut()| {
        let mut best = [f64::MAX; 2];
        for _ in 0..300 {
            let mut turn = |f: &mut dyn FnMut(), side: usize| {
                let t = std::time::Instant::now();
                for _ in 0..10 {
                    f();
                }
                best[side] = best[side].min(t.elapsed().as_secs_f64() / 10.0 * 1e6);
            };
            turn(c, 0);
            turn(rs, 1);
        }
        (best[0], best[1])
    };
    let report = |name: String, (c, rs): (f64, f64)| println!("{name:28} C {c:8.3} us  Rust {rs:8.3} us  {:.2}x", c / rs);
    let (sk, _mats) = skeleton(&mut r, &m);
    let mut out: [Vec<f32>; 4] = std::array::from_fn(|_| buffer(3 * 5000));
    let p: [*mut f32; 4] = std::array::from_fn(|k| out[k].as_mut_ptr());
    unsafe {
        for used in [1, 2, 4] {
            let fb = frameblend(&mut r, 40, used, false);
            let t = time(&mut || C_Mod_Skeletal_BuildTransforms(&*m.m, fb.as_ptr(), null(), null_mut(), p[0]), &mut || xrs_anim_build_transforms(&*m.m, fb.as_ptr(), null(), null_mut(), p[0]));
            report(format!("transforms {used} frames"), t);
        }
        let t = time(&mut || C_Mod_Skeletal_BuildTransforms(&*m.m, null(), &sk, null_mut(), p[0]), &mut || xrs_anim_build_transforms(&*m.m, null(), &sk, null_mut(), p[0]));
        report("transforms skeleton".into(), t);
        let nul: *mut f32 = null_mut();
        for used in [1, 2] {
            let fb = frameblend(&mut r, 40, used, false);
            for (what, o) in [("v", [p[0], nul, nul, nul]), ("vn", [p[0], p[1], nul, nul]), ("vnst", p), ("nst", [nul, p[1], p[2], p[3]])] {
                for (name, f) in skeletal_refs() {
                    let t = time(&mut || f(&*m.m, fb.as_ptr(), null(), o[0], o[1], o[2], o[3]), &mut || xrs_anim_skeletal_vertices(&*m.m, fb.as_ptr(), null(), o[0], o[1], o[2], o[3]));
                    report(format!("skeletal {name} {what} {used} frames"), t);
                }
            }
            for (what, o) in [("v", [p[0], nul, nul, nul]), ("n", [nul, p[1], nul, nul]), ("vnst", p)] {
                for (name, f, g) in [("md3", C_Mod_MD3_AnimateVertices as Animate, rust_md3 as Animate), ("mdl", C_Mod_MDL_AnimateVertices, rust_mdl)] {
                    let t = time(&mut || f(&*small.m, fb.as_ptr(), null(), o[0], o[1], o[2], o[3]), &mut || g(&*small.m, fb.as_ptr(), null(), o[0], o[1], o[2], o[3]));
                    report(format!("{name} {what} {used} frames"), t);
                }
            }
        }
    }
}
