// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Light sampling (light.rs) and skel_build's bone loop (skelbuild.rs) against the engine's C: random light grids,
//! random BSP trees with lightmapped surfaces, random world and dynamic lights with logged traces, random skeletons.
//! All outputs are compared bit for bit (any NaN equals any NaN). Broken grids, surface ranges and frame numbers,
//! where the C reads out of bounds, only run in Rust. The benchmarks are `#[ignore]`d.
#![cfg(feature = "difftest")]

use std::cell::RefCell;
use std::hint::black_box;
use std::ptr::{null, null_mut};
use std::time::Instant;
use xrs::light::*;
use xrs::skelbuild::xrs_skel_build;
use xrs::sys::*;

type Blocked = unsafe extern "C" fn(*const f32, *const f32) -> bool;
extern "C" {
    fn C_Mod_Q3BSP_LightPoint(model: *mut model_t, p: *const f32, a: *mut f32, d: *mut f32, n: *mut f32);
    fn C_Mod_BSP_LightPoint(model: *mut model_t, p: *const f32, a: *mut f32, d: *mut f32, n: *mut f32);
    fn C_light_R_CompleteLightPoint(a: *mut f32, d: *mut f32, n: *mut f32, p: *const f32, flags: i32, lightmapintensity: f32, ambientintensity: f32);
    fn C_skel_build(model: *const model_t, skeleton: *mut skeleton_t, first: i32, last: i32, blends: *const frameblend_t, n: i32, retain: f32);
    fn C_light_setup(sin: *const f32, styles: *const f32, world: *mut model_t, worldlights: *const memexpandablearray_t, lights: *const *mut rtlight_t, n: i32, rtworld: bool, linear: f32, bias: f32, scale: f32, blocked: Blocked);
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        self.u() % n
    }
    /// -r to r
    fn f(&mut self, r: f32) -> f32 {
        (self.u() as f32 / 1073741824.0 - 1.0) * r
    }
    fn v(&mut self, r: f32) -> [f32; 3] {
        [self.f(r), self.f(r), self.f(r)]
    }
    /// a point, now and then with a component that is on the grid, huge, NaN or infinite
    fn point(&mut self, r: f32) -> [f32; 3] {
        let mut p = self.v(r);
        if self.n(4) == 0 {
            p[self.n(3) as usize] = [0.0, -0.0, 64.0, 128.0, 1e10, -1e10, f32::NAN, f32::INFINITY, f32::NEG_INFINITY][self.n(9) as usize];
        }
        p
    }
}

fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|f| if f.is_nan() { 0x7fc00000 } else { f.to_bits() }).collect()
}

fn zeroed<T>() -> Box<T> {
    unsafe { Box::<T>::new_zeroed().assume_init() }
}

/// mod_md3_sin as model_alias.c fills it
fn sintable() -> [f32; 320] {
    std::array::from_fn(|i| (i as f64 * std::f64::consts::PI * 2.0 / 256.0).sin() as f32)
}

/// the C's globals are shared by the tests
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

unsafe extern "C" fn never(_: *const f32, _: *const f32) -> bool {
    false
}

unsafe fn setup(styles: &[f32; 256]) {
    C_light_setup(sintable().as_ptr(), styles.as_ptr(), null_mut(), null(), null(), 0, false, 0.0, 0.0, 0.0, never);
}

struct Grid {
    model: Box<model_t>,
    _cells: Vec<q3dlightgrid_t>,
}

fn grid(r: &mut Rng, max: u32) -> Grid {
    let size = [1 + r.n(max) as i32, 1 + r.n(max) as i32, 1 + r.n(max) as i32];
    let n = size.iter().product::<i32>();
    let mut cells: Vec<q3dlightgrid_t> = (0..n)
        .map(|_| {
            let b = [r.u(), r.u()];
            unsafe { std::mem::transmute::<[u32; 2], q3dlightgrid_t>(b.map(|x| x ^ (x >> 7))) }
        })
        .collect();
    let mut model = zeroed::<model_t>();
    let q = &mut model.brushq3;
    q.num_lightgrid = n;
    q.data_lightgrid = cells.as_mut_ptr();
    q.num_lightgrid_isize = size;
    let cell = [64.0f32, 64.0, 128.0];
    for a in 0..3 {
        q.num_lightgrid_indexfromworld.m[a][a] = 1.0 / cell[a];
        q.num_lightgrid_indexfromworld.m[a][3] = size[a] as f32 * 0.5;
    }
    q.num_lightgrid_indexfromworld.m[3][3] = 1.0;
    Grid { model, _cells: cells }
}

