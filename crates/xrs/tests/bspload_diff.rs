// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The loaders of Quake, Half-Life, BSP2, 2PSB, Quake 2 and OBJ maps (src/bspload/) against the C of model_brush.c:
//! both load the same file, then everything in the model and in memory, all messages, and the results of traces and
//! lookups are compared. The maps are made here; `installed` also looks things up in the trees of the installed Quake 3 maps, if there are any.
//! `damaged` and `runaway` run only the Rust, on files that make the C read or write out of bounds.
#![cfg(feature = "difftest")]

use std::collections::BTreeMap;
use std::ffi::{c_char, c_int};
use xrs as _; // links the Rust, and the C of its build script

/// bspl_settings_t of difftest/bspload.c
#[repr(C)]
#[derive(Clone, Debug)]
struct Settings {
    dedicated: c_int, areaweighting: c_int, maxlightmapsize: c_int, maxtexturesize: c_int, stainmaps: c_int, nosurftextures: c_int, orientation: c_int,
    lit: c_int,
    skins: c_int,
    external: c_int,
    traceoutofsolid: c_int, reporttexture: c_int,
    zerohull: f32, impactnudge: f32,
    dump: c_int,
}

/// the engine's defaults
const DEFAULTS: Settings = Settings {
    dedicated: 0, areaweighting: 1, maxlightmapsize: 512, maxtexturesize: 8192, stainmaps: 0, nosurftextures: 0, orientation: 1,
    lit: 0, skins: 1, external: 0, traceoutofsolid: 1, reporttexture: 1, zerohull: 3.0, impactnudge: 0.03125, dump: 1,
};

#[repr(C)]
struct Buffer { data: *mut c_char, len: usize, size: usize }
#[repr(C)]
struct Output { log: Buffer, dump: Buffer, seconds: f64 }

/// bspl_query_t: a line, a box, and what a trace is about
#[repr(C)]
#[derive(Clone, Debug)]
struct Query {
    model: c_int,
    start: [f32; 3], end: [f32; 3], mins: [f32; 3], maxs: [f32; 3],
    hit: c_int, skip: c_int, skipmaterial: c_int,
    radius: f32,
}

#[allow(improper_ctypes)]
extern "C" {
    fn C_bspload(format: c_int, file: *const u8, size: usize, settings: *const Settings, out: *mut Output) -> bool;
    fn R_bspload(format: c_int, file: *const u8, size: usize, settings: *const Settings, out: *mut Output) -> bool;
    fn C_bspload_query(q: *const Query, count: c_int, what: c_int, out: *mut Output);
    fn R_bspload_query(q: *const Query, count: c_int, what: c_int, out: *mut Output);
    fn C_bspload_q3tree(lumps: *const *const u8, sizes: *const usize, out: *mut Output) -> bool;
    fn R_bspload_q3tree(lumps: *const *const u8, sizes: *const usize, out: *mut Output) -> bool;
    fn C_bspload_free();
    fn R_bspload_free();
    fn C_bspload_buffers(out: *mut Output);
}

#[derive(Default)]
struct Result { ok: bool, log: String, dump: Vec<u8>, seconds: f64 }

fn collect(run: impl FnOnce(*mut Output) -> bool) -> Result {
    unsafe {
        let mut out: Output = std::mem::zeroed();
        let ok = run(&mut out);
        let bytes = |b: &Buffer| if b.len == 0 { vec![] } else { std::slice::from_raw_parts(b.data as *const u8, b.len).to_vec() };
        let result = Result { ok, log: String::from_utf8_lossy(&bytes(&out.log)).into_owned(), dump: bytes(&out.dump), seconds: out.seconds };
        C_bspload_buffers(&mut out);
        result
    }
}

/// one of the two, with the map that is loaded in it (the harness has one set of statics)
struct Side { rust: bool }
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
impl Side {
    fn load(&self, format: usize, file: &[u8], s: &Settings) -> Result {
        self.free();
        collect(|out| unsafe { (if self.rust { R_bspload } else { C_bspload })(format as c_int, file.as_ptr(), file.len(), s, out) })
    }
    fn query(&self, q: &[Query], what: c_int) -> Result {
        collect(|out| unsafe {
            (if self.rust { R_bspload_query } else { C_bspload_query })(q.as_ptr(), q.len() as c_int, what, out);
            true
        })
    }
    fn free(&self) {
        unsafe { if self.rust { R_bspload_free() } else { C_bspload_free() } }
    }
}
const C: Side = Side { rust: false };
const R: Side = Side { rust: true };

fn same(c: &Result, r: &Result, what: &str) {
    if c.log != r.log {
        let (a, b): (Vec<_>, Vec<_>) = (c.log.lines().collect(), r.log.lines().collect());
        let at = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i)).unwrap_or(0);
        panic!("{what}: messages differ in line {at}\nC:    {:?}\nRust: {:?}", a.get(at), b.get(at));
    }
    assert_eq!(c.ok, r.ok, "{what}");
    if c.dump != r.dump {
        let at = c.dump.iter().zip(&r.dump).position(|(a, b)| a != b).unwrap_or(c.dump.len().min(r.dump.len()));
        // the last tag before it
        let tag = c.dump[..at].windows(2).rposition(|w| w == b"\n@").unwrap_or(0);
        let name: String = c.dump[(tag + 2).min(c.dump.len())..].iter().take_while(|&&b| b != 0 && b < 128).map(|&b| b as char).collect();
        let part = |d: &[u8]| d[(at & !3).min(d.len())..].iter().take(32).copied().collect::<Vec<_>>();
        panic!("{what}: {name:.60} differs at byte {} (lengths {} {})\nC:    {:x?}\nRust: {:x?}", at as i64 - tag as i64 - 3 - name.len() as i64, c.dump.len(), r.dump.len(), part(&c.dump), part(&r.dump));
    }
}

/// loads a map with both and compares; the result of the C
fn compare(format: usize, file: &[u8], s: &Settings, what: &str) -> Result {
    let c = C.load(format, file, s);
    let r = R.load(format, file, s);
    same(&c, &r, &format!("{what} {s:?}"));
    c
}

/// `n` seeds, or more with BSPLOAD_TIMES=2 and up. BSPLOAD_SEED=5 runs only that one, BSPLOAD_SEED=all names each on
/// the way (for when one of them crashes).
fn seeds(n: u64) -> impl Iterator<Item = u64> {
    let times = std::env::var("BSPLOAD_TIMES").map_or(1, |t| t.parse().unwrap());
    let which = std::env::var("BSPLOAD_SEED").unwrap_or_default();
    let one: Option<u64> = which.parse().ok();
    let range = one.map_or(0..n * times, |i| i..i + 1);
    range.inspect(move |i| if which == "all" { eprintln!("seed {i}") })
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn n(&mut self, n: usize) -> usize {
        self.u() as usize % n
    }
    fn chance(&mut self, one_in: usize) -> bool {
        self.n(one_in) == 0
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * (self.u() as f32 / 2147483648.0)
    }
    fn vec(&mut self, r: f32) -> [f32; 3] {
        std::array::from_fn(|_| self.range(-r, r))
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.n(v.len())]
    }
}

