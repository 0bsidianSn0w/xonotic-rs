// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Alias model loading: model_alias.c without XRS_RUST against the same file with it, which calls modload.rs, both
//! in the same fake engine. Files of every format are made up here, whole, broken and very broken; the models, all
//! memory behind them (sizes, order and pools too), console output and the calls to the rest of the engine are
//! compared, then tags and traces. NaNs only have to be NaN on both sides: which operand's sign and payload survives
//! depends on the operand order the compiler picks.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_void, CStr};
use std::mem::{offset_of, size_of, zeroed};
use std::ptr::{null, null_mut};
use xrs::sys::{frameblend_s, matrix4x4_s, model_s, skeleton_s, texture_s, trace_s};

#[repr(C)]
struct Config {
    skinfiles: c_int,
    extraskins: c_int,
    areaweighting: c_int,
    animsize: c_int,
    anim: *const u8,
}

#[repr(C)]
struct CBlock {
    p: *mut u8,
    size: usize,
    alignment: usize,
    pool: usize,
}

type TagMatrix = unsafe extern "C" fn(*const model_s, *const frameblend_s, *const skeleton_s, c_int, *mut matrix4x4_s) -> c_int;
type TagInfo = unsafe extern "C" fn(*const model_s, u32, *const frameblend_s, *const skeleton_s, c_int, *mut c_int, *mut *const c_char, *mut matrix4x4_s) -> c_int;
type TagIndex = unsafe extern "C" fn(*const model_s, u32, *const c_char) -> c_int;

extern "C" {
    static mut mlt_config: Config;
    static mut mlt_overruns: c_int;
    fn mlt_run(rust: c_int, format: c_int, model: *mut model_s, buffer: *mut u8, bufferend: *mut u8) -> c_int;
    fn mlt_log_take(n: *mut usize) -> *const u8;
    fn mlt_block(i: c_int, out: *mut CBlock) -> c_int;
    fn mlt_forget();
    fn mlt_release(p: *mut u8);
    fn mlt_developer(on: c_int);
    fn mlt_areaweighting(on: c_int);
    fn mlt_sprites(dedicated: c_int, compress: c_int);
    fn C_mlt_mipsprites(on: c_int);
    fn R_mlt_mipsprites(on: c_int);
    fn C_mlt_function(p: *const c_void) -> c_int;
    fn R_mlt_function(p: *const c_void) -> c_int;
    fn C_mlt_cvars(force_animated: c_int, supporttagscale: c_int);
    fn R_mlt_cvars(force_animated: c_int, supporttagscale: c_int);
    fn C_mlt_Mod_AliasInit();
    fn R_mlt_Mod_AliasInit();
    fn C_mlt_Mod_Alias_GetTagMatrix(m: *const model_s, f: *const frameblend_s, s: *const skeleton_s, i: c_int, o: *mut matrix4x4_s) -> c_int;
    fn R_mlt_Mod_Alias_GetTagMatrix(m: *const model_s, f: *const frameblend_s, s: *const skeleton_s, i: c_int, o: *mut matrix4x4_s) -> c_int;
    fn C_mlt_Mod_Alias_GetExtendedTagInfoForIndex(m: *const model_s, skin: u32, f: *const frameblend_s, s: *const skeleton_s, i: c_int, p: *mut c_int, n: *mut *const c_char, o: *mut matrix4x4_s) -> c_int;
    fn R_mlt_Mod_Alias_GetExtendedTagInfoForIndex(m: *const model_s, skin: u32, f: *const frameblend_s, s: *const skeleton_s, i: c_int, p: *mut c_int, n: *mut *const c_char, o: *mut matrix4x4_s) -> c_int;
    fn C_mlt_Mod_Alias_GetTagIndexForName(m: *const model_s, skin: u32, n: *const c_char) -> c_int;
    fn R_mlt_Mod_Alias_GetTagIndexForName(m: *const model_s, skin: u32, n: *const c_char) -> c_int;
    // of the reference library for anim_diff.rs, whose animation this uses
    fn xrs_test_anim_init();
    fn xrs_test_anim_debugbone(v: f32);
    fn xrs_test_anim_debugtranslatex(v: f32);
    fn xrs_test_anim_debugtranslatey(v: f32);
    fn xrs_test_anim_debugtranslatez(v: f32);
}

/// everything on the C side is global: one test at a time
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn start() -> std::sync::MutexGuard<'static, ()> {
    let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        xrs_test_anim_init();
        xrs_test_anim_debugbone(-1.0);
        xrs_test_anim_debugtranslatex(1.0);
        xrs_test_anim_debugtranslatey(1.0);
        xrs_test_anim_debugtranslatez(1.0);
        C_mlt_Mod_AliasInit();
        R_mlt_Mod_AliasInit();
        take_log();
    }
    guard
}

fn take_log() -> String {
    unsafe {
        let mut n = 0;
        let p = mlt_log_take(&mut n);
        if n == 0 {
            return String::new();
        }
        String::from_utf8_lossy(std::slice::from_raw_parts(p, n)).into_owned()
    }
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    /// 0..n
    fn n(&mut self, n: usize) -> usize {
        self.u() as usize % n
    }
    fn chance(&mut self, one_in: usize) -> bool {
        self.n(one_in) == 0
    }
    fn f(&mut self, scale: f32) -> f32 {
        match self.n(40) {
            0 => 0.0,
            1 => -0.0,
            _ => (self.u() as f32 / 1073741824.0 - 1.0) * scale,
        }
    }
    /// mostly a unit quaternion
    fn quat(&mut self) -> [f32; 4] {
        let q = [self.f(1.0), self.f(1.0), self.f(1.0), self.f(1.0)];
        let l = q.iter().map(|v| v * v).sum::<f32>().sqrt();
        if l == 0.0 || self.chance(20) { q } else { q.map(|v| v / l) }
    }
    /// a matrix, mostly rotation and scale
    fn matrix(&mut self) -> [f32; 12] {
        let [x, y, z, w] = self.quat();
        let s = if self.chance(3) { 1.0 + self.f(0.5) } else { 1.0 };
        let mut m = [
            1.0 - 2.0 * (y * y + z * z), 2.0 * (x * y - z * w), 2.0 * (x * z + y * w), 0.0,
            2.0 * (x * y + z * w), 1.0 - 2.0 * (x * x + z * z), 2.0 * (y * z - x * w), 0.0,
            2.0 * (x * z - y * w), 2.0 * (y * z + x * w), 1.0 - 2.0 * (x * x + y * y), 0.0,
        ];
        m.iter_mut().for_each(|v| *v *= s);
        for i in [3, 7, 11] {
            m[i] = self.f(20.0);
        }
        m
    }
}

/// a file being built
struct Out {
    b: Vec<u8>,
    big: bool,
}

impl Out {
    fn i(&mut self, v: i32) {
        self.b.extend(if self.big { v.to_be_bytes() } else { v.to_le_bytes() });
    }
    fn f(&mut self, v: f32) {
        self.i(v.to_bits() as i32)
    }
    fn fs(&mut self, v: &[f32]) {
        v.iter().for_each(|&v| self.f(v));
    }
    fn rnd(&mut self, r: &mut Rng, n: usize, scale: f32) {
        (0..n).for_each(|_| self.f(r.f(scale)));
    }
    fn s(&mut self, v: u16) {
        self.b.extend(v.to_le_bytes());
    }
    fn text(&mut self, s: &str, size: usize) {
        let mut t = s.as_bytes().to_vec();
        t.resize(size, 0);
        self.b.extend(t);
    }
    fn at(&self) -> i32 {
        self.b.len() as i32
    }
    /// sets a word reserved earlier
    fn set(&mut self, at: usize, v: i32) {
        self.b[at..at + 4].copy_from_slice(&if self.big { v.to_be_bytes() } else { v.to_le_bytes() });
    }
}