unsafe extern "C" fn rust_q3(m: *mut model_t, p: *const f32, a: *mut f32, d: *mut f32, n: *mut f32) {
    thread_local!(static SIN: [f32; 320] = sintable());
    SIN.with(|s| xrs_q3bsp_lightpoint(m, p, a, d, n, s.as_ptr()));
}

#[test]
fn q3_grid_matches() {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(5);
    unsafe { setup(&[1.0; 256]) };
    let mut lit = 0;
    for _ in 0..1500 {
        let mut g = grid(&mut r, 9);
        if r.n(50) == 0 {
            g.model.brushq3.num_lightgrid = 0;
        }
        for _ in 0..200 {
            let p = r.point(400.0);
            let start: [f32; 9] = if r.n(2) == 0 { [0.0; 9] } else { std::array::from_fn(|_| r.f(2.0)) };
            let (mut c, mut x) = (start, start);
            unsafe {
                let (a, b) = (c.as_mut_ptr(), x.as_mut_ptr());
                C_Mod_Q3BSP_LightPoint(&mut *g.model, p.as_ptr(), a, a.add(3), a.add(6));
                rust_q3(&mut *g.model, p.as_ptr(), b, b.add(3), b.add(6));
            }
            assert_eq!(bits(&c), bits(&x), "p {p:?} size {:?}", g.model.brushq3.num_lightgrid_isize);
            lit += (c[6..] != start[6..]) as u32;
        }
    }
    assert!(lit > 250_000, "{lit}");
}

#[test]
fn q3_grid_broken_sizes_stay_in_bounds() {
    let mut r = Rng(6);
    for _ in 0..20000 {
        let mut g = grid(&mut r, 4);
        for s in &mut g.model.brushq3.num_lightgrid_isize {
            if r.n(2) == 0 {
                *s = [0, -1, -5, 50, i32::MAX, i32::MIN, 100000][r.n(7) as usize];
            }
        }
        if r.n(5) == 0 {
            g.model.brushq3.num_lightgrid = -3;
        }
        let (p, mut x) = (r.point(1e6), [0.0f32; 9]);
        let b = x.as_mut_ptr();
        unsafe { rust_q3(&mut *g.model, p.as_ptr(), b, b.add(3), b.add(6)) };
    }
}

/// A random tree of planes with lightmapped surfaces on the nodes. Everything it points to is kept alive in it.
struct Bsp {
    model: Box<model_t>,
    nodes: Vec<mnode_t>,
    surfaces: Vec<msurface_t>,
    _keep: (Vec<mplane_t>, Vec<msurface_lightmapinfo_s>, Vec<mtexinfo_t>, Vec<Vec<u8>>, Vec<Box<texture_t>>),
}