// formats
const Q1: usize = 0; // (the numbers are places in the harness's list)
const HL: usize = 1;
const BSP2: usize = 2;
const RMQE: usize = 3;
const Q2: usize = 4;
const OBJ: usize = 5;

// lumps in the order of Quake, then those that only Quake 2 has
const ENTITIES: usize = 0;
const PLANES: usize = 1;
const TEXTURES: usize = 2;
const VERTEXES: usize = 3;
const VIS: usize = 4;
const NODES: usize = 5;
const TEXINFO: usize = 6;
const FACES: usize = 7;
const LIGHT: usize = 8;
const CLIPNODES: usize = 9;
const LEAFS: usize = 10;
const LEAFFACES: usize = 11;
const EDGES: usize = 12;
const SURFEDGES: usize = 13;
const MODELS: usize = 14;
const LEAFBRUSHES: usize = 15;
const BRUSHES: usize = 16;
const SIDES: usize = 17;
const LUMPS: usize = 21;
const ORDER_Q2: [usize; 19] = [0, 1, 3, 4, 5, 6, 7, 8, 10, 11, 15, 12, 13, 14, 16, 17, 18, 19, 20];

#[derive(Clone)]
struct Map { format: usize, version: i32, lumps: Vec<Vec<u8>> }

fn floats(v: &mut Vec<u8>, x: &[f32]) {
    x.iter().for_each(|x| v.extend(x.to_le_bytes()));
}
fn ints(v: &mut Vec<u8>, x: &[i32]) {
    x.iter().for_each(|x| v.extend(x.to_le_bytes()));
}
fn shorts(v: &mut Vec<u8>, x: &[i32]) {
    x.iter().for_each(|x| v.extend((*x as u16).to_le_bytes()));
}