const MDL: c_int = 0;
const MD2: c_int = 1;
const MD3: c_int = 2;
const ZYM: c_int = 3;
const DPM: c_int = 4;
const PSK: c_int = 5;
const IQM: c_int = 6;
/// sprites of Quake and Half-Life
const SPR: c_int = 7;
const SP2: c_int = 8;

/// sizes of what a file contains
#[derive(Clone, Copy, Debug)]
struct Size {
    vertices: usize,
    triangles: usize,
    frames: usize,
    bones: usize,
    surfaces: usize,
}

fn size(r: &mut Rng) -> Size {
    let (vertices, bones) = (if r.chance(8) { 1600 } else { 60 }, if r.chance(4) { 90 } else { 12 });
    Size {
        vertices: 3 + r.n(vertices),
        triangles: 1 + r.n(80),
        frames: 1 + r.n(6),
        bones: 1 + r.n(bones),
        surfaces: 1 + r.n(3),
    }
}

/// `total` in `parts` parts: first and count of each
fn split(r: &mut Rng, total: usize, parts: usize) -> Vec<(usize, usize)> {
    let mut cuts: Vec<usize> = (0..parts - 1).map(|_| r.n(total + 1)).collect();
    cuts.extend([0, total]);
    cuts.sort();
    cuts.windows(2).map(|w| (w[0], w[1] - w[0])).collect()
}

fn name(r: &mut Rng, i: usize, max: usize) -> String {
    let mut s = ["bone", "Tag_Weapon", "idle", "textures/x.tga"][r.n(4)].to_string() + &i.to_string();
    if r.chance(8) {
        s += &"y".repeat(r.n(70));
    }
    s.truncate(max);
    s
}

fn parent(r: &mut Rng, i: usize) -> i32 {
    if i == 0 || r.chance(9) { -1 } else { r.n(i) as i32 }
}

fn iqm(r: &mut Rng, s: Size) -> Vec<u8> {
    let mut o = Out { b: Vec::new(), big: false };
    let v1 = r.chance(2);
    let frames = if r.chance(4) { 0 } else { s.frames };
    let bones = if frames == 0 && r.chance(3) { 0 } else { s.bones };
    let blended = bones > 0;
    o.text("INTERQUAKEMODEL", 16);
    o.i(if v1 { 1 } else { 2 });
    (0..26).for_each(|_| o.i(0));
    o.set(20, 1);
    let mut text = vec![0u8];
    let mut words = |r: &mut Rng, i: usize| {
        let at = text.len() as i32;
        text.extend(name(r, i, 99).bytes());
        text.push(0);
        at
    };
    // meshes
    o.set(36, s.surfaces as i32);
    let at = o.at();
    o.set(40, at);
    let (vs, ts) = (split(r, s.vertices, s.surfaces), split(r, s.triangles, s.surfaces));
    for i in 0..s.surfaces {
        let (a, b) = (words(r, i), words(r, i));
        [a, b, vs[i].0 as i32, vs[i].1 as i32, ts[i].0 as i32, ts[i].1 as i32].into_iter().for_each(|v| o.i(v));
    }
    // vertex arrays
    let mut arrays = vec![(0, 7, 3), (1, 7, 2)];
    if r.chance(2) {
        arrays.push((2, 7, 3));
    }
    if r.chance(2) {
        arrays.push((3, 7, 4));
    }
    if blended {
        arrays.extend([(4, 1, 4), (5, 1, 4)]);
    }
    if r.chance(3) {
        arrays.push((6, 7, 4));
    }
    if r.chance(3) {
        arrays.push((6, 1, 4));
    }
    if r.chance(3) {
        arrays.push((0x10, 7, 2));
        arrays.push((2, 4, 3));
    }
    let table = o.b.len();
    o.set(44, arrays.len() as i32);
    o.set(48, s.vertices as i32);
    o.set(52, table as i32);
    for (kind, format, size) in &arrays {
        [*kind, 0, *format, *size, 0].into_iter().for_each(|v| o.i(v));
    }
    for (i, (kind, format, size)) in arrays.iter().enumerate() {
        let at = o.at();
        o.set(table + i * 20 + 16, at);
        for _ in 0..s.vertices {
            match (kind, format) {
                (4, _) => (0..4).for_each(|_| o.b.push(r.n(bones) as u8)),
                (5, _) => {
                    let n = 1 + r.n(4);
                    // few different ones, so that some repeat
                    let w = [[255, 0, 0, 0], [128, 127, 0, 0], [100, 80, 75, 0], [100, 60, 50, 45]][n - 1];
                    o.b.extend(w);
                }
                (_, 1) => o.i(r.u() as i32 * 2 + 1),
                (0, _) => o.rnd(r, 3, 60.0),
                _ => o.rnd(r, *size as usize, 1.0),
            }
        }
    }
    let at = o.at();
    o.set(56, s.triangles as i32);
    o.set(60, at);
    (0..s.triangles * 3).for_each(|_| o.i(r.n(s.vertices) as i32));
    if r.chance(2) {
        let at = o.at();
        o.set(64, at);
        (0..s.triangles * 3).for_each(|_| o.i(-1));
    }
    let joint = |o: &mut Out, r: &mut Rng| {
        o.rnd(r, 3, 20.0);
        let q = r.quat();
        o.fs(&q[..if v1 { 3 } else { 4 }]);
        o.fs(&[1.0; 3]);
    };
    let at = o.at();
    o.set(68, bones as i32);
    o.set(72, at);
    for i in 0..bones {
        let n = words(r, i);
        o.i(n);
        o.i(parent(r, i));
        joint(&mut o, r);
    }
    let channels = if v1 { 9 } else { 10 };
    let mut perframe = 0;
    if frames > 0 {
        let at = o.at();
        o.set(76, bones as i32);
        o.set(80, at);
        for i in 0..bones {
            o.i(parent(r, i));
            let mask = r.u() & ((1 << channels) - 1);
            perframe += mask.count_ones() as usize;
            // bits past the channels are ignored
            o.i((mask | (r.u() << channels) * r.n(2) as u32) as i32);
            joint(&mut o, r);
            (0..channels).for_each(|c| o.f(r.f(if c < 3 { 0.001 } else { 0.00002 })));
        }
    }
    let anims = if frames > 0 { r.n(4) } else { 0 };
    let at = o.at();
    o.set(84, anims as i32);
    o.set(88, at);
    for i in 0..anims {
        let n = words(r, i);
        [n, r.n(frames) as i32, 1 + r.n(4) as i32].into_iter().for_each(|v| o.i(v));
        o.rnd(r, 1, 30.0);
        o.i(r.u() as i32);
    }
    let at = o.at();
    o.set(92, frames as i32);
    o.set(96, perframe as i32);
    o.set(100, at);
    (0..perframe * frames).for_each(|_| o.s(r.u() as u16));
    while o.b.len() % 4 != 0 {
        o.b.push(0);
    }
    if frames > 0 && r.chance(2) {
        let at = o.at();
        o.set(104, at);
        o.rnd(r, 8 * frames, 50.0);
    }
    let at = o.at();
    o.set(28, text.len() as i32);
    o.set(32, at);
    if r.chance(12) {
        // no names at all
        o.set(28, 0);
        for i in 0..s.surfaces {
            o.set(124 + i * 24, 0);
            o.set(128 + i * 24, 0);
        }
        let (joints, animsat) = (i32::from_le_bytes(o.b[72..76].try_into().unwrap()) as usize, i32::from_le_bytes(o.b[88..92].try_into().unwrap()) as usize);
        (0..bones).for_each(|i| o.set(joints + i * if v1 { 44 } else { 48 }, 0));
        (0..anims).for_each(|i| o.set(animsat + i * 20, 0));
    }
    o.b.extend(text);
    o.b
}