fn bsp(r: &mut Rng, depth: u32) -> Bsp {
    let inner = (1usize << depth) - 1;
    let total = inner * 2 + 1;
    let zero = |n: usize| -> Vec<mnode_t> { (0..n).map(|_| unsafe { std::mem::zeroed() }).collect() };
    let mut nodes = zero(total);
    let mut planes: Vec<mplane_t> = (0..inner).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut textures: Vec<Box<texture_t>> = vec![zeroed(), zeroed()];
    textures[0].basematerialflags = 0x40;
    textures[1].basematerialflags = 0x80;
    let nsurf = 1 + r.n(40) as usize;
    let mut samples: Vec<Vec<u8>> = vec![];
    let mut texinfo: Vec<mtexinfo_t> = (0..nsurf).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut infos: Vec<msurface_lightmapinfo_s> = (0..nsurf).map(|_| unsafe { std::mem::zeroed() }).collect();
    let mut surfaces: Vec<msurface_t> = (0..nsurf).map(|_| unsafe { std::mem::zeroed() }).collect();
    for i in 0..nsurf {
        for a in 0..2 {
            // mostly axis aligned, some slanted
            texinfo[i].vecs[a] = if r.n(3) == 0 { [r.f(1.5), r.f(1.5), r.f(1.5), r.f(100.0)] } else { [(a == 0) as i32 as f32, (a == 1) as i32 as f32, 0.0, r.f(20.0)] };
            infos[i].texturemins[a] = (r.n(40) as i32 - 30) * 16;
            infos[i].extents[a] = 16 * (1 + r.n(30) as i32);
        }
        let size = 3 * ((infos[i].extents[0] >> 4) + 1) * ((infos[i].extents[1] >> 4) + 1);
        samples.push((0..size * 4).map(|_| (r.u() >> 8) as u8).collect());
        infos[i].texinfo = &mut texinfo[i];
        infos[i].samples = if r.n(12) == 0 { null_mut() } else { samples[i].as_mut_ptr() };
        infos[i].styles = std::array::from_fn(|_| if r.n(3) == 0 { 255 } else { r.n(255) as u8 });
        surfaces[i].texture = [&mut *textures[0] as *mut texture_t, &mut *textures[0], &mut *textures[0], &mut *textures[0], &mut *textures[1], null_mut()][r.n(6) as usize];
        surfaces[i].lightmapinfo = if r.n(12) == 0 { null_mut() } else { &mut infos[i] };
    }
    let base = nodes.as_mut_ptr();
    for i in 0..inner {
        let p = &mut planes[i];
        p.type_ = [0, 1, 2, 2, 3, 4, 5][r.n(7) as usize];
        let mut normal = r.v(1.0);
        if p.type_ < 3 {
            normal = [0.0; 3];
            normal[p.type_ as usize] = 1.0;
        }
        p.__bindgen_anon_1.__bindgen_anon_1 = mplane_s__bindgen_ty_1__bindgen_ty_1 { normal, dist: [r.f(300.0), r.f(300.0), (r.n(9) as f32 - 4.0) * 64.0][r.n(3) as usize] };
        nodes[i].plane = p;
        nodes[i].children = unsafe { [base.add(2 * i + 1), base.add(2 * i + 2)] };
        let first = r.n(nsurf as u32);
        nodes[i].firstsurface = first;
        nodes[i].numsurfaces = r.n((nsurf as u32 - first).min(5) + 1);
    }
    let mut model = zeroed::<model_t>();
    model.num_surfaces = nsurf as i32;
    model.data_surfaces = surfaces.as_mut_ptr();
    model.brush.data_nodes = base;
    model.brushq1.lightdata = samples[0].as_mut_ptr();
    Bsp { model, nodes, surfaces, _keep: (planes, infos, texinfo, samples, textures) }
}

unsafe fn styles(r: &mut Rng) -> [f32; 256] {
    let s = std::array::from_fn(|_| r.f(1.1) + 1.0);
    setup(&s);
    s
}

#[test]
fn bsp_lightmap_matches() {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(7);
    let st = unsafe { styles(&mut r) };
    let mut hits = 0;
    for _ in 0..6000 {
        let depth = 1 + r.n(7);
        let mut b = bsp(&mut r, depth);
        if r.n(60) == 0 {
            b.model.brushq1.lightdata = null_mut();
        }
        b.model.brushq1.hulls[0].firstclipnode = r.n(3) as i32;
        for _ in 0..60 {
            let mut p = r.point(400.0);
            if r.n(4) == 0 {
                p[2] = (r.n(9) as f32 - 4.0) * 64.0 - [0.0, 0.125][r.n(2) as usize];
            }
            let start: [f32; 9] = if r.n(2) == 0 { [0.0; 9] } else { std::array::from_fn(|_| r.f(2.0)) };
            let (mut c, mut x) = (start, start);
            unsafe {
                let (a, y) = (c.as_mut_ptr(), x.as_mut_ptr());
                C_Mod_BSP_LightPoint(&mut *b.model, p.as_ptr(), a, a.add(3), a.add(6));
                xrs_bsp_lightpoint(&*b.model, p.as_ptr(), y, y.add(3), y.add(6), st.as_ptr());
            }
            assert_eq!(bits(&c), bits(&x), "p {p:?}");
            hits += (c[..3] != start[..3]) as u32;
        }
    }
    assert!(hits > 20_000, "{hits}");
}