impl Map {
    fn wide(&self) -> bool {
        matches!(self.format, BSP2 | RMQE)
    }
    fn size(&self, lump: usize) -> usize {
        let by = |narrow, rmqe, bsp2| match self.format { RMQE => rmqe, BSP2 => bsp2, _ => narrow };
        match lump {
            PLANES => 20,
            VERTEXES => 12,
            NODES if self.format == Q2 => 28,
            NODES => by(24, 32, 44),
            TEXINFO if self.format == Q2 => 76,
            TEXINFO => 40,
            FACES => by(20, 28, 28),
            CLIPNODES => by(8, 12, 12),
            LEAFS => by(28, 32, 44),
            LEAFFACES => by(2, 4, 4),
            EDGES => by(4, 8, 8),
            SURFEDGES | SIDES => 4,
            MODELS if self.format == Q2 => 48,
            MODELS => 64,
            LEAFBRUSHES => 2,
            BRUSHES => 12,
            _ => 1,
        }
    }
    fn count(&self, lump: usize) -> i32 {
        (self.lumps[lump].len() / self.size(lump)) as i32
    }
    /// numbers that are 16 bits in some formats
    fn put(&mut self, lump: usize, x: &[i32]) {
        if self.wide() { ints(&mut self.lumps[lump], x) } else { shorts(&mut self.lumps[lump], x) }
    }
    fn at(&self, lump: usize, record: usize, offset: usize) -> i32 {
        let o = record * self.size(lump) + offset;
        i32::from_le_bytes(self.lumps[lump][o..o + 4].try_into().unwrap())
    }
    fn set(&mut self, lump: usize, record: usize, offset: usize, value: i32) {
        let o = record * self.size(lump) + offset;
        self.lumps[lump][o..o + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn set16(&mut self, lump: usize, record: usize, offset: usize, value: i32) {
        let o = record * self.size(lump) + offset;
        self.lumps[lump][o..o + 2].copy_from_slice(&(value as u16).to_le_bytes());
    }
    /// a number that is 16 bits in the formats that aren't wide, and somewhere else
    fn setn(&mut self, lump: usize, record: usize, narrow: usize, wide: usize, value: i32) {
        if self.wide() { self.set(lump, record, wide, value) } else { self.set16(lump, record, narrow, value) }
    }
    fn file(&self, rng: &mut Rng) -> Vec<u8> {
        let order: Vec<usize> = if self.format == Q2 { ORDER_Q2.to_vec() } else { (0..15).collect() };
        let mut f = vec![];
        if self.format == Q2 {
            f.extend(b"IBSP");
        }
        f.extend(self.version.to_le_bytes());
        let table = f.len();
        f.resize(table + order.len() * 8, 0);
        // (in another order than the table)
        let first = rng.n(order.len());
        for i in 0..order.len() {
            let i = (i + first) % order.len();
            let lump = &self.lumps[order[i]];
            f.resize(f.len().next_multiple_of(4), 0);
            let o = f.len() as i32;
            f[table + i * 8..table + i * 8 + 4].copy_from_slice(&o.to_le_bytes());
            f[table + i * 8 + 4..table + i * 8 + 8].copy_from_slice(&(lump.len() as i32).to_le_bytes());
            f.extend(lump);
        }
        f
    }
}

struct Size { depth: usize, facesper: usize, brushes: usize, models: usize }

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn unit(a: [f32; 3]) -> [f32; 3] {
    a.map(|x| x / dot(a, a).sqrt())
}

const NAMES: [&str; 24] = [
    "+0lamp", "+1lamp", "+2Lamp", "+alamp", "+blamp", "+0gap", "+2gap", "+zbad", "+0one", "+aalt", "*water1", "*lava", "*slime0", "*teleport", "sky1", "SKY2", "{fence", "shader1",
    "wall", "alphawall", "Wall_Of_16chars_", "", "caulk", "*glassmirror",
];

fn textures(rng: &mut Rng, m: &mut Map) -> usize {
    let n = rng.pick(&[0, 1, 5, 12, 30]);
    let mut data = vec![];
    let mut offsets = vec![];
    for _ in 0..n {
        if rng.chance(8) {
            offsets.push(-1);
            continue;
        }
        offsets.push((4 + n * 4 + data.len()) as i32);
        let mut name = [0u8; 16];
        let text = rng.pick(&NAMES).as_bytes();
        name[..text.len()].copy_from_slice(text);
        if text.len() < 14 && rng.chance(4) {
            name[text.len() + 1..].fill(77); // garbage after the end
        }
        let (w, h) = if text.eq_ignore_ascii_case(b"sky1") { (64, 32) } else { (rng.pick(&[16, 32, 64, 24]), rng.pick(&[16, 32, 64])) };
        data.extend(name);
        ints(&mut data, &[w, h]);
        if rng.chance(4) {
            ints(&mut data, &[0; 4]);
            continue;
        }
        let s = w * h;
        ints(&mut data, &[40, 40 + s, 40 + s + s / 4, 40 + s + s / 4 + s / 16]);
        data.extend((0..s).map(|i| (i * 11 ^ i >> 6) as u8 & if rng.0 & 1 << 40 != 0 { 255 } else { 1 }));
    }
    ints(&mut m.lumps[TEXTURES], &[n as i32]);
    ints(&mut m.lumps[TEXTURES], &offsets);
    m.lumps[TEXTURES].extend(data);
    n
}

/// a polygon around a point on a plane
fn face(rng: &mut Rng, m: &mut Map, plane: i32, normal: [f32; 3], center: [f32; 3], textures: usize) {
    let a = unit(cross(normal, if normal[0].abs() > 0.8 { [0.0, 1.0, 0.0] } else { [1.0, 0.0, 0.0] }));
    let b = cross(normal, a);
    let n = rng.pick(&[3, 4, 4, 4, 5, 8]);
    let radius = rng.range(4.0, 90.0);
    let flip = rng.chance(2);
    let first = m.count(VERTEXES);
    let firstedge = m.count(SURFEDGES);
    for i in 0..n {
        let angle = i as f32 / n as f32 * std::f32::consts::TAU * if flip { -1.0 } else { 1.0 };
        let (s, c) = angle.sin_cos();
        let v: [f32; 3] = std::array::from_fn(|k| (center[k] + (a[k] * c + b[k] * s) * radius).round());
        floats(&mut m.lumps[VERTEXES], &v);
        let (v0, v1) = (first + i, first + (i + 1) % n);
        let edge = m.count(EDGES);
        let backwards = rng.chance(3);
        m.put(EDGES, &if backwards { [v1, v0] } else { [v0, v1] });
        ints(&mut m.lumps[SURFEDGES], &[if backwards { -edge } else { edge }]);
    }
    // where its texture is
    let texinfo = if m.count(TEXINFO) > 0 && rng.chance(3) { rng.n(m.count(TEXINFO) as usize) as i32 } else {
        for v in [a, b] {
            let scale = rng.pick(&[1.0, 0.5, 0.25, 1.3]);
            let offset = rng.range(-500.0, 500.0);
            floats(&mut m.lumps[TEXINFO], &[v[0] * scale, v[1] * scale, v[2] * scale, offset]);
        }
        if m.format == Q2 {
            let count = m.count(TEXINFO) + 1;
            let flags = rng.pick(&[0, 0, 0, 1, 4, 8, 0x10, 0x20 | 8, 0x40, 0x80, 0x200, 0x0200_0000]);
            ints(&mut m.lumps[TEXINFO], &[flags, rng.pick(&[0, 0, 300])]);
            let mut name = [0u8; 32];
            let text = format!("e1u1/tex{}{}", rng.n(12), rng.pick(&["", "_long_name_that_fills_it_all_up"]));
            name[..text.len().min(32)].copy_from_slice(&text.as_bytes()[..text.len().min(32)]);
            m.lumps[TEXINFO].extend(name);
            // the next one of an animation: often none, itself, one before or after
            let next = if rng.chance(3) { rng.n(count as usize) as i32 } else { rng.pick(&[0, 0, 0, -1]) };
            ints(&mut m.lumps[TEXINFO], &[next]);
        } else {
            let texture = if rng.chance(12) || textures == 0 { rng.pick(&[-1, 9999, 0]) } else { rng.n(textures) as i32 };
            ints(&mut m.lumps[TEXINFO], &[texture, rng.pick(&[0, 0, 0, 1])]);
        }
        m.count(TEXINFO) - 1
    };
    let mut styles = [255u8; 4];
    for s in styles.iter_mut().take(rng.pick(&[1, 1, 1, 2, 3, 4, 0])) {
        *s = rng.pick(&[0, 0, 1, 2, 11, 32, 254]);
    }
    // (faces are less than 20x20 samples here)
    let ratio = if matches!(m.format, HL | Q2) { 1 } else { 3 };
    let room = m.lumps[LIGHT].len() as i32 - 4 * 20 * 20 * 3 / ratio;
    let light = if room < 1 || rng.chance(4) { -1 } else { rng.n(room as usize) as i32 };
    let side = rng.n(2) as i32;
    if m.wide() {
        ints(&mut m.lumps[FACES], &[plane, side, firstedge, n, texinfo]);
    } else {
        shorts(&mut m.lumps[FACES], &[plane, side]);
        ints(&mut m.lumps[FACES], &[firstedge]);
        shorts(&mut m.lumps[FACES], &[n, texinfo]);
    }
    m.lumps[FACES].extend(styles);
    ints(&mut m.lumps[FACES], &[light]);
}

/// a plane through (about) the middle of a box; its number, normal, distance and axis
fn plane(rng: &mut Rng, m: &mut Map, mins: [f32; 3], maxs: [f32; 3]) -> (i32, [f32; 3], f32, usize) {
    let axis = rng.n(3);
    let mid = ((mins[axis] + maxs[axis]) / 2.0 + rng.range(-0.3, 0.3) * (maxs[axis] - mins[axis])).round();
    let mut normal = [0.0; 3];
    normal[axis] = 1.0;
    let mut dist = mid;
    let slanted = rng.chance(3);
    if slanted {
        normal = unit(std::array::from_fn(|i| normal[i] + rng.range(-0.5, 0.5)));
        if rng.chance(3) {
            normal = normal.map(|x| -x);
        }
        dist = (0..3).map(|i| normal[i] * if i == axis { mid } else { (mins[i] + maxs[i]) / 2.0 }).sum();
    }
    floats(&mut m.lumps[PLANES], &[normal[0], normal[1], normal[2], dist]);
    ints(&mut m.lumps[PLANES], &[if slanted { 3 + axis as i32 } else { axis as i32 }]);
    (m.count(PLANES) - 1, normal, dist, axis)
}

struct Scene { size: Size, textures: usize, clusters: i32, rows: Vec<i32> }

/// the drawing nodes under a box, with faces on their planes (at least one node for a root, as the C needs). Returns the number of a node or leaf.
fn grow(rng: &mut Rng, m: &mut Map, scene: &Scene, depth: usize, root: bool, mins: [f32; 3], maxs: [f32; 3]) -> i32 {
    let bounds: Vec<i32> = mins.iter().chain(&maxs).map(|&x| x as i32).collect();
    if depth == 0 || (!root && depth + 1 < scene.size.depth && rng.chance(9)) {
        let leaf = m.count(LEAFS);
        let n = m.count(FACES).min(rng.n(5) as i32);
        let first = m.count(LEAFFACES);
        for _ in 0..n {
            let f = rng.n(m.count(FACES) as usize) as i32;
            m.put(LEAFFACES, &[f]);
        }
        if m.format == Q2 {
            let contents = rng.pick(&[0, 0, 0, 1, 1, 0x20, 0x8, 0x10]);
            ints(&mut m.lumps[LEAFS], &[contents]);
            let cluster = if contents == 1 { -1 } else { rng.n(scene.clusters as usize + 1) as i32 - 1 };
            shorts(&mut m.lumps[LEAFS], &[cluster, rng.n(3) as i32]);
            shorts(&mut m.lumps[LEAFS], &bounds);
            let nb = m.count(BRUSHES).min(rng.n(4) as i32);
            let fb = m.count(LEAFBRUSHES);
            for _ in 0..nb {
                let b = rng.n(m.count(BRUSHES) as usize) as i32;
                shorts(&mut m.lumps[LEAFBRUSHES], &[b]);
            }
            shorts(&mut m.lumps[LEAFS], &[first, n, fb, nb]);
        } else {
            let contents = rng.pick(&[-1, -1, -1, -1, -2, -2, -3, -4, -5, -6, -9]);
            let row = if scene.rows.is_empty() || rng.chance(8) { -1 } else { rng.pick(&scene.rows) };
            ints(&mut m.lumps[LEAFS], &[contents, row]);
            if m.format == BSP2 { floats(&mut m.lumps[LEAFS], &bounds.iter().map(|&b| b as f32 + 0.25).collect::<Vec<_>>()) } else { shorts(&mut m.lumps[LEAFS], &bounds) }
            m.put(LEAFS, &[first, n]);
            m.lumps[LEAFS].extend([rng.u() as u8, 0, 200, rng.u() as u8]);
        }
        return -1 - leaf;
    }
    let (p, normal, dist, axis) = plane(rng, m, mins, maxs);
    let node = m.count(NODES);
    let size = m.size(NODES);
    m.lumps[NODES].resize((node as usize + 1) * size, 0);
    let firstface = m.count(FACES);
    for _ in 0..rng.n(scene.size.facesper + 1) {
        let c: [f32; 3] = std::array::from_fn(|i| rng.range(mins[i], maxs[i]));
        let off = dot(c, normal) - dist;
        face(rng, m, p, normal, std::array::from_fn(|i| c[i] - normal[i] * off), scene.textures);
    }
    let numfaces = m.count(FACES) - firstface;
    let (mut front, mut back) = (mins, maxs);
    let mid = ((mins[axis] + maxs[axis]) / 2.0).round();
    front[axis] = mid;
    back[axis] = mid;
    // the solid leaf 0 is on one side of many nodes in real maps
    let solid = rng.n(6);
    let a = if solid == 0 { -1 } else { grow(rng, m, scene, depth - 1, false, front, maxs) };
    let b = if solid == 1 { -1 } else { grow(rng, m, scene, depth - 1, false, mins, back) };
    let mut r = vec![];
    ints(&mut r, &[p]);
    if m.wide() || m.format == Q2 { ints(&mut r, &[a, b]) } else { shorts(&mut r, &[a, b]) }
    if m.format == BSP2 { floats(&mut r, &bounds.iter().map(|&b| b as f32 - 0.5).collect::<Vec<_>>()) } else { shorts(&mut r, &bounds) }
    if m.wide() { ints(&mut r, &[firstface, numfaces]) } else { shorts(&mut r, &[firstface, numfaces]) }
    m.lumps[NODES][node as usize * size..][..size].copy_from_slice(&r);
    node
}

/// the same for a clipping hull; returns the number of a clipnode, or contents
fn hull(rng: &mut Rng, m: &mut Map, depth: usize, mins: [f32; 3], maxs: [f32; 3]) -> i32 {
    if depth == 0 || rng.chance(9) {
        return rng.pick(&[-1, -1, -1, -2, -2, -3, -5, -6]);
    }
    let (p, _, _, axis) = plane(rng, m, mins, maxs);
    let node = m.count(CLIPNODES);
    let size = m.size(CLIPNODES);
    m.lumps[CLIPNODES].resize((node as usize + 1) * size, 0);
    let (mut front, mut back) = (mins, maxs);
    let mid = ((mins[axis] + maxs[axis]) / 2.0).round();
    front[axis] = mid;
    back[axis] = mid;
    let a = hull(rng, m, depth - 1, front, maxs);
    let b = hull(rng, m, depth - 1, mins, back);
    m.set(CLIPNODES, node as usize, 0, p);
    if m.wide() {
        m.set(CLIPNODES, node as usize, 4, a);
        m.set(CLIPNODES, node as usize, 8, b);
    } else {
        m.set16(CLIPNODES, node as usize, 4, a);
        m.set16(CLIPNODES, node as usize, 6, b);
    }
    node
}

/// a compressed row of a visibility table
fn row(rng: &mut Rng, bytes: usize) -> Vec<u8> {
    let mut v = vec![];
    let mut i = 0;
    while i < bytes {
        if rng.chance(2) {
            let n = (1 + rng.n(12)).min(bytes - i);
            v.extend([0, n as u8]);
            i += n;
        } else {
            v.push(rng.u() as u8 | 1);
            i += 1;
        }
    }
    v
}

const LIMIT: f32 = 1024.0;

fn make(rng: &mut Rng, format: usize, size: Size) -> Map {
    let mut m = Map { format, version: if format == Q2 { 38 } else { [29, 30, 0x32505342, 0x42535032][format] }, lumps: vec![vec![]; LUMPS] };
    let wads = if format == HL { "\"wad\" \"\\quake\\id1\\gfx.wad;c:/half-life/valve/xeno.wad;;last.wad\"\n\"_wad \" \"second.wad\"\n" } else { "" };
    if !rng.chance(8) {
        m.lumps[ENTITIES].extend(format!("{{\n\"classname\" \"worldspawn\"\n{wads}\"message\" \"test\"\n}}\n").bytes());
    }
    m.lumps[LIGHT] = (0..rng.pick(&[0, 6000, 20000])).map(|i: u32| (i * 29 ^ i >> 5) as u8).collect();
    let textures = if format == Q2 || rng.chance(10) { 0 } else { textures(rng, &mut m) };
    // edge 0 can't be used backwards, so no map uses it
    m.put(EDGES, &[0, 0]);
    floats(&mut m.lumps[VERTEXES], &[0.0; 3]);

    let clusters = if rng.chance(5) { 0 } else { 1 + rng.n(1 << (size.depth + 1)) as i32 };
    let bytes = (clusters as usize).div_ceil(8);
    let mut rows = vec![];
    if clusters > 0 {
        if format == Q2 {
            let all: Vec<_> = (0..clusters).map(|_| row(rng, bytes)).collect();
            ints(&mut m.lumps[VIS], &[clusters]);
            let mut at = 4 + clusters * 8;
            for r in &all {
                ints(&mut m.lumps[VIS], &[at, 0]);
                at += r.len() as i32;
            }
            all.iter().for_each(|r| m.lumps[VIS].extend(r));
        } else {
            for _ in 0..1 + rng.n(20) {
                rows.push(m.lumps[VIS].len() as i32);
                let r = row(rng, bytes);
                m.lumps[VIS].extend(r);
            }
        }
    }

    // brushes: boxes, with a few more planes (the C needs at least one)
    for _ in 0..if format == Q2 { size.brushes.max(1) } else { 0 } {
        let first = m.count(SIDES);
        let n = 6 + rng.n(4) as i32;
        for _ in 0..n {
            let (p, ..) = plane(rng, &mut m, [-LIMIT; 3], [LIMIT; 3]);
            shorts(&mut m.lumps[SIDES], &[p, -1]);
        }
        ints(&mut m.lumps[BRUSHES], &[first, n, rng.pick(&[1, 1, 1, 0x20, 0x8, 0x10000, 0x1000_0001, 0x0200_0000])]);
    }
    let solid = vec![0u8; m.size(LEAFS)];
    m.lumps[LEAFS].extend(solid);
    if format == Q2 {
        m.set(LEAFS, 0, 0, 1);
        m.set16(LEAFS, 0, 4, -1);
    } else {
        m.set(LEAFS, 0, 0, -2);
        m.set(LEAFS, 0, 4, -1);
    }

    let models = size.models;
    let scene = Scene { size, textures, clusters: clusters.max(1), rows };
    for i in 0..models {
        let depth = if i == 0 { scene.size.depth } else { 1 + rng.n(3) };
        let (firstface, r) = (m.count(FACES), if i == 0 { LIMIT } else { 200.0 });
        let root = if format == Q2 && i > 0 && rng.chance(4) { -1 - rng.n(m.count(LEAFS) as usize) as i32 } else { grow(rng, &mut m, &scene, depth.max(1), true, [-r; 3], [r; 3]) };
        let (mins, maxs) = (rng.vec(r).map(|x| -x.abs()), rng.vec(r).map(|x| x.abs()));
        floats(&mut m.lumps[MODELS], &mins);
        floats(&mut m.lumps[MODELS], &maxs);
        floats(&mut m.lumps[MODELS], &[0.0, 1.5, 0.0]);
        ints(&mut m.lumps[MODELS], &[root]);
        if format != Q2 {
            for _ in 0..3 {
                let root = hull(rng, &mut m, depth + 1, [-r; 3], [r; 3]);
                ints(&mut m.lumps[MODELS], &[root]);
            }
            ints(&mut m.lumps[MODELS], &[clusters]);
        }
        let n = m.count(FACES) - firstface;
        ints(&mut m.lumps[MODELS], &[firstface, n]);
    }
    // sides of brushes have textures of the faces
    for s in 0..m.count(SIDES) as usize {
        if m.count(TEXINFO) > 0 && !rng.chance(3) {
            let t = rng.n(m.count(TEXINFO) as usize) as i32;
            m.set16(SIDES, s, 2, t);
        }
    }
    m
}

fn settings(rng: &mut Rng) -> Settings {
    let mut s = DEFAULTS;
    if rng.chance(4) {
        return s;
    }
    s.dedicated = rng.chance(6) as c_int;
    s.areaweighting = rng.n(2) as c_int;
    s.maxlightmapsize = rng.pick(&[512, 64, 256, 1024, 100000]);
    s.maxtexturesize = rng.pick(&[8192, 8192, 1024]);
    s.stainmaps = rng.chance(2) as c_int;
    s.nosurftextures = rng.chance(12) as c_int;
    s.orientation = rng.n(2) as c_int;
    s.lit = rng.pick(&[0, 0, 0, 1, 2, 3]);
    s.skins = rng.pick(&[1, 1, 2]);
    s.external = rng.pick(&[0, 3, 8]);
    s.traceoutofsolid = rng.n(2) as c_int;
    s.reporttexture = rng.n(2) as c_int;
    s.zerohull = rng.pick(&[3.0, 3.0, 0.0, 40.0]);
    s.impactnudge = rng.pick(&[0.03125, 0.03125, 0.0, 1.0]);
    s
}

fn queries(rng: &mut Rng, m: &Map, n: usize) -> Vec<Query> {
    let models = if m.format == OBJ { 3 } else { m.count(MODELS).max(1) as usize };
    let special = |rng: &mut Rng| rng.pick(&[0.0, -0.0, LIMIT, -LIMIT, 1e30, f32::MIN_POSITIVE, f32::INFINITY]);
    (0..n)
        .map(|i| {
            let r = rng.pick(&[LIMIT, 300.0, 1500.0]);
            let mut start = rng.vec(r);
            let mut end = if rng.chance(3) { std::array::from_fn(|k| start[k] + rng.range(-60.0, 60.0)) } else { rng.vec(r) };
            if rng.chance(3) {
                (start, end) = (start.map(f32::round), end.map(f32::round)); // often exactly on planes
            }
            if rng.chance(6) {
                let k = rng.n(3);
                end = start;
                end[k] += rng.pick(&[-100.0, 100.0, 4000.0]);
            }
            // from or to a vertex
            if m.format != OBJ && m.count(VERTEXES) > 0 && rng.chance(4) {
                let v = rng.n(m.count(VERTEXES) as usize);
                let p = [0, 4, 8].map(|o| f32::from_bits(m.at(VERTEXES, v, o) as u32));
                if rng.chance(2) { start = p } else { end = p }
            }
            if rng.chance(12) {
                end = start;
            }
            if i % 40 == 39 {
                start[rng.n(3)] = special(rng);
                end[rng.n(3)] = special(rng);
            }
            let half = rng.pick(&[[0.0; 3], [16.0, 16.0, 28.0], [32.0; 3], [16.0, 16.0, 18.0], [1.0; 3], [16.05, 16.0, 30.0], [150.0, 90.0, 60.0]]);
            let c = rng.vec(LIMIT);
            // the box is for traces, and somewhere in the map for lookups; both are fine for either
            let c = if i % 2 == 0 { [0.0, 0.0, rng.range(-8.0, 8.0)] } else { c };
            // (the C looks before the first node if a model of Quake 2 is only a leaf)
            let mut model = rng.pick(&[0, 0, 0, rng.0 as c_int & 15]) % models as c_int;
            if m.format == Q2 && m.count(MODELS) > 0 && m.at(MODELS, model as usize, 36) < 0 {
                model = 0;
            }
            Query {
                model,
                start, end,
                mins: std::array::from_fn(|k| c[k] - half[k]),
                maxs: std::array::from_fn(|k| c[k] + half[k]),
                hit: rng.pick(&[1, 1, 1, 0x1000, 2 | 4 | 8, 0x10, 0x1F, -1, 0]),
                skip: rng.pick(&[0, 0, 0, 0x10, 2]),
                skipmaterial: rng.pick(&[0, 0, 0x80, 0x40]),
                radius: rng.pick(&[8.0, 0.0, 30.0, 1.0, 200.0]),
            }
        })
        .collect()
}

/// everything the map can be asked; the number of bytes compared
fn lookups(q: &[Query], what: &str) -> usize {
    (1..=4)
        .map(|kind| {
            let (c, r) = (C.query(q, kind), R.query(q, kind));
            if c.dump != r.dump {
                // which one
                let one = q.iter().find(|q| C.query(std::slice::from_ref(q), kind).dump != R.query(std::slice::from_ref(q), kind).dump);
                same(&c, &r, &format!("{what}, query {kind}, {one:?}"));
            }
            c.dump.len()
        })
        .sum()
}

fn guard() -> std::sync::MutexGuard<'static, ()> {
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// maps that are all right, in all formats
#[test]
fn valid() {
    let _guard = guard();
    let (mut loaded, mut bytes, mut asked) = (0, 0, 0);
    for seed in seeds(1200) {
        let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) + 1);
        let format = seed as usize % 5;
        let size = Size { depth: 1 + rng.n(7), facesper: rng.pick(&[0, 1, 2, 3]), brushes: rng.pick(&[0, 1, 10, 40]), models: 1 + rng.n(4) };
        let m = make(&mut rng, format, size);
        let s = settings(&mut rng);
        let file = m.file(&mut rng);
        let what = format!("seed {seed}");
        let c = compare(format, &file, &s, &what);
        assert!(c.ok, "{what}: {}", c.log);
        loaded += 1;
        bytes += c.dump.len();
        let q = queries(&mut rng, &m, 300);
        asked += lookups(&q, &what);
    }
    println!("{loaded} maps, {} MB of model data and {} MB of results compared", bytes >> 20, asked >> 20);
}