fn md3(r: &mut Rng, s: Size) -> Vec<u8> {
    let mut o = Out { b: Vec::new(), big: false };
    let tags = r.n(4);
    o.b.extend(b"IDP3");
    o.i(15);
    o.text("name", 64);
    [r.u() as i32, s.frames as i32, tags as i32, s.surfaces as i32, 0, 0, 0, 0, 0].into_iter().for_each(|v| o.i(v));
    let at = o.at();
    o.set(92, at);
    for i in 0..s.frames {
        o.rnd(r, 10, 50.0);
        let n = name(r, i, 16);
        o.text(&n, 16);
    }
    let at = o.at();
    o.set(96, at);
    for _ in 0..s.frames {
        for i in 0..tags {
            let n = name(r, i, 63);
            o.text(&n, 64);
            let m = r.matrix();
            o.fs(&[m[3], m[7], m[11], m[0], m[4], m[8], m[1], m[5], m[9], m[2], m[6], m[10]]);
        }
    }
    let at = o.at();
    o.set(100, at);
    let (vs, ts) = (split(r, s.vertices, s.surfaces), split(r, s.triangles, s.surfaces));
    for i in 0..s.surfaces {
        let base = o.b.len();
        let (vertices, mut triangles, shaders) = (vs[i].1, ts[i].1, r.n(3));
        if vertices == 0 {
            triangles = 0;
        }
        o.b.extend(b"IDP3");
        o.text(&format!("mesh{i}"), 64);
        [0, s.frames as i32, shaders as i32, vertices as i32, triangles as i32, 0, 0, 0, 0, 0].into_iter().for_each(|v| o.i(v));
        let here = |o: &mut Out, field: usize| {
            let at = o.b.len() - base;
            o.set(base + field, at as i32);
        };
        here(&mut o, 88);
        for _ in 0..triangles * 3 {
            // some are wrong
            let e = r.n(vertices) as i32 + r.chance(300) as i32 * 1000;
            o.i(e);
        }
        here(&mut o, 92);
        for k in 0..shaders {
            let n = name(r, k, 63);
            o.text(&n, 64);
            o.i(0);
        }
        here(&mut o, 96);
        o.rnd(r, vertices * 2, 1.0);
        here(&mut o, 100);
        let mut last = vec![0u16; vertices * 4];
        for f in 0..s.frames {
            if f == 0 || !r.chance(3) {
                last.iter_mut().for_each(|v| *v = r.u() as u16);
            }
            last.iter().for_each(|&v| o.s(v));
        }
        here(&mut o, 104);
    }
    let at = o.at();
    o.set(104, at);
    o.b
}

fn mdl(r: &mut Rng, s: Size) -> Vec<u8> {
    let mut o = Out { b: Vec::new(), big: false };
    let (skins, width, height) = (r.n(4), r.n(20), r.n(20));
    o.b.extend(b"IDPO");
    o.i(6);
    o.rnd(r, 3, 0.3);
    o.rnd(r, 7, 30.0);
    [skins, width, height, s.vertices, s.triangles, s.frames, r.n(2)].into_iter().for_each(|v| o.i(v as i32));
    o.i(r.u() as i32);
    o.f(1.0);
    for _ in 0..skins {
        let group = r.chance(2);
        o.i(group as i32);
        let n = if group { 1 + r.n(3) } else { 1 };
        if group {
            o.i(n as i32);
            (0..n).for_each(|_| o.f(r.f(0.5)));
        }
        (0..n * width * height).for_each(|_| o.b.push(r.u() as u8));
    }
    for _ in 0..s.vertices {
        o.i(if r.chance(2) { 0x20 } else { 0 });
        o.i(r.n(width + 1) as i32);
        o.i(r.n(height + 1) as i32);
    }
    for _ in 0..s.triangles {
        o.i(r.n(2) as i32);
        (0..3).for_each(|_| o.i(r.n(s.vertices) as i32 - r.chance(300) as i32 * 9999));
    }
    for i in 0..s.frames {
        let group = r.chance(3);
        o.i(group as i32);
        let n = if group { 1 + r.n(3) } else { 1 };
        if group {
            o.i(n as i32);
            o.i(0);
            o.i(-1);
            (0..n).for_each(|_| o.f(r.f(0.5)));
        }
        for _ in 0..n {
            o.i(0);
            o.i(-1);
            let n = name(r, i, 16);
            o.text(&n, 16);
            trivertices(&mut o, r, s.vertices);
        }
    }
    o.b
}

fn trivertices(o: &mut Out, r: &mut Rng, n: usize) {
    for _ in 0..n {
        let v = [r.u() as u8, r.u() as u8, r.u() as u8, r.n(162) as u8];
        o.b.extend(v);
    }
}

fn md2(r: &mut Rng, s: Size) -> Vec<u8> {
    let mut o = Out { b: Vec::new(), big: false };
    let (skins, st) = (r.n(4), 1 + r.n(s.vertices));
    let (width, height) = (1 + r.n(300), 1 + r.n(300));
    o.b.extend(b"IDP2");
    [8, width, height, 40 + 4 * s.vertices, skins, s.vertices, st, s.triangles, 1, s.frames].into_iter().for_each(|v| o.i(v as i32));
    (0..6).for_each(|_| o.i(0));
    let here = |o: &mut Out, field: usize| {
        let at = o.at();
        o.set(field, at);
    };
    here(&mut o, 44);
    for i in 0..skins {
        let n = name(r, i, 63);
        o.text(&n, 64);
    }
    here(&mut o, 48);
    for _ in 0..st {
        // some outside of the skin
        o.s((r.n(width + width / 50 + 1) as i32 - r.chance(40) as i32 * 400) as u16);
        o.s(r.n(height + height / 50 + 1) as u16);
    }
    here(&mut o, 52);
    for _ in 0..s.triangles {
        (0..3).for_each(|_| o.s(r.n(s.vertices + s.vertices / 40) as u16));
        (0..3).for_each(|_| o.s(r.n(st + st / 40) as u16));
    }
    here(&mut o, 60);
    o.i(0);
    here(&mut o, 56);
    for i in 0..s.frames {
        o.rnd(r, 3, 0.4);
        o.rnd(r, 3, 40.0);
        let n = name(r, i, 16);
        o.text(&n, 16);
        trivertices(&mut o, r, s.vertices);
    }
    here(&mut o, 64);
    o.b
}

fn spr(r: &mut Rng, s: Size) -> Vec<u8> {
    let mut o = Out { b: Vec::new(), big: false };
    let version = [1, 2, 32][r.n(3)];
    o.b.extend(b"IDSP");
    o.i(version);
    o.i(r.n(8) as i32);
    if version == 2 {
        o.i(r.n(4) as i32 + r.chance(30) as i32 * 9);
    }
    [30, 64, 64, s.frames as i32].into_iter().for_each(|v| o.i(v));
    o.f(0.0);
    o.i(r.n(2) as i32);
    if version == 2 {
        o.s(256 - r.chance(30) as u16);
        (0..768).for_each(|_| o.b.push(r.u() as u8));
    }
    for _ in 0..s.frames {
        let group = r.chance(3);
        o.i(group as i32);
        let n = if group { r.n(4) } else { 1 };
        if group {
            o.i(n as i32);
            (0..n.max(1)).for_each(|_| o.f(r.f(0.5).abs() + if r.chance(50) { 0.0 } else { 0.01 }));
            if n == 0 {
                // only looked at, not skipped
                o.b.truncate(o.b.len() - 4);
            }
        }
        for _ in 0..n {
            let (width, height) = if r.chance(9) { (0, 0) } else { (r.n(20), 1 + r.n(20)) };
            [r.n(99) as i32 - 50, r.n(99) as i32 - 20, width as i32, height as i32].into_iter().for_each(|v| o.i(v));
            (0..width * height * if version == 32 { 4 } else { 1 }).for_each(|_| o.b.push(r.u() as u8));
        }
    }
    // (an empty group at the end has no interval)
    o.i(0x3f80_0000);
    o.b
}