/// Lightmaps one luxel wide or high, where the C reads in front of the lightmap. With valid bytes there (so the
/// test's C is in bounds) of 0, the result is the C's.
#[test]
fn bsp_thin_lightmaps() {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(8);
    let st = unsafe { styles(&mut r) };
    for _ in 0..4000 {
        let mut b = bsp(&mut r, 4);
        for i in 0..b.surfaces.len() {
            let info = &mut b._keep.1[i];
            info.extents[r.n(2) as usize] = 0;
            let block = 3 * ((info.extents[0] >> 4) + 1) as usize * ((info.extents[1] >> 4) + 1) as usize;
            let row = 3 * ((info.extents[0] >> 4) + 1) as usize + 3;
            let v = &mut b._keep.3[i];
            v.splice(0..0, std::iter::repeat_n(0, row));
            info.samples = unsafe { v.as_mut_ptr().add(row) };
            assert!(v.len() >= row + 4 * block);
        }
        for _ in 0..40 {
            let p = r.v(400.0);
            let (mut c, mut x) = ([0.0f32; 9], [0.0f32; 9]);
            unsafe {
                let (a, y) = (c.as_mut_ptr(), x.as_mut_ptr());
                C_Mod_BSP_LightPoint(&mut *b.model, p.as_ptr(), a, a.add(3), a.add(6));
                xrs_bsp_lightpoint(&*b.model, p.as_ptr(), y, y.add(3), y.add(6), st.as_ptr());
            }
            assert_eq!(bits(&c), bits(&x), "p {p:?}");
        }
        // surface ranges past the end
        for n in &mut b.nodes {
            n.numsurfaces = r.u();
            n.firstsurface = [n.firstsurface, r.u() * 2][r.n(2) as usize];
        }
        let (p, mut x) = (r.v(400.0), [0.0f32; 9]);
        let y = x.as_mut_ptr();
        unsafe { xrs_bsp_lightpoint(&*b.model, p.as_ptr(), y, y.add(3), y.add(6), st.as_ptr()) };
    }
}

thread_local!(static TRACES: RefCell<Vec<[u32; 6]>> = const { RefCell::new(vec![]) });
unsafe extern "C" fn blocked(p: *const f32, o: *const f32) -> bool {
    let k = std::array::from_fn(|i| if i < 3 { (*p.add(i)).to_bits() } else { (*o.add(i - 3)).to_bits() });
    TRACES.with(|t| t.borrow_mut().push(k));
    k[3] & 4 != 0
}

fn random_light(r: &mut Rng, l: &mut rtlight_t) {
    l.radius = [r.f(200.0) + 300.0, r.f(500.0) + 500.0, 0.0, -100.0][[0, 0, 0, 1, 1, 1, 2, 3][r.n(8) as usize]];
    l.shadoworigin = r.v(400.0);
    l.currentcolor = std::array::from_fn(|_| r.f(1.0) + 0.9);
    l.shadow = r.n(2) as i32;
    l.flags = r.n(4) as i32;
}

struct Lights {
    array: memexpandablearray_t,
    ptrs: Vec<*mut rtlight_t>,
    _records: Vec<Vec<dlight_t>>,
    _flags: Vec<Vec<u8>>,
    _arrays: Vec<memexpandablearray_array_s>,
    _dyn: Vec<Box<rtlight_t>>,
}

fn lights(r: &mut Rng, narrays: usize, per: usize, ndyn: usize) -> Lights {
    let mut records: Vec<Vec<dlight_t>> = vec![];
    let mut flags: Vec<Vec<u8>> = vec![];
    for _ in 0..narrays {
        records.push(
            (0..per)
                .map(|_| {
                    let mut d: dlight_t = unsafe { std::mem::zeroed() };
                    random_light(r, &mut d.rtlight);
                    d
                })
                .collect(),
        );
        flags.push((0..per).map(|_| (r.n(3) != 0) as u8).collect());
    }
    let mut arrays: Vec<memexpandablearray_array_s> = records
        .iter_mut()
        .zip(&mut flags)
        .map(|(d, f)| memexpandablearray_array_s { data: d.as_mut_ptr() as *mut u8, allocflags: f.as_mut_ptr(), numflaggedrecords: f.iter().filter(|&&x| x != 0).count() })
        .collect();
    let mut dynamic: Vec<Box<rtlight_t>> = (0..ndyn)
        .map(|_| {
            let mut l = zeroed();
            random_light(r, &mut l);
            l
        })
        .collect();
    let array = memexpandablearray_t { mempool: null_mut(), recordsize: std::mem::size_of::<dlight_t>(), numrecordsperarray: per, numarrays: narrays, maxarrays: narrays, arrays: arrays.as_mut_ptr() };
    Lights { array, ptrs: dynamic.iter_mut().map(|l| &mut **l as *mut rtlight_t).collect(), _records: records, _flags: flags, _arrays: arrays, _dyn: dynamic }
}