/// maps with one thing wrong, which the C notices
#[test]
fn corrupted() {
    let _guard = guard();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    for seed in seeds(2500) {
        let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) + 2);
        let r = &mut rng;
        let format = seed as usize % 5;
        let size = Size { depth: 3 + r.n(3), facesper: 2, brushes: 8, models: 2 };
        let mut m = make(r, format, size);
        let (q2, wide) = (format == Q2, m.wide());
        let any = |r: &mut Rng, m: &Map, lump: usize| if m.count(lump) > 0 { Some(r.n(m.count(lump) as usize)) } else { None };
        let bad = r.pick(&[60000, 65000, 40000]);
        let bad32 = r.pick(&[1 << 20, -1, i32::MAX - 9, i32::MIN]);
        let mut header = None;
        let kind = r.n(18);
        match kind {
            0..=2 => {
                let lump = r.pick(&[PLANES, VERTEXES, NODES, TEXINFO, FACES, LEAFS, LEAFFACES, EDGES, SURFEDGES, MODELS, if q2 { LEAFBRUSHES } else { CLIPNODES }, if q2 { BRUSHES } else { CLIPNODES }, if q2 { SIDES } else { CLIPNODES }]);
                m.lumps[lump].push(0);
            }
            3 => m.version += 1 + r.n(20) as i32,
            // (the C takes negative sizes)
            4 => header = Some(if r.chance(2) { (r.n(15), 4, 1 << 28) } else { (r.n(15), 0, r.pick(&[1 << 28, -5, i32::MIN])) }),
            5 => if let Some(i) = any(r, &m, EDGES) { m.setn(EDGES, i, 2 * r.n(2), 4 * r.n(2), bad) },
            6 => if let Some(i) = any(r, &m, FACES) { m.set(FACES, i, if wide { 8 } else { 4 }, bad32) },
            7 => if let Some(i) = any(r, &m, FACES) { m.setn(FACES, i, 10, 16, bad) },
            8 => if let Some(i) = any(r, &m, FACES) { m.setn(FACES, i, 0, 0, bad) },
            9 => if let Some(i) = any(r, &m, LEAFFACES) { m.setn(LEAFFACES, i, 0, 0, bad) },
            10 if !q2 => if let Some(i) = any(r, &m, CLIPNODES) { m.set(CLIPNODES, i, 0, bad32) },
            10 => if let Some(i) = any(r, &m, SIDES) { m.set16(SIDES, i, 0, bad) },
            11 => if let Some(i) = any(r, &m, NODES) {
                let child = r.n(2);
                let value = r.pick(&[30000, -30000]);
                if q2 { m.set(NODES, i, 4 + 4 * child, value) } else { m.setn(NODES, i, 4 + 2 * child, 4 + 4 * child, value) }
            },
            12 => if let Some(i) = any(r, &m, LEAFS) {
                if q2 { m.set16(LEAFS, i, 4, 20000) } else { m.set(LEAFS, i, 4, 1 << 20) }
            },
            13 => if let Some(i) = any(r, &m, LEAFS) { m.setn(LEAFS, i, 20, if format == RMQE { 20 } else { 32 }, bad) },
            14 if q2 => if let Some(i) = any(r, &m, LEAFS) { m.set16(LEAFS, i, 24, bad) },
            // (rows that end too early or are too long)
            14 => {
                let n = m.lumps[VIS].len();
                m.lumps[VIS].truncate(n / 2);
                if r.chance(2) {
                    m.lumps[VIS].iter_mut().for_each(|b| if *b == 0 { *b = 1 });
                }
            }
            15 if q2 => if let Some(i) = any(r, &m, BRUSHES) { m.set(BRUSHES, i, 0, r.pick(&[1 << 20, -1])) },
            16 if q2 => if let Some(i) = any(r, &m, LEAFBRUSHES) { m.set16(LEAFBRUSHES, i, 0, bad) },
            17 if q2 => if let Some(i) = any(r, &m, SIDES) { m.set16(SIDES, i, 2, r.pick(&[30000, -2, -1])) },
            _ => if let Some(i) = any(r, &m, VERTEXES) { m.set(VERTEXES, i, 4 * r.n(3), 30000f32.to_bits() as i32) },
        }
        // faces that got larger need more light than there is, which the C doesn't check
        if matches!(kind, 5 | 15..) && !m.lumps[LIGHT].is_empty() {
            m.lumps[LIGHT].resize(900_000, 7);
        }
        let s = settings(r);
        let mut file = m.file(r);
        if let Some((lump, field, value)) = header {
            let o = if q2 { 8 } else { 4 } + lump * 8 + field;
            file[o..o + 4].copy_from_slice(&i32::to_le_bytes(value));
        }
        let what = format!("seed {seed} kind {kind}");
        let c = compare(format, &file, &s, &what);
        let last = c.log.lines().filter(|l| l.starts_with("Host_Error") || l.contains("invalid") || l.contains("DecompressVis")).last();
        if let Some(l) = last {
            *kinds.entry(l.chars().filter(|c| !c.is_ascii_digit() && *c != '-').collect()).or_default() += 1;
        }
        if c.ok {
            lookups(&queries(r, &m, 20), &what);
        }
    }
    println!("{kinds:#?}");
    assert!(kinds.len() >= 35 || std::env::var("BSPLOAD_SEED").is_ok(), "{} kinds of messages", kinds.len());
}