fn sp2(r: &mut Rng, s: Size) -> Vec<u8> {
    let mut o = Out { b: Vec::new(), big: false };
    o.b.extend(b"IDS2");
    o.i(2);
    o.i(s.frames as i32);
    for i in 0..s.frames {
        [r.n(99), r.n(99), r.n(99), r.n(99)].into_iter().for_each(|v| o.i(v as i32 - 9));
        let n = name(r, i, 64);
        o.text(&n, 64);
    }
    o.b
}

fn dpm(r: &mut Rng, s: Size) -> Vec<u8> {
    let mut o = Out { b: Vec::new(), big: true };
    o.text("DARKPLACESMODEL", 16);
    o.i(2);
    o.i(0);
    o.rnd(r, 8, 50.0);
    [s.bones, s.surfaces, s.frames, 0, 0, 0].into_iter().for_each(|v| o.i(v as i32));
    let here = |o: &mut Out, field: usize| {
        let at = o.at();
        o.set(field, at);
    };
    here(&mut o, 68);
    for i in 0..s.bones {
        let n = name(r, i, 31);
        o.text(&n, 32);
        o.i(parent(r, i));
        o.i(r.u() as i32);
    }
    here(&mut o, 72);
    let table = o.b.len();
    let (vs, ts) = (split(r, s.vertices, s.surfaces), split(r, s.triangles, s.surfaces));
    let triangles: Vec<usize> = (0..s.surfaces).map(|i| if vs[i].1 == 0 { 0 } else { ts[i].1 }).collect();
    for i in 0..s.surfaces {
        o.text(&format!("mesh{i}"), 32);
        [vs[i].1, triangles[i], 0, 0, 0, 0].into_iter().for_each(|v| o.i(v as i32));
    }
    here(&mut o, 76);
    let frames = o.b.len();
    for i in 0..s.frames {
        let n = name(r, i, 31);
        o.text(&n, 32);
        o.rnd(r, 8, 9.0);
        o.i(0);
    }
    for i in 0..s.frames {
        here(&mut o, frames + 68 * i + 64);
        for _ in 0..s.bones {
            let m = r.matrix();
            o.fs(&m);
        }
    }
    for i in 0..s.surfaces {
        here(&mut o, table + 56 * i + 40);
        for _ in 0..vs[i].1 {
            // files with many weights, and with weights that come in any order
            let n = [1, 1, 2, 3, 4, 6, 0][r.n(7)];
            o.i(n as i32);
            for _ in 0..n {
                let influence = [r.f(1.0), 1.0 / n as f32, 0.25][r.n(3)];
                o.rnd(r, 3, 20.0);
                o.f(influence);
                o.rnd(r, 3, 1.0);
                o.i(r.n(s.bones) as i32);
            }
        }
        here(&mut o, table + 56 * i + 44);
        o.rnd(r, vs[i].1 * 2, 1.0);
        here(&mut o, table + 56 * i + 48);
        for _ in 0..triangles[i] * 3 {
            let e = r.n(vs[i].1) as i32 + r.chance(300) as i32 * 1000;
            o.i(e);
        }
    }
    o.b
}

fn zym(r: &mut Rng, s: Size) -> Vec<u8> {
    let mut o = Out { b: Vec::new(), big: true };
    o.b.extend(b"ZYMOTICMODEL");
    o.i(1);
    o.i(0);
    o.rnd(r, 7, 50.0);
    let scenes = 1 + r.n(4);
    [s.vertices, s.triangles, s.surfaces, s.bones, scenes].into_iter().for_each(|v| o.i(v as i32));
    (0..18).for_each(|_| o.i(0));
    // a lump: `start` before and `end` after it is written
    let lump = |o: &mut Out, field: usize, start: i32| {
        let length = o.at() - start;
        o.set(field, start);
        o.set(field + 4, length);
        o.at()
    };
    let mut at = o.at();
    for i in 0..scenes {
        let n = name(r, i, 31);
        o.text(&n, 32);
        o.rnd(r, 7, 9.0);
        o.f(r.f(20.0).abs());
        o.i(r.n(2) as i32);
        let start = r.n(s.frames);
        o.i(start as i32);
        o.i(1 + r.n(s.frames - start) as i32);
    }
    at = lump(&mut o, 68, at);
    for _ in 0..s.frames * s.bones {
        let m = r.matrix();
        o.fs(&m);
    }
    at = lump(&mut o, 76, at);
    for i in 0..s.bones {
        let n = name(r, i, 31);
        o.text(&n, 32);
        o.i(r.u() as i32);
        o.i(parent(r, i));
    }
    at = lump(&mut o, 84, at);
    (0..s.vertices).for_each(|_| o.i(1));
    at = lump(&mut o, 92, at);
    for _ in 0..s.vertices {
        o.i(r.n(s.bones) as i32);
        o.rnd(r, 3, 20.0);
    }
    at = lump(&mut o, 100, at);
    o.rnd(r, s.vertices * 2, 1.0);
    at = lump(&mut o, 108, at);
    for (_, n) in split(r, s.triangles, s.surfaces) {
        o.i(n as i32);
        (0..n * 3).for_each(|_| o.i(r.n(s.vertices) as i32));
    }
    at = lump(&mut o, 116, at);
    for i in 0..s.surfaces {
        o.text(&format!("mesh{i}"), 32);
    }
    at = lump(&mut o, 124, at);
    lump(&mut o, 132, at);
    o.b
}

fn chunk(o: &mut Out, id: &str, r: &mut Rng, size: usize, count: usize) {
    o.text(id, 20);
    o.i([0x1e83b9, 0x1e9179, 0x2e, 7][if r.chance(9) { 3 } else { r.n(3) }]);
    o.i(size as i32);
    o.i(count as i32);
}