#[test]
fn complete_lightpoint_matches() {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(9);
    let mut traces = 0;
    for _ in 0..4000 {
        let mut g = grid(&mut r, 6);
        g.model.lit = r.n(8) != 0;
        g.model.brush.LightPoint = [Some(C_Mod_Q3BSP_LightPoint as unsafe extern "C" fn(_, _, _, _, _)), None][(r.n(12) == 0) as usize];
        let world: *mut model_t = if r.n(12) == 0 { null_mut() } else { &mut *g.model };
        let (na, nd) = (r.n(4) as usize, r.n(6) as usize);
        let l = lights(&mut r, na, 8, nd);
        let rtworld = r.n(2) == 0;
        let (linear, bias, scale) = ([2.0, 1.0, r.f(3.0)][r.n(3) as usize], [1.0, 0.0, r.f(1.0)][r.n(3) as usize], [1.0, r.f(2.0)][r.n(2) as usize]);
        unsafe { C_light_setup(sintable().as_ptr(), [1.0f32; 256].as_ptr(), world, &l.array, l.ptrs.as_ptr(), nd as i32, rtworld, linear, bias, scale, blocked) };
        for _ in 0..20 {
            let p = if r.n(20) == 0 && nd > 0 { unsafe { (*l.ptrs[0]).shadoworigin } } else { r.point(400.0) };
            let (flags, li, ai) = (r.n(8) as i32, [1.0, r.f(2.0)][r.n(2) as usize], [0.0, r.f(0.5)][r.n(2) as usize]);
            let lit = !world.is_null() && g.model.lit && g.model.brush.LightPoint.is_some();
            let src = LightSources {
                worldmodel: world,
                lightpoint: if lit { Some(rust_q3) } else { None },
                worldlights: &l.array,
                lights: l.ptrs.as_ptr(),
                blocked,
                numlights: nd as i32,
                worldlightflag: if rtworld { 2 } else { 1 },
                linearscale: linear,
                dividebias: bias,
                intensityscale: scale,
                lightmapintensity: li,
                ambientintensity: ai,
            };
            let (mut c, mut x) = ([7.0f32; 9], [7.0f32; 9]);
            let (a, b) = (c.as_mut_ptr(), x.as_mut_ptr());
            unsafe { C_light_R_CompleteLightPoint(a, a.add(3), a.add(6), p.as_ptr(), flags, li, ai) };
            let tc = TRACES.with(|t| std::mem::take(&mut *t.borrow_mut()));
            unsafe { xrs_completelightpoint(&src, b, b.add(3), b.add(6), p.as_ptr(), flags) };
            let tr = TRACES.with(|t| std::mem::take(&mut *t.borrow_mut()));
            assert_eq!(tc, tr);
            assert_eq!(bits(&c), bits(&x), "p {p:?} flags {flags}");
            traces += tc.len();
        }
    }
    assert!(traces > 20_000, "{traces}");
}

struct Skel {
    model: Box<model_t>,
    matrices: Vec<matrix4x4_t>,
    _poses: Vec<i16>,
}