/// what's left of a file after random damage must not crash the Rust, neither loading nor using it
#[test]
fn damaged() {
    let _guard = guard();
    let (mut loaded, mut refused) = (0, 0);
    for seed in seeds(6000) {
        let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) + 3);
        let r = &mut rng;
        let format = seed as usize % 6;
        let mut file;
        let m;
        if format == OBJ {
            m = Map { format, version: 0, lumps: vec![vec![]; LUMPS] };
            file = obj(r, 40, true).into_bytes();
        } else {
            let size = Size { depth: 1 + r.n(5), facesper: 2, brushes: 8, models: 1 + r.n(3) };
            m = make(r, format, size);
            file = m.file(r);
        }
        if r.chance(10) {
            file.truncate(r.n(file.len() + 1));
        }
        for _ in 0..1 + r.n(12) {
            if file.len() < 8 {
                break;
            }
            let header = r.chance(8).then_some(180.min(file.len()));
            let at = r.n(header.unwrap_or(file.len()) - 4) & if r.chance(3) { !0 } else { !3 };
            match r.n(4) {
                0 => file[at] = r.u() as u8,
                1 => file[at..at + 4].copy_from_slice(&r.pick(&[-1, 0, 1, i32::MAX, i32::MIN, 65536, 32767, 0x7FC00000, 0x7F800000, 100000]).to_le_bytes()),
                2 => file[at..at + 2].copy_from_slice(&(r.pick(&[-1, 0, 1, 32767, -32768, 255]) as i16).to_le_bytes()),
                _ => file[at..at + 4].copy_from_slice(&(r.u() >> r.n(32)).to_le_bytes()),
            }
        }
        let s = settings(r);
        if R.load(format, &file, &s).ok {
            loaded += 1;
            if format != OBJ {
                let q = queries(r, &m, 24);
                (1..=4).for_each(|kind| {
                    R.query(&q, kind);
                });
            }
        } else {
            refused += 1;
        }
    }
    println!("{loaded} loaded, {refused} refused");
}