/// a model and its animations (or none)
fn psk(r: &mut Rng, s: Size) -> (Vec<u8>, Option<Vec<u8>>) {
    let mut o = Out { b: Vec::new(), big: false };
    let points = 1 + r.n(s.vertices);
    // an index that is mostly in range
    let wrong = |r: &mut Rng, n: usize| if r.chance(400) { n + r.n(9) } else { r.n(n) };
    chunk(&mut o, "ACTRHEAD", r, 0, 0);
    chunk(&mut o, "PNTS0000", r, 12, points);
    o.rnd(r, points * 3, 50.0);
    chunk(&mut o, "VTXW0000", r, 16, s.vertices);
    for _ in 0..s.vertices {
        o.s(wrong(r, points) as u16);
        o.s(r.u() as u16);
        o.rnd(r, 2, 1.0);
        o.i(0);
    }
    chunk(&mut o, "FACE0000", r, 12, s.triangles);
    for _ in 0..s.triangles {
        (0..3).for_each(|_| o.s(wrong(r, s.vertices) as u16));
        o.b.push(r.n(s.surfaces) as u8);
        o.b.push(0);
        o.i(1);
    }
    chunk(&mut o, "MATT0000", r, 88, s.surfaces);
    for i in 0..s.surfaces {
        o.text(&format!("mesh{i}"), 88);
    }
    let names: Vec<String> = (0..s.bones).map(|i| name(r, i, 63)).collect();
    let parents: Vec<i32> = (0..s.bones).map(|i| if i == 0 && r.chance(9) { -1 } else { r.n(i.max(1)) as i32 }).collect();
    let bones = |o: &mut Out, r: &mut Rng| {
        for (name, &parent) in names.iter().zip(&parents) {
            o.text(name, 64);
            [0, 0, parent].into_iter().for_each(|v| o.i(v));
            let q = r.quat();
            o.fs(&q);
            o.rnd(r, 3, 20.0);
            o.rnd(r, 4, 1.0);
        }
    };
    chunk(&mut o, "REFSKELT", r, 120, s.bones);
    bones(&mut o, r);
    let weights = 1 + r.n(points * 4);
    chunk(&mut o, "RAWWEIGHTS", r, 12, weights);
    for _ in 0..weights {
        o.f([r.f(1.0), 0.5, 1.0][r.n(3)]);
        o.i(wrong(r, points) as i32 - r.chance(300) as i32 * 9999);
        o.i(wrong(r, s.bones) as i32);
    }
    if r.chance(3) {
        return (o.b, None);
    }
    let mut a = Out { b: Vec::new(), big: false };
    chunk(&mut a, "ANIMHEAD", r, 0, 0);
    chunk(&mut a, "BONENAMES", r, 120, s.bones);
    bones(&mut a, r);
    let anims = r.n(3);
    chunk(&mut a, "ANIMINFO", r, 168, anims);
    let mut frames = 0;
    for i in 0..anims {
        let n = (i == 0) as usize + r.n(s.frames);
        frames += n;
        let text = name(r, i, 63);
        a.text(&text, 64);
        a.text("", 64);
        a.i(if r.chance(9) { 7 } else { s.bones as i32 });
        [0, 0, 0, 0, 0].into_iter().for_each(|v| a.i(v));
        a.rnd(r, 1, 30.0);
        [0, 0, n as i32].into_iter().for_each(|v| a.i(v));
    }
    let keys = frames * s.bones;
    chunk(&mut a, "ANIMKEYS", r, 32, keys);
    for _ in 0..keys {
        a.rnd(r, 3, 20.0);
        let q = r.quat();
        a.fs(&q);
        a.f(1.0);
    }
    (o.b, Some(a.b))
}

fn file(r: &mut Rng, format: c_int, s: Size) -> (Vec<u8>, Option<Vec<u8>>) {
    match format {
        MDL => (mdl(r, s), None),
        MD2 => (md2(r, s), None),
        MD3 => (md3(r, s), None),
        ZYM => (zym(r, s), None),
        DPM => (dpm(r, s), None),
        PSK => psk(r, s),
        IQM => (iqm(r, s), None),
        SPR => (spr(r, s), None),
        SP2 => (sp2(r, s), None),
        _ => unreachable!(),
    }
}

/// one block of memory of a model
struct Block {
    p: *mut u8,
    size: usize,
    alignment: usize,
    pool: usize,
}

/// a loaded model, with all memory that was not freed
struct Loaded {
    rust: bool,
    m: Box<model_s>,
    result: c_int,
    log: String,
    blocks: Vec<Block>,
}

impl Drop for Loaded {
    fn drop(&mut self) {
        self.blocks.iter().for_each(|b| unsafe { mlt_release(b.p) });
    }
}

/// what else can vary
#[derive(Clone, Copy, Debug)]
struct Options {
    skinfiles: c_int,
    extraskins: c_int,
    areaweighting: bool,
    force_animated: c_int,
    supporttagscale: bool,
    developer: bool,
    nolerp: bool,
    dedicated: bool,
    compress: c_int,
    mipsprites: bool,
    longname: bool,
}

fn options(r: &mut Rng) -> Options {
    Options {
        skinfiles: if r.chance(3) { 1 + r.n(3) as c_int } else { 0 },
        extraskins: r.n(3) as c_int,
        areaweighting: r.chance(2),
        force_animated: r.n(3) as c_int - 1,
        supporttagscale: r.chance(2),
        developer: r.chance(5),
        nolerp: r.chance(5),
        dedicated: r.chance(8),
        compress: r.n(4) as c_int,
        mipsprites: r.chance(2),
        longname: r.chance(8),
    }
}

fn load(rust: bool, format: c_int, file: &[u8], anim: Option<&[u8]>, o: Options) -> Loaded {
    unsafe {
        let mut m: Box<model_s> = Box::new(zeroed());
        let name: &[u8] = match (format, o.nolerp) {
            (SPR | SP2, true) => b"models/not!fullbright.spr",
            (_, true) => b"models/nolerp.mdl",
            _ if o.longname => b"models/a/name/that/is/too/long/for/scenes.mdl",
            _ => b"models/test.iqm",
        };
        m.name.iter_mut().zip(name).for_each(|(o, &b)| *o = b as c_char);
        mlt_config = Config {
            skinfiles: o.skinfiles,
            extraskins: o.extraskins,
            areaweighting: 0,
            animsize: anim.map_or(0, |a| a.len() as c_int),
            anim: anim.map_or(null(), |a| a.as_ptr()),
        };
        mlt_areaweighting(o.areaweighting as c_int);
        mlt_developer(o.developer as c_int);
        mlt_sprites(o.dedicated as c_int, o.compress);
        (if rust { R_mlt_mipsprites } else { C_mlt_mipsprites })(o.mipsprites as c_int);
        (if rust { R_mlt_cvars } else { C_mlt_cvars })(o.force_animated, o.supporttagscale as c_int);
        // zeros after the end, where the C sometimes reads; 16-aligned, as from the engine
        let mut buffer = vec![0u128; (file.len() + 65536) / 16 + 1];
        let p = buffer.as_mut_ptr() as *mut u8;
        std::ptr::copy_nonoverlapping(file.as_ptr(), p, file.len());
        let result = mlt_run(rust as c_int, format, &mut *m, p, p.add(file.len()));
        mlt_developer(0);
        let mut blocks = Vec::new();
        let mut b: CBlock = zeroed();
        while mlt_block(blocks.len() as c_int, &mut b) != 0 {
            blocks.push(Block { p: b.p, size: b.size, alignment: b.alignment, pool: b.pool });
        }
        mlt_forget();
        // 4: the C wrote outside of its memory
        let overran = std::mem::take(&mut *&raw mut mlt_overruns) != 0;
        assert!(!rust || !overran, "written past a block");
        Loaded { rust, m, result: if overran { 4 } else { result }, log: take_log(), blocks }
    }
}

impl Loaded {
    /// did Rust stop where the C leaves the file or its arrays?
    fn refused(&self) -> bool {
        self.log.contains("(data out of bounds)") || self.log.contains("missing vertex array data (blends)")
    }

    /// a pointer as block number and offset
    fn place(&self, p: usize) -> Option<(usize, usize)> {
        self.blocks.iter().enumerate().find(|(_, b)| (b.p as usize..=b.p as usize + b.size).contains(&p)).map(|(i, b)| (i, p - b.p as usize))
    }

    fn function(&self, p: usize) -> c_int {
        unsafe { (if self.rust { R_mlt_function } else { C_mlt_function })(p as *const c_void) }
    }
}

/// the same bytes, except that pointers lead to the same place and any NaN is as good as any other
fn compare_memory(c: &Loaded, r: &Loaded, cp: *const u8, rp: *const u8, size: usize) -> Result<(), usize> {
    let bytes = |p: *const u8| unsafe { std::slice::from_raw_parts(p, size) };
    let (cb, rb) = (bytes(cp), bytes(rp));
    if cb == rb && c.blocks.is_empty() {
        return Ok(());
    }
    let word = |b: &[u8], i: usize| u64::from_ne_bytes(b[i..i + 8].try_into().unwrap()) as usize;
    let half = |b: &[u8], i: usize| f32::from_ne_bytes(b[i..i + 4].try_into().unwrap());
    let mut i = 0;
    while i < size {
        if i + 8 <= size && cb[i..i + 8] == rb[i..i + 8] && c.place(word(cb, i)).is_none() {
            i += 8;
            continue;
        }
        if i + 8 <= size {
            let (cw, rw) = (word(cb, i), word(rb, i));
            let same = match (c.place(cw), r.place(rw)) {
                (Some(a), Some(b)) => a == b,
                (None, None) => c.function(cw) != 0 && c.function(cw) == r.function(rw),
                _ => false,
            };
            if same {
                i += 8;
                continue;
            }
        }
        if i + 4 <= size {
            if cb[i..i + 4] != rb[i..i + 4] && !(half(cb, i).is_nan() && half(rb, i).is_nan()) {
                return Err(i);
            }
            i += 4;
        } else {
            if cb[i] != rb[i] {
                return Err(i);
            }
            i += 1;
        }
    }
    Ok(())
}

