// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! src/rsurf/ against gl_rmain.c: random surface batches with all deforms, tcgens, turbulence, skeletal animation and
//! lightstyles; tcmods; fog; decals. The Rust runs behind the engine's own glue (difftest/rsurf.rs). All of rsurface,
//! the statistics and every array are compared bit for bit (any NaN equals any NaN). Benchmarks are `#[ignore]`d.
#![cfg(feature = "difftest")]

use std::hint::black_box;
use std::mem::{size_of, zeroed, MaybeUninit};
use std::ptr::{null, null_mut};
use std::time::Instant;
use xrs::matrix::Matrix4x4;
use xrs::rsurf::state::*;
use xrs::sys::*;

/// test_settings_t of difftest/rsurf.rs
#[repr(C)]
struct Settings {
    debugdynamic: i32,
    multidraw: i32,
    mintriangles: i32,
    deform: i32,
    areaweighting: i32,
    bias: f32,
    intensity: f32,
    decaltime: f32,
    fadetime: f32,
    decalmodels: i32,
    decalsmax: i32,
    decalsequence: u32,
    forward: [f32; 3],
    right: [f32; 3],
    up: [f32; 3],
    origin: [f32; 3],
    time: f64,
    fogabove: bool,
    fogenabled: bool,
    lightstyles: *const u16,
    fogtable: *const f32,
    water: Matrix4x4,
    worldentity: *mut entity_render_t,
    surfacevisible: *mut u8,
}