fn skel(r: &mut Rng, bones: usize, frames: usize) -> Skel {
    let mut poses: Vec<i16> = vec![];
    for _ in 0..bones * frames {
        for _ in 0..3 {
            poses.push(r.u() as i16);
        }
        // mostly unit quaternions, some raw, some zero
        match r.n(10) {
            0 => poses.extend((0..4).map(|_| r.u() as i16)),
            1 => poses.extend([0, 0, 0, [0, -32767, 32767, i16::MIN][r.n(4) as usize]]),
            _ => {
                let q: [f32; 4] = std::array::from_fn(|_| r.f(1.0));
                let l = q.iter().map(|x| x * x).sum::<f32>().sqrt();
                poses.extend(q.map(|x| (x / l * 32767.0) as i16));
            }
        }
    }
    let mut model = zeroed::<model_t>();
    model.num_bones = bones as i32;
    model.num_poses = frames as i32;
    model.num_posescale = [1.0 / 32767.0, r.f(0.01)][r.n(2) as usize];
    model.data_poses7s = poses.as_mut_ptr();
    let matrices = (0..bones).map(|_| matrix4x4_t { m: std::array::from_fn(|_| std::array::from_fn(|_| r.f(30.0))) }).collect();
    Skel { model, matrices, _poses: poses }
}

fn flat(m: &[matrix4x4_t]) -> Vec<u32> {
    m.iter().flat_map(|m| bits(m.m.as_flattened())).collect()
}

unsafe fn run_c(s: &Skel, m: &mut [matrix4x4_t], first: i32, last: i32, blends: &[frameblend_t], retain: f32) {
    let mut sk = skeleton_t { model: &*s.model, relativetransforms: m.as_mut_ptr() };
    C_skel_build(&*s.model, &mut sk, first, last, blends.as_ptr(), blends.len() as i32, retain);
}
unsafe fn run_rust(s: &Skel, m: &mut [matrix4x4_t], first: i32, last: i32, blends: &[frameblend_t], retain: f32) {
    let o = &*s.model;
    xrs_skel_build(m.as_mut_ptr(), first, last, o.data_poses7s, o.num_poses, o.num_bones, o.num_posescale, blends.as_ptr(), blends.len() as i32, retain);
}

#[test]
fn skel_build_matches() {
    let mut r = Rng(10);
    for n in 0..40000 {
        let (bones, frames) = (1 + r.n(12) as usize, 1 + r.n(5));
        let s = skel(&mut r, bones, frames as usize);
        let nb = r.n(9);
        let blends: Vec<frameblend_t> = (0..nb).map(|_| frameblend_t { subframe: r.n(frames) as i32, lerp: [1.0, 0.5, r.f(0.5) + 0.5, r.f(3.0), 1e30, f32::INFINITY][[0, 1, 2, 2, 2, 2, 2, 2, 3, 3, 4, 5][r.n(12) as usize]] }).collect();
        let retain = [0.0, 1.0, 0.5, r.f(0.5) + 0.5, r.f(10.0), f32::NAN][[0, 0, 1, 2, 3, 3, 3, 4, 5][r.n(9) as usize]];
        let (first, last) = (r.n(bones as u32) as i32, r.n(bones as u32 + 1) as i32 - 1);
        let (mut c, mut x) = (s.matrices.clone(), s.matrices.clone());
        unsafe {
            run_c(&s, &mut c, first, last, &blends, retain);
            run_rust(&s, &mut x, first, last, &blends, retain);
        }
        assert_eq!(flat(&c), flat(&x), "case {n}: bones {first}..={last} blends {blends:?} retain {retain}");
        // frames the model doesn't have
        let bad: Vec<frameblend_t> = blends.iter().map(|b| frameblend_t { subframe: [-1, i32::MAX, i32::MIN, frames as i32][r.n(4) as usize], ..*b }).collect();
        unsafe { run_rust(&s, &mut x, first, last, &bad, retain) };
    }
}

/// runs the two alternating, prints the fastest round of each in ns per call
fn compare(name: &str, calls: u32, mut c: impl FnMut(), mut x: impl FnMut()) {
    let (mut tc, mut tx) = (f64::MAX, f64::MAX);
    for _ in 0..60 {
        let t = Instant::now();
        c();
        tc = tc.min(t.elapsed().as_secs_f64());
        let t = Instant::now();
        x();
        tx = tx.min(t.elapsed().as_secs_f64());
    }
    let ns = 1e9 / calls as f64;
    println!("{name:34} C {:8.1} ns  Rust {:8.1} ns  C/Rust {:.2}", tc * ns, tx * ns, tc / tx);
}