fn compare(c: &mut Loaded, r: &mut Loaded, what: &str) {
    assert_eq!(c.log, r.log, "{what}: log");
    assert_eq!(c.result, r.result, "{what}: result");
    if c.result != 0 {
        return;
    }
    // a string constant on each side
    let text = |m: &model_s| unsafe { if m.modeldatatypestring.is_null() { c"" } else { CStr::from_ptr(m.modeldatatypestring) } };
    assert_eq!(text(&c.m), text(&r.m), "{what}");
    (c.m.modeldatatypestring, r.m.modeldatatypestring) = (null(), null());
    if let Err(at) = compare_memory(c, r, &*c.m as *const model_s as *const u8, &*r.m as *const model_s as *const u8, size_of::<model_s>()) {
        panic!("{what}: model_t differs at {at} (surfmesh at {})", offset_of!(model_s, surfmesh));
    }
    let list = |l: &Loaded| l.blocks.iter().map(|b| (b.size, b.alignment, b.pool)).collect::<Vec<_>>();
    assert_eq!(list(c), list(r), "{what}: memory blocks");
    for (i, (a, b)) in c.blocks.iter().zip(&r.blocks).enumerate() {
        if let Err(at) = compare_memory(c, r, a.p, b.p, a.size) {
            let v = |p: *const u8| unsafe { *(p.add(at & !3) as *const f32) };
            panic!("{what}: block {i} of {} bytes differs at {at}: {:?} {:?}\nvertices {} triangles {}", a.size, v(a.p), v(b.p), c.m.surfmesh.num_vertices, c.m.surfmesh.num_triangles);
        }
    }
}

/// whether everything a vertex refers to exists, or the C animates with memory from elsewhere
fn animates(l: &Loaded) -> bool {
    let (m, s) = (&l.m, &l.m.surfmesh);
    unsafe fn list<'a, T>(p: *const T, n: c_int) -> &'a [T] {
        if p.is_null() || n <= 0 { &[] } else { std::slice::from_raw_parts(p, n as usize) }
    }
    unsafe {
        list(s.data_morphmdlvertex, s.num_vertices * s.num_morphframes).iter().all(|v| v.lightnormalindex < 162)
            && list(s.blends, s.num_vertices).iter().all(|&b| (b as c_int) < m.num_bones + s.num_blends)
            && (s.blends.is_null() || m.num_bones == 0 || list(s.data_skeletalindex4ub, s.num_vertices * 4).iter().all(|&b| (b as c_int) < m.num_bones))
    }
}

/// does a frame have vertices that are not numbers?
fn nan_vertices(l: &Loaded) -> bool {
    let mut v = vec![0.0f32; l.m.surfmesh.num_vertices as usize * 3 + 4];
    let Some(animate) = l.m.AnimateVertices else { return false };
    (0..l.m.num_poses).any(|subframe| {
        let mut b = [frameblend_s { subframe: 0, lerp: 0.0 }; 8];
        b[0] = frameblend_s { subframe, lerp: 1.0 };
        unsafe { animate(&*l.m, b.as_ptr(), null(), v.as_mut_ptr(), null_mut(), null_mut(), null_mut()) };
        v.iter().any(|v| v.is_nan())
    })
}

/// does a PSK or PSA file end within the 32 bytes of a chunk header?
fn partial_chunk(file: &[u8]) -> bool {
    let known = ["PNTS0000", "VTXW0000", "FACE0000", "MATT0000", "REFSKELT", "RAWWEIGHTS", "BONENAMES", "ANIMINFO", "ANIMKEYS"];
    let mut at = 0;
    while at + 32 <= file.len() {
        let word = |i: usize| i32::from_le_bytes(file[at + i..at + i + 4].try_into().unwrap()) as i64;
        let id = file[at..at + 20].split(|&b| b == 0).next().unwrap();
        let size = if known.iter().any(|k| k.as_bytes() == id) { word(24) * word(28) } else { 0 };
        if size < 0 || size > file.len() as i64 {
            return false;
        }
        at += 32 + size as usize;
    }
    at < file.len()
}

fn blends(r: &mut Rng, poses: usize) -> [frameblend_s; 8] {
    let mut b = [frameblend_s { subframe: 0, lerp: 0.0 }; 8];
    let n = [0, 1, 1, 2, 3, 8][r.n(6)];
    for b in &mut b[..n] {
        *b = frameblend_s { subframe: r.n(poses.max(1)) as c_int, lerp: 0.01 + r.f(1.0).abs() };
    }
    b
}

fn same(a: &[f32], b: &[f32]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()))
}

fn compare_tags(r: &mut Rng, c: &Loaded, x: &Loaded, what: &str) {
    let m = &c.m;
    for _ in 0..12 {
        let b = blends(r, m.num_poses.max(1) as usize);
        let relative: Vec<matrix4x4_s> = (0..m.num_bones.max(1)).map(|_| {
            let v = r.matrix();
            let mut o: matrix4x4_s = unsafe { zeroed() };
            o.m = [[v[0], v[1], v[2], v[3]], [v[4], v[5], v[6], v[7]], [v[8], v[9], v[10], v[11]], [0.0, 0.0, 0.0, 1.0]];
            o
        }).collect();
        let skeletons = [c, x].map(|l| skeleton_s { model: &*l.m as *const model_s as *mut model_s, relativetransforms: relative.as_ptr() as *mut _ });
        let kind = if m.num_bones > 0 { r.n(3) } else { 1 };
        let count = if m.num_bones > 0 { m.num_bones } else { m.num_tags };
        let index = r.n(count as usize + 2) as c_int - r.chance(9) as c_int;
        let run = |l: &Loaded, skeleton: &skeleton_s, matrix: TagMatrix, info: TagInfo, byname: TagIndex, query: &CStr| unsafe {
            let empty = skeleton_s { model: null_mut(), relativetransforms: null_mut() };
            let s = match kind {
                0 => skeleton as *const _,
                1 => null(),
                _ => &empty as *const _,
            };
            let mut a: matrix4x4_s = zeroed();
            let mut out = vec![matrix(&*l.m, b.as_ptr(), s, index, &mut a)];
            let mut local: matrix4x4_s = zeroed();
            let (mut parent, mut name) = (77, c"".as_ptr());
            out.push(info(&*l.m, 0, b.as_ptr(), s, index, &mut parent, &mut name, &mut local));
            out.extend([parent, byname(&*l.m, 0, query.as_ptr())]);
            ((out, CStr::from_ptr(name).to_owned()), a.m, local.m)
        };
        let mut query = b"nothing\0".to_vec();
        if count > 0 && !r.chance(5) {
            let i = r.n(count as usize);
            let text = unsafe { if m.num_bones > 0 { CStr::from_ptr((*m.data_bones.add(i)).name.as_ptr()) } else { CStr::from_ptr((*m.data_tags.add(i)).name.as_ptr()) } };
            query = text.to_bytes_with_nul().to_vec();
            if r.chance(2) {
                query.make_ascii_uppercase();
            }
        }
        let query = CStr::from_bytes_with_nul(&query).unwrap();
        let a = run(c, &skeletons[0], C_mlt_Mod_Alias_GetTagMatrix, C_mlt_Mod_Alias_GetExtendedTagInfoForIndex, C_mlt_Mod_Alias_GetTagIndexForName, query);
        let b = run(x, &skeletons[1], R_mlt_Mod_Alias_GetTagMatrix, R_mlt_Mod_Alias_GetExtendedTagInfoForIndex, R_mlt_Mod_Alias_GetTagIndexForName, query);
        assert_eq!(a.0, b.0, "{what}: tags");
        assert!(same(a.1.as_flattened(), b.1.as_flattened()), "{what}: tag matrix\n{:?}\n{:?}", a.1, b.1);
        assert!(same(a.2.as_flattened(), b.2.as_flattened()), "{what}: tag local matrix\n{:?}\n{:?}", a.2, b.2);
    }
}