/// a tree that is one long chain
fn chain(r: &mut Rng, format: usize, n: i32) -> Map {
    let mut m = make(r, format, Size { depth: 2, facesper: 1, brushes: 2, models: 1 });
    m.lumps[NODES].clear();
    for i in 0..n {
        let next = if i + 1 < n { i + 1 } else { -1 };
        ints(&mut m.lumps[NODES], &[0]);
        if format == Q2 { ints(&mut m.lumps[NODES], &[next, -1]) } else { m.put(NODES, &[next, -1]) }
        let size = m.size(NODES);
        m.lumps[NODES].resize((i as usize + 1) * size, 0);
    }
    if format != Q2 {
        m.lumps[CLIPNODES].clear();
        for i in 0..n {
            ints(&mut m.lumps[CLIPNODES], &[0]);
            m.put(CLIPNODES, &[if i + 1 < n { i + 1 } else { -1 }, -2]);
        }
        (0..3).for_each(|i| m.set(MODELS, 0, 40 + i * 4, 0));
    }
    m.set(MODELS, 0, 36, 0);
    m
}

/// trees that are much deeper than any real one, and those that have no end
#[test]
fn runaway() {
    let _guard = guard();
    for format in 0..5 {
        let mut r = Rng(format as u64 + 77);
        let m = chain(&mut r, format, 3000);
        let file = m.file(&mut r);
        let what = format!("chain {format}");
        assert!(compare(format, &file, &DEFAULTS, &what).ok);
        lookups(&queries(&mut r, &m, 50), &what);
        let m = chain(&mut r, format, 30000);
        let file = m.file(&mut r);
        assert!(!R.load(format, &file, &DEFAULTS).ok);
        // back to the start, and two ways to each node
        for (n, twice) in [(5, false), (60, true)] {
            for lump in [NODES, CLIPNODES] {
                if format == Q2 && lump == CLIPNODES {
                    continue;
                }
                let mut m = chain(&mut r, format, n);
                for i in 0..n {
                    let (a, b) = if !twice { ((i + 1) % n, -1) } else if i + 1 < n { (i + 1, i + 1) } else { (-1, -1) };
                    if format == Q2 {
                        m.set(lump, i as usize, 4, a);
                        m.set(lump, i as usize, 8, b);
                    } else {
                        m.setn(lump, i as usize, 4, 4, a);
                        m.setn(lump, i as usize, 6, 8, b);
                    }
                }
                let file = m.file(&mut r);
                let c = R.load(format, &file, &DEFAULTS);
                println!("format {format} lump {lump} twice {twice}: {} {}", c.ok, c.log.lines().last().unwrap_or(""));
                if c.ok && !twice {
                    let q = queries(&mut r, &m, 50);
                    (1..=4).for_each(|kind| {
                        R.query(&q, kind);
                    });
                }
            }
        }
    }
}