macro_rules! sides {
    ($($field:ident $c:ident $r:ident: $t:ty;)*) => {
        #[allow(improper_ctypes)]
        extern "C" {
            static mut C_rsurf_rsurface: RSurface;
            static mut R_rsurf_rsurface: RSurface;
            fn srand(seed: u32);
        }
        mod ffi { #[allow(improper_ctypes)] extern "C" { $(pub fn $c(); pub fn $r();)* } }
        #[derive(Clone, Copy)]
        struct Side { rsurface: *mut RSurface, $($field: $t,)* }
        fn sides() -> [Side; 2] {
            unsafe { [
                Side { rsurface: &raw mut C_rsurf_rsurface, $($field: std::mem::transmute::<unsafe extern "C" fn(), $t>(ffi::$c),)* },
                Side { rsurface: &raw mut R_rsurf_rsurface, $($field: std::mem::transmute::<unsafe extern "C" fn(), $t>(ffi::$r),)* },
            ] }
        }
    };
}
sides! {
    setup C_rsurf_setup R_rsurf_setup: unsafe extern "C" fn(*const Settings);
    prepare C_rsurf_RSurf_PrepareVerticesForBatch R_rsurf_RSurf_PrepareVerticesForBatch: unsafe extern "C" fn(i32, i32, *const *const msurface_t);
    fog C_rsurf_RSurf_FogVertex R_rsurf_RSurf_FogVertex: unsafe extern "C" fn(*const f32) -> f32;
    tcmod C_rsurf_tcmod R_rsurf_tcmod: unsafe extern "C" fn(*mut Matrix4x4, *mut q3shaderinfo_layer_tcmod_t, i32);
    arena_reset C_rsurf_arena_reset R_rsurf_arena_reset: unsafe extern "C" fn(bool) -> bool;
    stats C_rsurf_stats R_rsurf_stats: unsafe extern "C" fn(*mut i32) -> i32;
    drawndecals C_rsurf_drawndecals R_rsurf_drawndecals: unsafe extern "C" fn() -> i32;
    set_bih C_rsurf_set_bih R_rsurf_set_bih: unsafe extern "C" fn(i32, *const i32, *const i32);
    splat C_rsurf_splat R_rsurf_splat: unsafe extern "C" fn(*mut entity_render_t, *const f32, *const f32, *const f32, *const f32, f32, u32);
    fade C_rsurf_fade R_rsurf_fade: unsafe extern "C" fn(*mut entity_render_t);
    draw C_rsurf_draw R_rsurf_draw: unsafe extern "C" fn(*mut entity_render_t);
    reset C_rsurf_R_DecalSystem_Reset R_rsurf_R_DecalSystem_Reset: unsafe extern "C" fn(*mut decalsystem_t);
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
    fn one_in(&mut self, n: u32) -> bool {
        self.n(n) == 0
    }
    /// -r to r
    fn f(&mut self, r: f32) -> f32 {
        (self.u() as f32 / 1073741824.0 - 1.0) * r
    }
    fn v(&mut self, r: f32) -> [f32; 3] {
        [self.f(r), self.f(r), self.f(r)]
    }
    fn unit(&mut self) -> [f32; 3] {
        let v = self.v(1.0);
        let l = v.iter().map(|x| x * x).sum::<f32>().sqrt().max(0.01);
        v.map(|x| x / l)
    }
    fn odd(&mut self) -> f32 {
        [0.0, -0.0, 1.0, -1.0, 0.5, 1e10, -3e9, 1e-20, 1e20, f32::NAN, f32::INFINITY, f32::NEG_INFINITY][self.n(12) as usize]
    }
    fn matrix(&mut self) -> Matrix4x4 {
        let mut m = Matrix4x4 { m: [[0.0; 4]; 4] };
        for r in 0..3 {
            for c in 0..3 {
                m.m[r][c] = self.f(1.0);
            }
            m.m[r][3] = self.f(100.0);
        }
        m.m[3][3] = 1.0;
        m
    }
    fn wavefunc(&mut self) -> i32 {
        self.n(9) as i32 | if self.one_in(3) { (self.n(6) as i32) << 8 } else { 0 }
    }
    fn waveparms(&mut self) -> [f32; 4] {
        let mut p = [self.f(4.0), self.f(4.0), self.f(3.0), self.f(3.0)];
        for p in &mut p {
            if self.one_in(5) {
                *p = 0.0;
            }
        }
        p
    }
}

fn word(x: u32) -> u32 {
    if x & 0x7fffffff > 0x7f800000 {
        0x7fc00000
    } else {
        x
    }
}
fn bits(v: &[f32]) -> Vec<u32> {
    v.iter().map(|f| word(f.to_bits())).collect()
}

static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn lock() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// a model, one texture and what the engine would have set up for them
struct Scene {
    lightstyles: Vec<u16>,
    fogtable: Vec<f32>,
    settings: Settings,
    rs: RSurface,
    surfaces: Vec<msurface_t>,
    floats: Vec<Vec<f32>>,
    bytes: Vec<Vec<u8>>,
    elements: Vec<i32>,
    elements16: Vec<u16>,
    offsets: Vec<i32>,
    lightmaps: Vec<Box<msurface_lightmapinfo_t>>,
    texture: Box<texture_t>,
    pass: Box<texture_shaderpass_t>,
    vertices: usize,
}

fn fake_buffer(k: usize) -> *const r_meshbuffer_t {
    (0x1000 + k * 64) as *const r_meshbuffer_t
}

fn settings(r: &mut Rng, lightstyles: &[u16], fogtable: &[f32]) -> Settings {
    Settings {
        debugdynamic: r.one_in(20) as i32,
        multidraw: r.n(2) as i32,
        mintriangles: r.n(20) as i32,
        deform: !r.one_in(8) as i32,
        areaweighting: r.n(2) as i32,
        bias: 0.125,
        intensity: 2.0,
        decaltime: 5.0,
        fadetime: if r.one_in(4) { 0.0 } else { 3.0 },
        decalmodels: 1,
        decalsmax: 1 + r.n(20) as i32,
        decalsequence: r.n(40),
        forward: r.unit(),
        right: r.unit(),
        up: r.unit(),
        origin: r.v(100.0),
        time: 100.0 + r.n(100) as f64 * 0.1,
        fogabove: r.one_in(2),
        fogenabled: r.one_in(2),
        lightstyles: lightstyles.as_ptr(),
        fogtable: fogtable.as_ptr(),
        water: Matrix4x4 { m: [[1.0, 0.0, 0.0, 0.013], [0.0, 1.0, 0.0, -0.021], [0.0, 0.0, 1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] },
        worldentity: null_mut(),
        surfacevisible: null_mut(),
    }
}

impl Scene {
    fn new(r: &mut Rng, max_surfaces: u32, max_quads: u32) -> Scene {
        let count = 1 + r.n(max_surfaces) as usize;
        let mut surfaces = Vec::new();
        let mut elements = Vec::new();
        let gap = if r.one_in(3) { r.n(4) as i32 } else { 0 };
        let mut firstvertex = if r.one_in(3) { r.n(9) as i32 } else { 0 };
        for _ in 0..count {
            let mut s: msurface_t = unsafe { zeroed() };
            let quads = if r.one_in(12) { 0 } else { 1 + r.n(max_quads) as i32 };
            s.num_firstvertex = firstvertex;
            s.num_vertices = quads * 4 + if quads > 0 && r.one_in(4) { r.n(4) as i32 } else { 0 };
            s.num_firsttriangle = elements.len() as i32 / 3;
            s.num_triangles = quads * 2;
            for q in 0..quads {
                for e in [0, 1, 2, 0, 2, 3] {
                    let e = if r.one_in(30) { r.n(s.num_vertices as u32) as i32 } else { q * 4 + e };
                    elements.push(firstvertex + e);
                }
            }
            firstvertex += s.num_vertices + gap;
            surfaces.push(s);
        }
        let vertices = firstvertex as usize + 1;
        elements.extend([0; 3]);

        let strange = r.one_in(12);
        let mut floats: Vec<Vec<f32>> = Vec::new();
        for (size, range) in [(3, 300.0), (3, 1.0), (3, 1.0), (3, 1.0), (4, 1.0), (2, 2.0), (2, 1.0)] {
            let mut v: Vec<f32> = (0..vertices * size).map(|_| r.f(range)).collect();
            if strange {
                for _ in 0..1 + v.len() / 20 {
                    let i = r.n(v.len() as u32) as usize;
                    v[i] = r.odd();
                }
            }
            if size == 3 && r.one_in(6) {
                // repeated and zero vectors
                for i in 1..vertices {
                    if r.one_in(3) {
                        v.copy_within(i * 3 - 3..i * 3, i * 3);
                    } else if r.one_in(5) {
                        v[i * 3..i * 3 + 3].fill(0.0);
                    }
                }
            }
            floats.push(v);
        }
        let bones = 1 + r.n(20) as usize;
        floats.push((0..bones * 12).map(|_| r.f(1.5)).collect());
        let mut index = Vec::new();
        let mut weight = Vec::new();
        for i in 0..vertices {
            if i > 0 && r.one_in(2) {
                index.extend_from_within(index.len() - 4..);
                weight.extend_from_within(weight.len() - 4..);
                continue;
            }
            index.extend((0..4).map(|_| r.n(bones as u32) as u8));
            weight.extend(match r.n(4) {
                0 => [255, 0, 0, 0],
                1 => [100, 155, 0, 0],
                2 => [90, 60, 55, 50],
                _ => [r.n(256) as u8, r.n(256) as u8, r.n(3) as u8, r.n(3) as u8],
            });
        }

        // lightmaps with up to 4 styles
        let extents = [r.n(80) as i32, r.n(80) as i32];
        let size3 = ((extents[0] >> 4) + 1) * ((extents[1] >> 4) + 1) * 3;
        let mut lightmaps = Vec::new();
        let mut bytes = vec![index, weight, (0..size3 as usize * 4).map(|_| r.n(256) as u8).collect::<Vec<u8>>()];
        let offsets = (0..vertices).map(|_| r.n(size3 as u32 / 3) as i32 * 3).collect();
        if r.one_in(3) {
            for s in &mut surfaces {
                let mut l: Box<msurface_lightmapinfo_t> = Box::new(unsafe { zeroed() });
                l.extents = extents;
                l.samples = if r.one_in(5) { null_mut() } else { bytes[2].as_mut_ptr() };
                l.styles = std::array::from_fn(|_| if r.one_in(4) { 255 } else { r.n(256) as u8 });
                lightmaps.push(l);
                s.lightmapinfo = &mut **lightmaps.last_mut().unwrap();
            }
        }

        let lightstyles: Vec<u16> = (0..256).map(|_| r.n(600) as u16).collect();
        let fogtable: Vec<f32> = (0..1024).map(|i| (-(i as f32) / 300.0).exp()).collect();
        let mut pass: Box<texture_shaderpass_t> = Box::new(unsafe { zeroed() });
        let mut texture: Box<texture_t> = Box::new(unsafe { zeroed() });
        unsafe {
            if r.one_in(2) {
                for d in &mut texture.deforms[..1 + r.n(4) as usize] {
                    d.deform = std::mem::transmute::<u32, q3deform_e>(if r.one_in(6) { r.n(16) } else { [2, 3, 12, 13, 14, 15][r.n(6) as usize] });
                    d.parms = r.v(8.0);
                    d.wavefunc = r.wavefunc();
                    d.waveparms = r.waveparms();
                    if r.one_in(5) {
                        d.parms[0] = 0.0;
                    }
                }
            }
            pass.tcgen.tcgen = std::mem::transmute::<u32, q3tcgen_e>(r.n(5));
            pass.tcgen.parms = std::array::from_fn(|_| r.f(0.1));
            if r.one_in(3) {
                pass.tcmods[0].tcmod = q3tcmod_e::Q3TCMOD_TURBULENT;
                pass.tcmods[0].parms = std::array::from_fn(|_| r.f(2.0));
            }
            if r.one_in(2) {
                texture.materialshaderpass = &mut *pass;
            }
        }

        let elements16 = elements.iter().map(|&e| e as u16).collect();
        let settings = settings(r, &lightstyles, &fogtable);
        let mut s = Scene { lightstyles, fogtable, settings, rs: unsafe { zeroed() }, surfaces, floats, bytes, elements, elements16, offsets, lightmaps, texture, pass, vertices };
        s.fill_rsurface(r);
        s
    }

    fn fill_rsurface(&mut self, r: &mut Rng) {
        let rs = &mut self.rs;
        // the old batch must not matter
        unsafe { std::ptr::write_bytes(&mut rs.batch, 0x55, 1) };
        rs.batchmultidraw = true;
        let gpu = !r.one_in(4);
        let mut k = 0;
        let mut buffer = || {
            k += 1;
            if gpu { (fake_buffer(k), k as i32 * 16) } else { (null(), 0) }
        };
        let f = &mut self.floats;
        let m = &mut rs.model;
        for (i, b) in [&mut m.vertex3f, &mut m.svector3f, &mut m.tvector3f, &mut m.normal3f, &mut m.lightmapcolor4f, &mut m.texcoordtexture2f, &mut m.texcoordlightmap2f].into_iter().enumerate() {
            let (buffer, offset) = buffer();
            *b = Buf { data: f[i].as_mut_ptr(), buffer, offset };
        }
        for b in [&mut m.normal3f, &mut m.lightmapcolor4f, &mut m.texcoordtexture2f, &mut m.texcoordlightmap2f] {
            if r.one_in(6) {
                *b = Buf { data: null_mut(), buffer: null(), offset: 0 };
            }
        }
        if r.one_in(5) {
            m.svector3f.data = null_mut();
            m.tvector3f.data = null_mut();
        }
        for (i, b) in [&mut m.skeletalindex4ub, &mut m.skeletalweight4ub].into_iter().enumerate() {
            let (buffer, offset) = buffer();
            *b = Buf { data: self.bytes[i].as_mut_ptr(), buffer, offset };
        }
        if r.one_in(5) {
            m.skeletalindex4ub.data = null_mut();
            m.skeletalweight4ub.data = null_mut();
        }
        let (b, offset) = buffer();
        m.element3i = Buf { data: self.elements.as_mut_ptr(), buffer: b, offset };
        m.element3s_data = self.elements16.as_mut_ptr();
        (m.element3s_buffer, m.element3s_offset) = buffer();
        if r.one_in(3) {
            rs.entityskeletaltransform3x4 = f[7].as_mut_ptr();
            rs.entityskeletaltransform3x4buffer = fake_buffer(50);
            rs.entityskeletaltransform3x4offset = 77;
            rs.entityskeletaltransform3x4size = 88;
            rs.entityskeletalnumtransforms = f[7].len() as i32 / 12;
        }
        rs.modellightmapoffsets = self.offsets.as_ptr();
        rs.modelnumvertices = self.vertices as i32;
        rs.modelnumtriangles = self.elements.len() as i32 / 3;
        rs.modelsurfaces = self.surfaces.as_ptr();
        rs.shadertime = r.n(100000) as f64 * 0.0137;
        rs.matrix = r.matrix();
        rs.inversematrix = r.matrix();
        rs.inversematrixscale = 1.0;
        rs.localvieworigin = r.v(400.0);
        rs.texture = &mut *self.texture;
        rs.fogmasktabledistmultiplier = 2.0;
        rs.fogplane = [r.f(1.0), r.f(1.0), r.f(1.0), r.f(100.0)];
        rs.fogheightfade = r.f(0.02);
        rs.fogplaneviewdist = r.f(200.0);
        rs.userwavefunc_param = [r.f(2.0), 0.0, 1.0, r.f(2.0)];
    }

    fn list(&self, r: &mut Rng) -> Vec<*const msurface_t> {
        let all = r.one_in(3);
        let mut l: Vec<*const msurface_t> = self.surfaces.iter().filter(|_| all || r.one_in(2)).map(|s| s as *const _).collect();
        if l.is_empty() {
            l.push(&self.surfaces[r.n(self.surfaces.len() as u32) as usize]);
        }
        if r.one_in(8) {
            l.reverse();
        }
        l
    }
}

unsafe fn array(p: *const u8, bytes: usize) -> Vec<u32> {
    let last = |c: &[u8]| std::array::from_fn(|i| c.get(i).copied().unwrap_or(0));
    std::slice::from_raw_parts(p, bytes).chunks(4).map(|c| word(u32::from_le_bytes(last(c)))).collect()
}

/// all that RSurf_PrepareVerticesForBatch leaves behind
unsafe fn result(side: &Side, scene: &Scene, list: &[*const msurface_t]) -> Vec<(String, Vec<u32>)> {
    let rs = &*side.rsurface;
    let total = |f: fn(&msurface_t) -> i32| list.iter().map(|&s| f(&*s)).sum::<i32>() as usize;
    let (vertices, triangles) = (total(|s| s.num_vertices), total(|s| s.num_triangles));
    let mut out = vec![];
    let mut stats = vec![0i32; 1024];
    let n = (side.stats)(stats.as_mut_ptr());
    out.push(("stats".into(), stats[..n as usize].iter().map(|&x| x as u32).collect()));
    let mut buf = |name: &str, model: *const u8, p: *const u8, buffer: *const r_meshbuffer_t, offset: i32, bytes: usize| {
        let mut v = vec![p.is_null() as u32, (p == model) as u32, buffer as usize as u32, offset as u32];
        if !p.is_null() && p != model {
            v.extend(array(p, bytes));
        }
        out.push((name.into(), v));
    };
    let (m, b) = (&rs.model, &rs.batch);
    macro_rules! arrays { ($($f:ident $n:expr),*) => { $(buf(stringify!($f), m.$f.data as _, b.$f.data as _, b.$f.buffer, b.$f.offset, $n);)* } }
    arrays!(vertex3f vertices * 12, svector3f vertices * 12, tvector3f vertices * 12, normal3f vertices * 12, lightmapcolor4f vertices * 16,
        texcoordtexture2f vertices * 8, texcoordlightmap2f vertices * 8, skeletalindex4ub vertices * 4, skeletalweight4ub vertices * 4, element3i triangles * 12);
    buf("element3s", m.element3s_data as _, b.element3s_data as _, b.element3s_buffer, b.element3s_offset, triangles * 6);
    out.push((
        "fields".into(),
        vec![
            rs.batchgeneratedvertex as u32, rs.batchmultidraw as u32, rs.batchmultidrawnumsurfaces as u32, rs.batchmultidrawsurfacelist as usize as u32,
            rs.batchfirstvertex as u32, rs.batchnumvertices as u32, rs.batchfirsttriangle as u32, rs.batchnumtriangles as u32,
            b.skeletalnumtransforms.assume_init() as u32, rs.batchskeletaltransform3x4 as usize as u32, rs.batchskeletaltransform3x4buffer as usize as u32,
            rs.batchskeletaltransform3x4offset as u32, rs.batchskeletaltransform3x4size as u32,
        ],
    ));
    // everything else has to be as it was
    let bytes = |rs: *const RSurface, from: usize, to: usize| std::slice::from_raw_parts((rs as *const u8).add(from), to - from).iter().map(|&b| b as u32).collect::<Vec<_>>();
    let ent = std::mem::offset_of!(RSurface, ent_skinnum);
    assert!(bytes(rs, 0, 316) == bytes(&scene.rs, 0, 316) && bytes(rs, ent, size_of::<RSurface>() - 4) == bytes(&scene.rs, ent, size_of::<RSurface>() - 4), "changed something else");
    out
}

#[test]
fn batches_match() {
    let _l = lock();
    let mut r = Rng(11);
    unsafe { srand(1) };
    // each side fills its noise tables on first use, from the same random numbers
    let mut noise_ready = false;
    let mut seen = [0usize; 80];
    for round in 0..60000 {
        let scene = Scene::new(&mut r, 8, 6);
        let list = scene.list(&mut r);
        let mut need = r.n(1 << 11) as i32;
        if r.one_in(2) {
            need &= !(NEED_ALWAYSCOPY | NEED_NOGAPS);
        }
        if need & NEED_VECTOR != 0 {
            need |= NEED_NORMAL;
        }
        if !scene.rs.entityskeletaltransform3x4.is_null() || need & NEED_SKELETAL != 0 {
            // without any other array the C leaves the skeletal ones uninitialized, and animates a null vertex array
            need |= NEED_VERTEX;
        }
        let mut results = vec![];
        for side in sides() {
            unsafe {
                if !noise_ready {
                    srand(1);
                }
                (side.setup)(&scene.settings);
                (side.arena_reset)(false);
                std::ptr::copy_nonoverlapping(&scene.rs, side.rsurface, 1);
                (side.prepare)(need, list.len() as i32, list.as_ptr());
                results.push(result(&side, &scene, &list));
                assert!((side.arena_reset)(false), "wrote past an array, round {round}");
            }
        }
        noise_ready |= uses_noise(&scene);
        let (c, x) = (&results[0], &results[1]);
        for (c, x) in c.iter().zip(x) {
            assert_eq!(c, x, "round {round}, need {need:#x}, deforms {:?}, pass {:?}", scene.texture.deforms, scene.pass.tcgen);
        }
        for (n, s) in seen.iter_mut().zip(&stats_from_batches(&c[0].1)) {
            *n += (*s != 0) as usize;
        }
        std::hint::black_box((&scene.lightstyles, &scene.fogtable, &scene.lightmaps));
    }
    // every kind of batch came up: the groups of state::stat
    for group in (5..73).step_by(4) {
        assert!(seen[group] > 50, "group {group} only {}", seen[group]);
    }
}

fn uses_noise(s: &Scene) -> bool {
    s.settings.deform != 0 && s.texture.deforms.iter().take_while(|d| d.deform as u32 != 0).any(|d| d.deform as u32 == 14)
}

/// the statistics from r_stat_batch_batches on: the first one that a batch always counts
fn stats_from_batches(stats: &[u32]) -> Vec<u32> {
    let first = stats.iter().position(|&s| s != 0).expect("batch counted");
    stats[first..first + 73].to_vec()
}

#[test]
fn tcmods_match() {
    let _l = lock();
    let mut r = Rng(3);
    for i in 0..200000 {
        let mut s: Settings = settings(&mut r, &[0; 256], &[0.0; 1024]);
        s.time = 1.0;
        let mut t: q3shaderinfo_layer_tcmod_t = unsafe { zeroed() };
        let kind = r.n(10);
        t.tcmod = unsafe { std::mem::transmute::<u32, q3tcmod_e>(kind) };
        t.parms = std::array::from_fn(|_| r.f(8.0));
        if kind == 8 {
            t.parms[0] = (1 + r.n(6)) as f32;
            t.parms[1] = (1 + r.n(6)) as f32;
        }
        if r.one_in(10) {
            let k = r.n(6) as usize;
            t.parms[k] = r.odd();
        }
        if kind == 8 && (t.parms[0].abs() < 1.0 || !t.parms[0].is_finite()) {
            // the C divides by zero
            continue;
        }
        t.wavefunc = r.wavefunc();
        t.waveparms = r.waveparms();
        let mut rs: RSurface = unsafe { zeroed() };
        rs.shadertime = if r.one_in(3) { r.n(1 << 30) as f64 * 0.01 } else { r.f(100.0) as f64 };
        rs.userwavefunc_param = [r.f(2.0), 0.0, 1.0, r.f(2.0)];
        let start = r.matrix();
        let flags = if r.one_in(2) { 0x100 } else { 0 };
        let out = sides().map(|side| unsafe {
            if i < 20 || r.one_in(1000) {
                (side.setup)(&s);
            }
            std::ptr::copy_nonoverlapping(&rs, side.rsurface, 1);
            let mut m = start;
            (side.tcmod)(&mut m, &mut t, flags);
            bits(m.m.as_flattened())
        });
        assert_eq!(out[0], out[1], "{t:?} time {}", rs.shadertime);
    }
}

#[test]
fn tcmod_page_without_columns_does_not_crash() {
    let _l = lock();
    unsafe {
        let mut t: q3shaderinfo_layer_tcmod_t = zeroed();
        t.tcmod = q3tcmod_e::Q3TCMOD_PAGE;
        (sides()[1].tcmod)(&mut Matrix4x4 { m: [[1.0; 4]; 4] }, &mut t, 0);
    }
}

#[test]
fn fog_matches() {
    let _l = lock();
    let mut r = Rng(5);
    for _ in 0..3000 {
        let scene = Scene::new(&mut r, 1, 1);
        for side in sides() {
            unsafe {
                (side.setup)(&scene.settings);
                std::ptr::copy_nonoverlapping(&scene.rs, side.rsurface, 1);
            }
        }
        for _ in 0..50 {
            let mut v = r.v(600.0);
            if r.one_in(10) {
                v[r.n(3) as usize] = r.odd();
            }
            let [c, x] = sides().map(|s| unsafe { (s.fog)(v.as_ptr()) }.to_bits());
            assert_eq!(c, x, "{v:?}");
        }
    }
}

struct DecalScene {
    scene: Scene,
    model: Box<model_t>,
    visible: Vec<u8>,
    entities: [Box<entity_render_t>; 2],
}

fn decal_scene(r: &mut Rng) -> DecalScene {
    let mut scene = Scene::new(r, 6, 8);
    for v in &mut scene.floats[0] {
        *v = if v.is_finite() { *v * 0.2 } else { *v };
    }
    let mut model: Box<model_t> = unsafe { Box::<MaybeUninit<model_t>>::new_zeroed().assume_init().assume_init() };
    model.surfmesh.isanimated = r.one_in(3);
    model.render_bih.numleafs = r.n(2) as i32;
    model.data_surfaces = scene.surfaces.as_mut_ptr();
    model.submodelsurfaces_end = scene.surfaces.len() as i32;
    for s in &mut scene.surfaces {
        s.texture = if r.one_in(15) { null_mut() } else { &mut *scene.texture };
        (s.mins, s.maxs) = ([f32::MAX; 3], [f32::MIN; 3]);
        for v in s.num_firstvertex..s.num_firstvertex + s.num_vertices {
            for k in 0..3 {
                let x = scene.floats[0][v as usize * 3 + k];
                s.mins[k] = s.mins[k].min(x);
                s.maxs[k] = s.maxs[k].max(x);
            }
        }
    }
    if r.one_in(10) {
        scene.texture.currentmaterialflags = 1 << r.n(31);
    }
    if r.one_in(10) {
        scene.texture.surfaceflags = 32;
    }
    let mut matrix = Matrix4x4 { m: [[0.0; 4]; 4] };
    for k in 0..4 {
        matrix.m[k][k] = 1.0;
    }
    scene.rs.inversematrix = matrix;
    let mut entity = || {
        let mut e: Box<entity_render_t> = Box::new(unsafe { zeroed() });
        e.alpha = 1.0;
        e.allowdecals = 1;
        e.model = &mut *model;
        e
    };
    let entities = [entity(), entity()];
    let visible = scene.surfaces.iter().map(|_| r.n(2) as u8).collect();
    DecalScene { scene, model, visible, entities }
}

unsafe fn decal_state(e: &entity_render_t, drawn: usize) -> Vec<u32> {
    let d = &e.decalsystem;
    let mut v = vec![d.maxdecals as u32, d.numdecals as u32, d.element3s.is_null() as u32, d.lastupdatetime.to_bits() as u32];
    if !d.decals.is_null() {
        v.extend(array(d.decals as *const u8, d.numdecals as usize * size_of::<tridecal_t>()));
        v.extend(array(d.element3i as *const u8, d.maxdecals as usize * 12));
        v.extend(array(d.vertex3f as *const u8, drawn * 36));
        v.extend(array(d.texcoord2f as *const u8, drawn * 24));
        v.extend(array(d.color4f as *const u8, drawn * 48));
    }
    v
}

#[test]
fn decals_match() {
    let _l = lock();
    let mut r = Rng(17);
    let (mut spawned, mut drawn, mut faded, mut grown) = (0, 0, 0, 0);
    for round in 0..4000 {
        let mut d = decal_scene(&mut r);
        let triangles = d.scene.elements.len() / 3 - 1;
        let world = r.one_in(2);
        let mut sequence = 0;
        for step in 0..12 {
            // one or more splats, then a frame
            let mut splats = vec![];
            for _ in 0..r.n(4) {
                let n = r.n(triangles.min(255) as u32 + 1) as usize;
                let mut list = vec![];
                for _ in 0..n {
                    let s = r.n(d.scene.surfaces.len() as u32) as usize;
                    if d.scene.surfaces[s].num_triangles > 0 {
                        list.push((d.scene.surfaces[s].num_firsttriangle + r.n(d.scene.surfaces[s].num_triangles as u32) as i32, s as i32));
                    }
                }
                let count = if r.one_in(40) { 300 } else { list.len() as i32 };
                list.resize(300, (0, 0));
                splats.push((list.iter().map(|x| x.0).collect::<Vec<_>>(), list.iter().map(|x| x.1).collect::<Vec<_>>(), count, r.v(50.0), r.unit(), std::array::from_fn::<f32, 4, _>(|_| r.f(1.0).abs()), [0.1, 0.2, 0.6, 0.9f32], 10.0 + r.f(9.0) + r.n(40) as f32, sequence));
                sequence += 1;
            }
            let mut s = settings(&mut r, &d.scene.lightstyles, &d.scene.fogtable);
            s.debugdynamic = 0;
            s.time = 50.0 + step as f64 * 0.7;
            s.decalsequence = sequence + 1;
            s.decalsmax = 10;
            s.surfacevisible = d.visible.as_mut_ptr();
            let mut results = vec![];
            for (side, e) in sides().iter().zip(&mut d.entities) {
                unsafe {
                    s.worldentity = if world { &mut **e } else { null_mut() };
                    (side.setup)(&s);
                    std::ptr::copy_nonoverlapping(&d.scene.rs, side.rsurface, 1);
                    let max = e.decalsystem.maxdecals;
                    for (t, ts, count, origin, normal, color, tc, size, sequence) in &splats {
                        (side.set_bih)(*count, t.as_ptr(), ts.as_ptr());
                        (side.splat)(&mut **e, origin.as_ptr(), normal.as_ptr(), color.as_ptr(), tc.as_ptr(), *size, *sequence);
                    }
                    grown += (max > 0 && e.decalsystem.maxdecals > max) as usize;
                    let before = e.decalsystem.numdecals;
                    (side.fade)(&mut **e);
                    faded += (before - e.decalsystem.numdecals) as usize;
                    (side.draw)(&mut **e);
                    let n = (side.drawndecals)() as usize;
                    drawn += n;
                    spawned += before as usize;
                    results.push((n, decal_state(e, n)));
                }
            }
            assert!(results[0] == results[1], "round {round} step {step}, drawn {} {}, decals {} {}", results[0].0, results[1].0, results[0].1[1], results[1].1[1]);
        }
        for (side, e) in sides().iter().zip(&mut d.entities) {
            unsafe { (side.reset)(&mut e.decalsystem) };
        }
        black_box(&d.model);
    }
    assert!(spawned > 100000 && drawn > 50000 && faded > 5000 && grown > 500, "{spawned} {drawn} {faded} {grown}");
}

/// minimum time of both sides in ns per call, alternating
fn race(name: &str, mut f: impl FnMut(&Side)) {
    let mut best = [f64::MAX; 2];
    for _ in 0..200 {
        for (side, best) in sides().iter().zip(&mut best) {
            let t = Instant::now();
            for _ in 0..50 {
                f(side);
            }
            *best = best.min(t.elapsed().as_nanos() as f64 / 50.0);
        }
    }
    println!("{name:28} C {:8.1} ns  Rust {:8.1} ns  C/Rust {:.2}", best[0], best[1], best[0] / best[1]);
}

#[test]
#[ignore]
fn bench() {
    let _l = lock();
    let mut r = Rng(2);
    // 40 surfaces of up to 6 quads
    let mut scene = loop {
        let s = Scene::new(&mut r, 48, 6);
        if s.surfaces.len() >= 40 && s.rs.entityskeletaltransform3x4.is_null() && s.lightmaps.is_empty() && !s.rs.model.vertex3f.buffer.is_null() && !s.rs.model.normal3f.data.is_null() && !s.rs.model.svector3f.data.is_null() && !s.rs.model.skeletalindex4ub.data.is_null() && !s.rs.model.texcoordtexture2f.data.is_null() && s.floats.iter().flatten().all(|f| f.is_finite()) {
            break s;
        }
    };
    scene.settings.debugdynamic = 0;
    scene.settings.deform = 1;
    scene.texture.materialshaderpass = null_mut();
    scene.texture.deforms = unsafe { zeroed() };
    let every: Vec<*const msurface_t> = scene.surfaces.iter().map(|s| s as *const _).collect();
    let gaps: Vec<*const msurface_t> = every.iter().copied().step_by(2).collect();
    let base = NEED_VERTEX | NEED_NORMAL | NEED_VECTOR | NEED_TEXCOORD;
    let run = |name: &str, scene: &Scene, need: i32, list: &[*const msurface_t]| {
        for side in sides() {
            unsafe {
                (side.setup)(&scene.settings);
                *side.rsurface = scene.rs;
            }
        }
        race(name, |side| unsafe {
            (side.arena_reset)(true);
            (side.prepare)(need, list.len() as i32, list.as_ptr());
        });
    };
    run("static, 1 surface", &scene, base, &every[..1]);
    run("static, all", &scene, base, &every);
    scene.settings.multidraw = 1;
    scene.settings.mintriangles = 0;
    run("multidraw", &scene, base | NEED_ALLOWMULTIDRAW, &gaps);
    run("combined index", &scene, base, &gaps);
    run("copied, 1 surface", &scene, base | NEED_ALWAYSCOPY, &every[..1]);
    run("copied, neighbours", &scene, base | NEED_ALWAYSCOPY, &every);
    run("copied, gaps", &scene, base | NEED_ALWAYSCOPY, &gaps);
    scene.rs.entityskeletaltransform3x4 = scene.floats[7].as_mut_ptr();
    run("skeletal", &scene, base | NEED_ALWAYSCOPY, &every);
    scene.rs.entityskeletaltransform3x4 = null_mut();
    for (name, kind, func) in [("autosprite", 2, 0), ("autosprite2", 3, 0), ("bulge", 12, 0), ("wave sin", 13, 4), ("wave triangle", 13, 6), ("normal", 14, 0), ("move", 15, 4)] {
        let d = &mut scene.texture.deforms[0];
        d.deform = unsafe { std::mem::transmute::<u32, q3deform_e>(kind) };
        d.parms = [1.0, 2.0, 3.0];
        d.wavefunc = func;
        d.waveparms = [0.0, 4.0, 0.5, 0.7];
        run(name, &scene, base, &every);
    }
    scene.texture.deforms = unsafe { zeroed() };
    scene.texture.materialshaderpass = &mut *scene.pass;
    scene.pass.tcmods = unsafe { zeroed() };
    for (name, kind) in [("tcgen environment", 2), ("tcgen vector", 4)] {
        scene.pass.tcgen.tcgen = unsafe { std::mem::transmute::<u32, q3tcgen_e>(kind) };
        run(name, &scene, base, &every);
    }
    scene.pass.tcgen.tcgen = q3tcgen_e::Q3TCGEN_TEXTURE;
    scene.pass.tcmods[0].tcmod = q3tcmod_e::Q3TCMOD_TURBULENT;
    scene.pass.tcmods[0].parms = [0.0, 0.1, 0.2, 0.3, 0.0, 0.0];
    run("tcmod turb", &scene, base, &every);
    for (name, kind) in [("tcmod scroll", 4), ("tcmod rotate", 2), ("tcmod stretch", 5)] {
        let mut t: q3shaderinfo_layer_tcmod_t = unsafe { zeroed() };
        t.tcmod = unsafe { std::mem::transmute::<u32, q3tcmod_e>(kind) };
        t.parms = [0.3; 6];
        t.wavefunc = 4;
        t.waveparms = [1.0, 0.2, 0.0, 0.5];
        race(name, |side| unsafe {
            (side.tcmod)(black_box(&mut Matrix4x4 { m: [[1.0; 4]; 4] }), &mut t, 0);
        });
    }
    let p = [10.0f32, 20.0, 30.0];
    race("fog", |side| unsafe {
        black_box((side.fog)(black_box(p.as_ptr())));
    });
    // decals on a static model
    let mut d = loop {
        let d = decal_scene(&mut r);
        if d.scene.surfaces.len() == 6 && d.model.render_bih.numleafs == 0 && !d.model.surfmesh.isanimated && d.scene.texture.surfaceflags == 0 && d.scene.texture.currentmaterialflags == 0 && !d.scene.rs.model.normal3f.data.is_null() {
            break d;
        }
    };
    let mut s = settings(&mut r, &d.scene.lightstyles, &d.scene.fogtable);
    for fog in [false, true] {
        s.fogenabled = fog;
        s.decaltime = 1e9;
        for side in sides() {
            unsafe {
                (side.setup)(&s);
                *side.rsurface = d.scene.rs;
            }
        }
        let mut entities = std::mem::replace(&mut d.entities, [Box::new(unsafe { zeroed() }), Box::new(unsafe { zeroed() })]);
        let which = |side: &Side| (side.rsurface != &raw mut C_rsurf_rsurface) as usize;
        if !fog {
            race("splat", |side| unsafe {
                let e = &mut *entities[which(side)];
                e.decalsystem.numdecals = 0;
                (side.splat)(e, [0.0f32; 3].as_ptr(), [0.0f32, 0.0, 1.0].as_ptr(), [1.0f32; 4].as_ptr(), [0.0f32, 0.0, 1.0, 1.0].as_ptr(), 30.0, 1);
            });
        }
        println!("{} decals", entities[0].decalsystem.numdecals);
        race(if fog { "decal vertices, fog" } else { "decal vertices" }, |side| unsafe { (side.draw)(&mut *entities[which(side)]) });
        d.entities = entities;
    }
}