fn trace_words(l: &Loaded, t: &trace_s) -> [u64; size_of::<trace_s>() / 8] {
    let mut t = unsafe { std::ptr::read(t) };
    for p in [&mut t.hittexture, &mut t.starttexture] {
        if !p.is_null() {
            *p = (1 + (*p as usize - l.m.data_textures as usize) / size_of::<texture_s>()) as *const texture_s;
        }
    }
    // any NaN is as good as any other
    for v in [&mut t.fraction, &mut t.startdepth].into_iter().chain(&mut t.endpos).chain(&mut t.startdepthnormal) {
        if v.is_nan() {
            *v = f64::NAN;
        }
    }
    let plane = unsafe { &mut t.plane.__bindgen_anon_1 };
    for v in plane.normal.iter_mut().chain([&mut plane.dist]) {
        if v.is_nan() {
            *v = f32::NAN;
        }
    }
    unsafe { std::mem::transmute(t) }
}

/// returns the number of hits
fn compare_traces(r: &mut Rng, c: &Loaded, x: &Loaded, what: &str, count: usize) -> usize {
    let mut hits = 0;
    // (the C crashes without textures: quake models with no skins)
    if c.m.TraceLine.is_none() || c.m.data_textures.is_null() {
        return 0;
    }
    for _ in 0..count {
        let b = blends(r, c.m.num_poses.max(1) as usize);
        let extent = c.m.radius.clamp(1.0, 1e5);
        let point = |r: &mut Rng| [r.f(extent), r.f(extent), r.f(extent)];
        let (start, end) = (point(r), point(r));
        let (mins, maxs) = if r.chance(5) { ([1.0; 3], [1.0; 3]) } else { ([-r.f(3.0).abs() - 0.1; 3], [r.f(3.0).abs() + 0.1; 3]) };
        let frameblend = if r.chance(20) && c.m.num_bones == 0 && c.m.num_poses > 0 { null() } else { b.as_ptr() };
        let line = r.chance(2);
        let mut out = Vec::new();
        for l in [c, x] {
            unsafe {
                let mut t: trace_s = zeroed();
                let m = &*l.m as *const model_s as *mut model_s;
                if line {
                    (*m).TraceLine.unwrap()(m, frameblend, null(), &mut t, start.as_ptr(), end.as_ptr(), 1, 2, 4);
                } else {
                    (*m).TraceBox.unwrap()(m, frameblend, null(), &mut t, start.as_ptr(), mins.as_ptr(), maxs.as_ptr(), end.as_ptr(), 1, 2, 4);
                }
                hits += (t.fraction < 1.0) as usize;
                out.push((trace_words(l, &t), take_log()));
            }
        }
        assert_eq!(out[0], out[1], "{what}: trace, line {line} {start:?} {end:?} {mins:?} {maxs:?}");
    }
    hits / 2
}

const NAMES: [&str; 9] = ["mdl", "md2", "md3", "zym", "dpm", "psk", "iqm", "spr", "sp2"];

#[test]
fn valid_files() {
    let _guard = start();
    for format in 0..9 {
        let (mut hits, mut animated) = (0, 0);
        for seed in 0..300 {
            let r = &mut Rng(seed * 7919 + format as u64);
            let s = size(r);
            let (f, anim) = file(r, format, s);
            let o = options(r);
            let what = format!("{} {seed} {s:?} {o:?}", NAMES[format as usize]);
            let mut x = load(true, format, &f, anim.as_deref(), o);
            assert!(!x.refused(), "{what}: refused\n{}", x.log);
            let mut c = load(false, format, &f, anim.as_deref(), o);
            compare(&mut c, &mut x, &what);
            if c.result == 0 {
                compare_tags(r, &c, &x, &what);
                hits += compare_traces(r, &c, &x, &what, 6);
                animated += c.m.surfmesh.isanimated as usize;
            }
        }
        println!("{}: {animated} animated, {hits} traces hit", NAMES[format as usize]);
        assert!((hits > 50 || format >= SPR) && animated > 100);
    }
}

/// truncated files, and files with a few words changed
#[test]
fn broken_files() {
    let _guard = start();
    // all formats, even if one fails
    let good = [0, 1, 2, 3, 4, 5, 6, 7, 8].map(|format| std::panic::catch_unwind(|| broken_format(format)).is_ok());
    assert_eq!(good, [true; 9]);
}

fn broken_format(format: c_int) {
    let (mut refused, mut errors, mut loaded, mut skipped, mut crashed, mut nans) = (0, 0, 0, 0, 0, 0);
    for seed in 0..12000 {
        let r = &mut Rng(seed * 104729 + 13 * format as u64);
        let s = Size { vertices: 3 + r.n(12), triangles: 1 + r.n(9), frames: 1 + r.n(3), bones: 1 + r.n(5), surfaces: 1 + r.n(2) };
        let (mut f, mut anim) = file(r, format, s);
        let victim = match &mut anim {
            Some(a) if r.chance(2) => a,
            _ => &mut f,
        };
        let what = format!("broken {} {seed}", NAMES[format as usize]);
        if r.chance(5) {
            victim.truncate(r.n(victim.len()));
        } else {
            for _ in 0..1 + r.n(2) {
                let end = if r.chance(2) { victim.len().min(140) } else { victim.len() };
                let at = r.n(end - 4) & !3;
                let big = format == DPM || format == ZYM;
                let old: [u8; 4] = victim[at..at + 4].try_into().unwrap();
                let old = if big { i32::from_be_bytes(old) } else { i32::from_le_bytes(old) };
                let new = [0, 1, -1, i32::MAX, i32::MIN, r.n(300) as i32, old.wrapping_add(1), old.wrapping_sub(1), old.wrapping_mul(4), 0x7fc00000, 0x4b000000, 65535][r.n(12)];
                victim[at..at + 4].copy_from_slice(&if big { new.to_be_bytes() } else { new.to_le_bytes() });
            }
        }
        let o = options(r);
        // (at the end of a file the C reads chunk headers that are only half there)
        if format == PSK && (partial_chunk(&f) || anim.as_deref().is_some_and(partial_chunk)) {
            skipped += 1;
            continue;
        }
        let mut x = load(true, format, &f, anim.as_deref(), o);
        if x.refused() {
            refused += 1;
            continue;
        }
        if x.result == 0 && !animates(&x) {
            skipped += 1;
            continue;
        }
        let mut c = load(false, format, &f, anim.as_deref(), o);
        // (the C crashes or damages memory, or allocates for sizes that the Rust checks first or has no use for)
        if c.result >= 3 || (c.result == 2 && x.result != 2) {
            skipped += 1;
            crashed += (c.result >= 3) as usize;
            continue;
        }
        // (a negative number of triangles: the C first loads another shader, or writes before its triangles)
        if x.log.ends_with("corrupt renderlist (wrong size)") && c.log != x.log {
            skipped += 1;
            continue;
        }
        // (the frames are compared as bytes, and which NaN comes out of a sum is up to the compiler)
        if c.result == 0 && c.m.surfmesh.isanimated != x.m.surfmesh.isanimated && nan_vertices(&x) {
            skipped += 1;
            nans += 1;
            continue;
        }
        compare(&mut c, &mut x, &what);
        errors += (c.result != 0) as usize;
        loaded += (c.result == 0) as usize;
        if c.result == 0 {
            compare_traces(r, &c, &x, &what, 2);
        }
    }
    println!("{}: {refused} refused, {errors} errors, {loaded} loaded, {skipped} not comparable ({crashed} crash the C, {nans} NaN frames)", NAMES[format as usize]);
    assert!(refused > 300 && loaded > 1000 && skipped < 1500);
}