/// the text of an OBJ map; `wild` has what the C can't take
fn obj(r: &mut Rng, faces: usize, wild: bool) -> String {
    let mut t = String::from("# made by a test\n\n");
    let end = r.pick(&["\n", "\r\n", "\r"]);
    let (mut v, mut vt, mut vn) = (0, 0, 0);
    let number = |r: &mut Rng, scale: f32| match r.n(40) {
        0 => r.pick(&["1e2", "-.5", "abc", "0x10", "1,5", "+7.", "-0"]).to_string(),
        1..=20 => format!("{}", r.range(-scale, scale).round()),
        _ => format!("{:.4}", r.range(-scale, scale)),
    };
    if !r.chance(3) {
        t += &format!("mtllib test.mtl{end}usemtl textures/wall{end}");
    }
    // (the C has no memory for textures without triangles)
    let mut unused = false;
    for f in 0..faces {
        if f > 0 && (wild || !unused) && r.chance(6) {
            let kind = r.n(4);
            unused = kind == 3;
            t += &match kind {
                0 => format!("o {}{end}", if wild { r.pick(&[-3, 2, 70000, 11]) } else { r.n(9) as i32 }),
                1 => format!("g {}{end}", r.pick(&["1", "", "name", "2.9"])),
                2 => format!("s off{end}   {end}"),
                _ => format!("usemtl {}{end}", r.pick(&["textures/wall", "a", "b", "textures/with_a_long_name_that_has_more_than_the_sixty_four_characters_of_a_path", ""])),
            };
        }
        let corners = if f == 0 || unused && !wild { 4 } else { r.pick(&[3, 3, 4, 4, 5, 9, 2, 1]) };
        unused = false;
        for _ in 0..corners {
            // (used again if it's not a new one)
            if v == 0 || !r.chance(3) {
                t += &format!("v {} {}  {}{end}", number(r, 900.0), number(r, 900.0), number(r, 900.0));
                v += 1;
            }
            if !r.chance(3) {
                t += &format!("vt {}\t{}{end}", number(r, 2.0), number(r, 2.0));
                vt += 1;
            }
            if r.chance(3) {
                t += &format!("vn {} {} {}{end}", number(r, 1.0), number(r, 1.0), number(r, 1.0));
                vn += 1;
            }
        }
        t += if r.chance(5) { "  f" } else { "f" };
        for k in 0..corners {
            let p = if r.chance(3) { 1 + r.n(v) as i32 } else { (v as i32 - k as i32).max(1) };
            let p = if r.chance(60) { r.pick(&[0, -1, 99999]) } else { p };
            let (a, b) = (r.n(vt + 1), r.n(vn + 1));
            t += &match r.n(4) {
                0 => format!(" {p}"),
                1 => format!(" {p}/{a}"),
                2 => format!(" {p}//{b}"),
                _ => format!(" {p}/{a}/{b}"),
            };
        }
        t += if f + 1 == faces && r.chance(2) { "" } else { end };
    }
    t
}