#[test]
#[ignore]
fn bench() {
    let _l = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(11);
    let st = unsafe { styles(&mut r) };
    let mut g = grid(&mut r, 60);
    let gm: *mut model_t = &mut *g.model;
    let pts: Vec<[f32; 3]> = (0..2000).map(|_| r.v(1500.0)).collect();
    let n = pts.len() as u32;
    type F = unsafe extern "C" fn(*mut model_t, *const f32, *mut f32, *mut f32, *mut f32);
    let each = |m: *mut model_t, f: F| {
        for p in &pts {
            let mut o = [0.0f32; 9];
            let a = o.as_mut_ptr();
            unsafe { black_box(f)(m, p.as_ptr(), a, a.add(3), a.add(6)) };
            black_box(&o);
        }
    };
    compare("Q3 light grid", n, || each(gm, C_Mod_Q3BSP_LightPoint), || each(gm, rust_q3));
    let mut b = bsp(&mut r, 12);
    let bm: *mut model_t = &mut *b.model;
    static STYLES: std::sync::OnceLock<[f32; 256]> = std::sync::OnceLock::new();
    STYLES.set(st).unwrap();
    unsafe extern "C" fn rust_bsp(m: *mut model_t, p: *const f32, a: *mut f32, d: *mut f32, n: *mut f32) {
        xrs_bsp_lightpoint(m, p, a, d, n, STYLES.get().unwrap().as_ptr());
    }
    compare("BSP lightmap", n, || each(bm, C_Mod_BSP_LightPoint), || each(bm, rust_bsp));

    unsafe extern "C" fn rust_q3_fast(m: *mut model_t, p: *const f32, a: *mut f32, d: *mut f32, n: *mut f32) {
        static SIN: std::sync::OnceLock<[f32; 320]> = std::sync::OnceLock::new();
        xrs_q3bsp_lightpoint(m, p, a, d, n, SIN.get_or_init(sintable).as_ptr());
    }
    g.model.lit = true;
    g.model.brush.LightPoint = Some(C_Mod_Q3BSP_LightPoint);
    let l = lights(&mut r, 2, 128, 16);
    unsafe { C_light_setup(sintable().as_ptr(), st.as_ptr(), gm, &l.array, l.ptrs.as_ptr(), 16, true, 2.0, 1.0, 1.0, never) };
    let src = LightSources { worldmodel: gm, lightpoint: Some(rust_q3_fast), worldlights: &l.array, lights: l.ptrs.as_ptr(), blocked: never, numlights: 16, worldlightflag: 2, linearscale: 2.0, dividebias: 1.0, intensityscale: 1.0, lightmapintensity: 1.0, ambientintensity: 0.0 };
    for (name, flags) in [("complete, grid only", 1), ("complete, grid + 16 dlights", 5), ("complete, grid + 170 world lights", 3)] {
        compare(
            name,
            n,
            || {
                for p in &pts {
                    let mut o = [0.0f32; 9];
                    let a = o.as_mut_ptr();
                    unsafe { C_light_R_CompleteLightPoint(a, a.add(3), a.add(6), p.as_ptr(), flags, 1.0, 0.0) };
                    black_box(&o);
                }
            },
            || {
                for p in &pts {
                    let mut o = [0.0f32; 9];
                    let a = o.as_mut_ptr();
                    unsafe { xrs_completelightpoint(black_box(&src), a, a.add(3), a.add(6), p.as_ptr(), flags) };
                    black_box(&o);
                }
            },
        );
    }

    // a player model: 70 bones
    let s = skel(&mut r, 70, 200);
    for nb in [1, 2, 4] {
        let blends: Vec<frameblend_t> = (0..nb).map(|i| frameblend_t { subframe: 13 * i + 5, lerp: 1.0 / nb as f32 }).collect();
        for retain in [0.0, 0.3] {
            let (mut c, mut x) = (s.matrices.clone(), s.matrices.clone());
            compare(&format!("skel_build 70 bones, {nb} poses, {retain}"), 100, || (0..100).for_each(|_| unsafe { run_c(&s, black_box(&mut c), 0, 69, &blends, retain) }), || (0..100).for_each(|_| unsafe { run_rust(&s, black_box(&mut x), 0, 69, &blends, retain) }));
        }
    }
}