/// more vertices than 16-bit indices can have (then element3s is null)
#[test]
fn large_files() {
    let _guard = start();
    let r = &mut Rng(5);
    for format in [MD3, ZYM, DPM, IQM] {
        let s = Size { vertices: 66000, triangles: 30000, frames: 2, bones: 30, surfaces: if format == IQM || format == ZYM { 2 } else { 1 } };
        let (f, _) = file(r, format, s);
        let o = options(r);
        let mut x = load(true, format, &f, None, o);
        assert!(!x.refused() && x.m.surfmesh.data_element3s.is_null(), "{}", x.log);
        let mut c = load(false, format, &f, None, o);
        compare(&mut c, &mut x, NAMES[format as usize]);
    }
}

/// triangles in files without a single vertex: bad indices become 0, which doesn't exist either
#[test]
fn no_vertices() {
    let _guard = start();
    let r = &mut Rng(9);
    let s = Size { vertices: 9, triangles: 9, frames: 1, bones: 2, surfaces: 1 };
    for format in [MD3, IQM] {
        let (mut f, _) = file(r, format, s);
        let word = |f: &[u8], at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap()) as usize;
        if format == MD3 {
            let mesh = word(&f, 100);
            assert_eq!(word(&f, mesh + 80), 9);
            f[mesh + 80] = 0;
        } else {
            let (meshes, vertices) = (word(&f, 40), 48);
            assert_eq!((word(&f, 36), word(&f, vertices), word(&f, meshes + 12)), (1, 9, 9));
            (f[vertices], f[meshes + 12]) = (0, 0);
        }
        let x = load(true, format, &f, None, options(r));
        assert!(x.refused(), "{}: {}", NAMES[format as usize], x.log);
    }
}

/// what only the Rust can load, because the C crashes: must end, without writing outside of its memory
#[test]
fn hostile_files() {
    let _guard = start();
    for format in 0..9 {
        for seed in 0..20000 {
            let r = &mut Rng(seed * 31337 + format as u64);
            let s = Size { vertices: 3 + r.n(9), triangles: 1 + r.n(9), frames: 1 + r.n(3), bones: 1 + r.n(5), surfaces: 1 + r.n(2) };
            let (mut f, mut anim) = file(r, format, s);
            for v in [Some(&mut f), anim.as_mut()].into_iter().flatten() {
                for _ in 0..r.n(12) {
                    let at = r.n(v.len());
                    v[at] = [0, 255, 127, 128, r.u() as u8][r.n(5)];
                }
                if r.chance(9) {
                    v.truncate(r.n(v.len()));
                }
            }
            let x = load(true, format, &f, anim.as_deref(), options(r));
            if x.result == 0 && x.m.num_poses > 0 {
                let b = blends(r, 100000);
                unsafe {
                    let mut a: matrix4x4_s = zeroed();
                    R_mlt_Mod_Alias_GetTagMatrix(&*x.m, b.as_ptr(), null(), r.n(6) as c_int, &mut a);
                    R_mlt_Mod_Alias_GetTagIndexForName(&*x.m, 0, c"x".as_ptr());
                }
            }
        }
    }
}

/// `cargo test --release --features difftest --test modload_diff -- --ignored --nocapture bench`
#[test]
#[ignore]
fn bench() {
    let _guard = start();
    let time = |f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        f();
        t.elapsed().as_nanos() as f64 / 1000.0
    };
    let o = Options { skinfiles: 0, extraskins: 0, areaweighting: true, force_animated: 1, supporttagscale: true, developer: false, nolerp: false, dedicated: false, compress: 0, mipsprites: true, longname: false };
    for format in 0..9 {
        // about a player model
        let s = Size { vertices: 4000, triangles: 6000, frames: if format >= ZYM { 300 } else { 60 }, bones: 60, surfaces: 3 };
        let (f, anim) = file(&mut Rng(3), format, s);
        let mut best = [f64::MAX; 2];
        for _ in 0..12 {
            for rust in [false, true] {
                let t = time(&mut || drop(load(rust, format, &f, anim.as_deref(), o)));
                best[rust as usize] = best[rust as usize].min(t);
            }
        }
        println!("load {}: C {:.0} us, Rust {:.0} us, ratio {:.2}", NAMES[format as usize], best[0], best[1], best[0] / best[1]);
    }
    for format in [MD3, IQM] {
        let s = Size { vertices: 3000, triangles: 5000, frames: 50, bones: 60, surfaces: 3 };
        let (f, _) = file(&mut Rng(4), format, s);
        let models = [load(false, format, &f, None, o), load(true, format, &f, None, o)];
        let b = blends(&mut Rng(1), 1);
        let b = [frameblend_s { subframe: 20, lerp: 0.4 }, frameblend_s { subframe: 21, lerp: 0.6 }, b[7], b[7], b[7], b[7], b[7], b[7]];
        let mut best = [[f64::MAX; 2]; 4];
        for _ in 0..200 {
            for (i, l) in models.iter().enumerate() {
                let m = &*l.m as *const model_s as *mut model_s;
                let count = if l.m.num_bones > 0 { l.m.num_bones } else { l.m.num_tags };
                let e = l.m.radius * 0.5;
                let (start, end, mins, maxs) = ([-e, 3.0, 5.0f32], [e, -4.0, -5.0f32], [-2.0f32; 3], [2.0f32; 3]);
                unsafe {
                    let mut t: trace_s = zeroed();
                    let mut a: matrix4x4_s = zeroed();
                    let line = time(&mut || (*m).TraceLine.unwrap()(m, b.as_ptr(), null(), &mut t, start.as_ptr(), end.as_ptr(), 1, 0, 0));
                    let boxt = time(&mut || (*m).TraceBox.unwrap()(m, b.as_ptr(), null(), &mut t, start.as_ptr(), mins.as_ptr(), maxs.as_ptr(), end.as_ptr(), 1, 0, 0));
                    let f = if i == 0 { C_mlt_Mod_Alias_GetTagMatrix } else { R_mlt_Mod_Alias_GetTagMatrix };
                    let tags = time(&mut || (0..60).for_each(|j| assert_eq!(f(m, b.as_ptr(), null(), j % count, &mut a), 0)));
                    let g = if i == 0 { C_mlt_Mod_Alias_GetTagIndexForName } else { R_mlt_Mod_Alias_GetTagIndexForName };
                    let names = time(&mut || (0..60).for_each(|_| assert_eq!(g(m, 0, c"tag_weapon77x".as_ptr()), 0)));
                    for (k, t) in [line, boxt, tags, names].into_iter().enumerate() {
                        best[k][i] = best[k][i].min(t);
                    }
                }
            }
        }
        for (what, b) in ["traceline", "tracebox", "60 tag matrices", "60 tag names"].iter().zip(best) {
            println!("{what} {}: C {:.2} us, Rust {:.2} us, ratio {:.2}", NAMES[format as usize], b[0], b[1], b[0] / b[1]);
        }
    }
}