#[test]
fn objects() {
    let _guard = guard();
    let mut bytes = 0;
    for seed in seeds(400) {
        let mut r = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) + 4);
        let faces = r.pick(&[1, 5, 30, 300]);
        let file = obj(&mut r, faces, false);
        let s = settings(&mut r);
        let c = compare(OBJ, file.as_bytes(), &s, &format!("seed {seed}"));
        assert!(c.ok);
        bytes += c.dump.len();
    }
    println!("{} KB of model data", bytes >> 10);
}

/// loads planes, nodes, leafs and visibility of an installed map in both, and makes queries for places in it; None if
/// there's no such map
fn installed_map(name: &str, r: &mut Rng) -> Option<Vec<Query>> {
    let pack = "/usr/share/xonotic/data/xonotic-rsync-maps.pk3";
    let out = std::process::Command::new("unzip").args(["-p", pack, &format!("maps/{name}.bsp")]).output().ok()?;
    let f = out.stdout;
    if !out.status.success() || f.len() < 200 {
        return None;
    }
    let int = |o: usize| i32::from_le_bytes(f[o..o + 4].try_into().unwrap()) as usize;
    let lumps = [2, 3, 4, 16].map(|l| &f[int(8 + l * 8)..][..int(12 + l * 8)]);
    let (pointers, sizes) = (lumps.map(|l| l.as_ptr()), lumps.map(|l| l.len()));
    for (side, load) in [(&C, C_bspload_q3tree as unsafe extern "C" fn(_, _, _) -> _), (&R, R_bspload_q3tree)] {
        side.free();
        assert!(collect(|out| unsafe { load(pointers.as_ptr(), sizes.as_ptr(), out) }).ok, "{name}");
    }
    // (nothing but the world, whose size is in the first node)
    let mut q = queries(r, &Map { format: OBJ, version: 0, lumps: vec![] }, 4000);
    let bounds: [f32; 6] = std::array::from_fn(|i| int(int(8 + 3 * 8) + 12 + i * 4) as i32 as f32);
    for q in &mut q {
        q.model = 0;
        for v in [&mut q.start, &mut q.end] {
            (0..3).for_each(|i| v[i] = v[i] * ((bounds[i + 3] - bounds[i]) / 2.0 / LIMIT) + (bounds[i] + bounds[i + 3]) / 2.0);
        }
        // boxes as those of players and lights
        let half = r.pick(&[16.0, 30.0, 300.0]);
        q.mins = q.start.map(|x| x - half);
        q.maxs = q.start.map(|x| x + half);
    }
    Some(q)
}

/// lookups at random places in the installed maps
#[test]
fn installed() {
    let _guard = guard();
    let mut n = 0;
    for name in ["afterslime", "atelier", "boil", "solarium", "stormkeep", "xoylent", "dance", "_hudsetup"] {
        if let Some(q) = installed_map(name, &mut Rng(n)) {
            for kind in [2, 4] {
                same(&C.query(&q, kind), &R.query(&q, kind), &format!("{name} query {kind}"));
            }
            n += 1;
        }
    }
    println!("{n} installed maps");
}

/// the least time that each needs for all queries
fn fastest(q: &[Query], kind: c_int) -> [f64; 2] {
    let mut best = [f64::MAX; 2];
    for _ in 0..25 {
        for (i, side) in [&C, &R].into_iter().enumerate() {
            best[i] = best[i].min(side.query(q, kind).seconds);
        }
    }
    best
}

/// the speed of both; `cargo test … -- --ignored --nocapture bench`
#[test]
#[ignore]
fn bench() {
    let _guard = guard();
    let mut s = DEFAULTS;
    s.dump = 0;
    let row = |what: &str, c: f64, r: f64, n: usize| println!("{what:44} C {:9.3} us  Rust {:9.3} us  C/Rust {:.2}", c * 1e6 / n as f64, r * 1e6 / n as f64, c / r);
    for (format, name) in [(Q1, "Quake"), (HL, "Half-Life"), (BSP2, "BSP2"), (RMQE, "2PSB"), (Q2, "Quake 2"), (OBJ, "OBJ")] {
        let mut r = Rng(5);
        let (m, file) = if format == OBJ {
            (Map { format, version: 0, lumps: vec![] }, obj(&mut r, 20000, false).into_bytes())
        } else {
            let m = make(&mut r, format, Size { depth: 12, facesper: 3, brushes: 2000, models: 20 });
            let file = m.file(&mut r);
            (m, file)
        };
        let mut best = [f64::MAX; 2];
        for _ in 0..9 {
            for (i, side) in [&C, &R].into_iter().enumerate() {
                let l = side.load(format, &file, &s);
                assert!(l.ok);
                best[i] = best[i].min(l.seconds);
            }
        }
        row(&format!("load {name}, {} KB", file.len() >> 10), best[0], best[1], 1);
        if format == OBJ {
            continue;
        }
        let q: Vec<Query> = queries(&mut r, &m, 4000).into_iter().filter(|q| q.start.iter().chain(&q.end).all(|x| x.abs() < 5000.0)).map(|mut q| { q.model = 0; q }).collect();
        for (kind, what) in [(10, "TraceBox"), (11, "TraceLineAgainstSurfaces"), (12, "PointSuperContents"), (13, "FindBoxClusters"), (14, "FatPVS"), (15, "FindNonSolidLocation"), (16, "Q3 TraceLineOfSight")] {
            if format == Q2 && matches!(kind, 10 | 12) || !matches!(format, Q1 | Q2) || matches!(kind, 13 | 14) && m.lumps[VIS].is_empty() {
                continue;
            }
            let best = fastest(&q, kind);
            row(&format!("  {what}"), best[0], best[1], q.len());
        }
    }
    if let Some(q) = installed_map("stormkeep", &mut Rng(1)) {
        let q: Vec<Query> = q.into_iter().filter(|q| q.start.iter().chain(&q.end).all(|x| x.abs() < 1e5)).collect();
        for (kind, what) in [(13, "FindBoxClusters"), (14, "FatPVS"), (16, "Q3 TraceLineOfSight"), (17, "PointInLeaf"), (18, "BoxTouchingPVS")] {
            let best = fastest(&q, kind);
            row(&format!("  {what} in stormkeep"), best[0], best[1], q.len());
        }
    }
}
