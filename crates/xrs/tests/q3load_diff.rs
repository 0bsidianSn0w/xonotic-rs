// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Loading of Q3BSP maps: q3load/ against the original C of model_brush.c. The whole of Mod_Q3BSP_Load runs twice on
//! maps made here, once with the C loaders and once with the engine's calls into Rust (difftest/q3load.c), and
//! everything it leaves in the model (all arrays with their pool and size, pointers as indices, both BIHs), every
//! message, every texture upload and the kind of failure are compared byte for byte.
//! `damaged` runs only the Rust, on files that make the C read or write out of bounds. `bench` (ignored) compares
//! the speed.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int};
use xrs as _; // links the Rust, and the C of its build script

/// q3l_settings_t of difftest/q3load.c
#[repr(C)]
#[derive(Clone, Debug)]
struct Settings {
    dedicated: c_int, developer: c_int, srgblightmaps: c_int, srgb: c_int, srgbfallback: c_int, srgb3d: c_int,
    areaweighting: c_int, mergepower: c_int, maxtexturesize: c_int,
    lightgridtexture: c_int, recalculatenodeboxes: c_int, portalize: c_int, nolightmaps: c_int, deluxemapping: c_int, compress: c_int,
    maxvertices: c_int, collisionmaxvertices: c_int,
    tolerance: f32, mintess: c_int, maxtess: c_int,
    collisiontolerance: f32, collisionmintess: c_int, collisionmaxtess: c_int,
    cellsize: [f32; 3],
    externals: c_int, externalwidth: c_int, externalheight: c_int, lastwidth: c_int, lastheight: c_int,
    dump: c_int,
}

/// the engine's defaults
const DEFAULTS: Settings = Settings {
    dedicated: 0, developer: 0, srgblightmaps: 0, srgb: 0, srgbfallback: 0, srgb3d: 0,
    areaweighting: 1, mergepower: 4, maxtexturesize: 8192,
    lightgridtexture: 1, recalculatenodeboxes: 1, portalize: 1, nolightmaps: 0, deluxemapping: 0, compress: 0,
    maxvertices: 65536, collisionmaxvertices: 4225,
    tolerance: 4.0, mintess: 0, maxtess: 1024,
    collisiontolerance: 15.0, collisionmintess: 0, collisionmaxtess: 1024,
    cellsize: [64.0, 64.0, 128.0],
    externals: 0, externalwidth: 0, externalheight: 0, lastwidth: 0, lastheight: 0,
    dump: 1,
};

#[repr(C)]
struct Buffer { data: *mut c_char, len: usize, size: usize }
#[repr(C)]
struct Output { log: Buffer, dump: Buffer, seconds: f64, slowest: [f64; 24] }

type Load = unsafe extern "C" fn(*const u8, usize, *const Settings, *mut Output) -> bool;
#[allow(improper_ctypes)]
extern "C" {
    fn C_q3load(file: *const u8, size: usize, settings: *const Settings, out: *mut Output) -> bool;
    fn R_q3load(file: *const u8, size: usize, settings: *const Settings, out: *mut Output) -> bool;
    fn C_q3load_free(out: *mut Output);
}

struct Loaded { ok: bool, log: String, dump: Vec<u8>, seconds: f64 }

fn load(f: Load, file: &[u8], settings: &Settings) -> Loaded {
    // the harness has one set of statics
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let mut out: Output = std::mem::zeroed();
        let ok = f(file.as_ptr(), file.len(), settings, &mut out);
        let bytes = |b: &Buffer| if b.len == 0 { vec![] } else { std::slice::from_raw_parts(b.data as *const u8, b.len).to_vec() };
        let loaded = Loaded { ok, log: String::from_utf8_lossy(&bytes(&out.log)).into_owned(), dump: bytes(&out.dump), seconds: out.seconds };
        C_q3load_free(&mut out);
        loaded
    }
}

/// loads a map with both and compares; the result of the C
fn compare(file: &[u8], settings: &Settings, what: &str) -> Loaded {
    let c = load(C_q3load, file, settings);
    let r = load(R_q3load, file, settings);
    if c.log != r.log {
        let (a, b): (Vec<_>, Vec<_>) = (c.log.lines().collect(), r.log.lines().collect());
        let at = (0..a.len().max(b.len())).find(|&i| a.get(i) != b.get(i)).unwrap_or(0);
        panic!("{what}: messages differ in line {at}\nC:    {:?}\nRust: {:?}\n{settings:?}", a.get(at), b.get(at));
    }
    assert_eq!(c.ok, r.ok, "{what}");
    if c.dump != r.dump {
        let at = c.dump.iter().zip(&r.dump).position(|(a, b)| a != b).unwrap_or(c.dump.len().min(r.dump.len()));
        // the last tag before it
        let tag = c.dump[..at].windows(2).rposition(|w| w == b"\n@").unwrap_or(0);
        let name: String = c.dump[tag + 2..].iter().take_while(|&&b| b != 0).map(|&b| b as char).collect();
        let part = |d: &[u8]| d[(at & !3).min(d.len())..].iter().take(32).copied().collect::<Vec<_>>();
        panic!("{what}: {name} differs at byte {} (lengths {} {})\nC:    {:x?}\nRust: {:x?}\n{settings:?}", at - tag - 3 - name.len(), c.dump.len(), r.dump.len(), part(&c.dump), part(&r.dump));
    }
    c
}

/// `n` seeds, or more with Q3LOAD_TIMES=2 and up. Q3LOAD_SEED=5 runs only that one, Q3LOAD_SEED=all names each on the
/// way (for when one of them crashes).
fn seeds(n: u64) -> impl Iterator<Item = u64> {
    let times = std::env::var("Q3LOAD_TIMES").map_or(1, |t| t.parse().unwrap());
    let which = std::env::var("Q3LOAD_SEED").unwrap_or_default();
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
    fn unit(&mut self) -> f32 {
        self.u() as f32 / 2147483648.0
    }
    fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.n(v.len())]
    }
}

const ENTITIES: usize = 0;
const TEXTURES: usize = 1;
const PLANES: usize = 2;
const NODES: usize = 3;
const LEAFS: usize = 4;
const LEAFFACES: usize = 5;
const LEAFBRUSHES: usize = 6;
const MODELS: usize = 7;
const BRUSHES: usize = 8;
const SIDES: usize = 9;
const VERTICES: usize = 10;
const TRIANGLES: usize = 11;
const EFFECTS: usize = 12;
const FACES: usize = 13;
const LIGHTMAPS: usize = 14;
const LIGHTGRID: usize = 15;
const PVS: usize = 16;
/// the size of the records of each lump (0: no records)
const RECORD: [usize; 18] = [0, 72, 16, 36, 48, 4, 4, 40, 12, 8, 44, 4, 72, 104, 128 * 128 * 3, 8, 0, 0];

#[derive(Clone)]
struct Map { version: i32, lumps: [Vec<u8>; 18] }

fn ints(v: &mut Vec<u8>, values: &[i32]) {
    values.iter().for_each(|i| v.extend(i.to_le_bytes()));
}
fn floats(v: &mut Vec<u8>, values: &[f32]) {
    values.iter().for_each(|f| v.extend(f.to_le_bytes()));
}

impl Map {
    fn count(&self, lump: usize) -> i32 {
        (self.lumps[lump].len() / if lump == SIDES && self.version == 48 { 12 } else { RECORD[lump] }) as i32
    }
    /// a field, 0 if there is no such record
    fn at(&self, lump: usize, record: usize, field: usize) -> i32 {
        let o = record * RECORD[lump] + field;
        if o + 4 > self.lumps[lump].len() {
            return 0;
        }
        i32::from_le_bytes(self.lumps[lump][o..o + 4].try_into().unwrap())
    }
    fn set(&mut self, lump: usize, record: usize, field: usize, value: i32) {
        let size = if lump == SIDES && self.version == 48 { 12 } else { RECORD[lump] };
        let o = record * size + field;
        if o + 4 > self.lumps[lump].len() {
            return;
        }
        self.lumps[lump][o..o + 4].copy_from_slice(&value.to_le_bytes());
    }
    fn file(&self, rng: &mut Rng) -> Vec<u8> {
        let mut file = b"IBSP".to_vec();
        ints(&mut file, &[self.version]);
        file.resize(8 + 18 * 8, 0);
        // lumps in any order, each at a multiple of 4 (the C reads ints and floats there)
        let mut order: Vec<usize> = (0..18).collect();
        (1..18).for_each(|i| order.swap(i, rng.n(i + 1)));
        for i in order {
            // without the last lump its place in the header may hold anything
            let (ofs, len) = if i == 17 && self.version != 47 { (rng.u() as i32, rng.u() as i32) } else { (file.len() as i32, self.lumps[i].len() as i32) };
            file[8 + i * 8..12 + i * 8].copy_from_slice(&ofs.to_le_bytes());
            file[12 + i * 8..16 + i * 8].copy_from_slice(&len.to_le_bytes());
            file.extend(&self.lumps[i]);
            while file.len() % 4 != 0 {
                file.push(0x5A);
            }
        }
        file
    }
}

struct Size { depth: usize, faces: usize, brushes: usize, models: usize }

/// a map that a map compiler could have made, more or less
fn make(rng: &mut Rng, size: &Size) -> Map {
    let mut m = Map { version: rng.pick(&[46, 46, 46, 47, 48]), lumps: Default::default() };
    m.lumps[ENTITIES] = b"{ \"classname\" \"worldspawn\" }\0".to_vec();
    if rng.chance(2) {
        m.lumps[17] = (0..rng.n(50)).map(|i| i as u8).collect();
    }
    let numtextures = 1 + rng.n(8);
    for i in 0..numtextures {
        let mut name = format!("textures/{}{i}", rng.pick(&["wall", "solid", "x"])).into_bytes();
        name.resize(64, 0);
        m.lumps[TEXTURES].extend(name);
        let contents = rng.pick(&[1, 0x10000, 0x20000001, 32, 0, -1]);
        ints(&mut m.lumps[TEXTURES], &[1 << rng.n(20), contents]);
    }

    // effects are read before the faces that use them; the shader name may fill all 64 bytes
    let numeffects = rng.n(4);
    for i in 0..numeffects {
        let mut name = vec![b'a' + i as u8; rng.pick(&[5, 63, 64])];
        name.resize(64, 0);
        m.lumps[EFFECTS].extend(name);
        ints(&mut m.lumps[EFFECTS], &[rng.n(size.brushes + 1) as i32 - 1, rng.u() as i32]);
    }

    // brushes: boxes, some with corners cut off
    let plane = |m: &mut Map, normal: [f32; 3], dist: f32| {
        floats(&mut m.lumps[PLANES], &[normal[0], normal[1], normal[2], dist]);
        m.count(PLANES) - 1
    };
    let slanted = |rng: &mut Rng| {
        let v: [f32; 3] = std::array::from_fn(|_| rng.range(-1.0, 1.0));
        let length = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-3);
        v.map(|x| x / length)
    };
    for _ in 0..size.brushes {
        let center: [f32; 3] = std::array::from_fn(|_| rng.range(-900.0, 900.0).round());
        let half: [f32; 3] = std::array::from_fn(|_| rng.range(1.0, 120.0).round());
        let first = m.count(SIDES);
        let mut sides = vec![];
        for axis in 0..3 {
            for sign in [-1.0, 1.0] {
                let mut normal = [0.0; 3];
                normal[axis] = sign;
                sides.push(plane(&mut m, normal, sign * center[axis] + half[axis]));
            }
        }
        for _ in 0..rng.pick(&[0, 0, 1, 3]) {
            let normal = slanted(rng);
            let inside: f32 = (0..3).map(|i| normal[i] * center[i]).sum();
            sides.push(plane(&mut m, normal, inside + half[0] * 0.7));
        }
        if rng.chance(30) {
            sides.truncate(rng.n(4)); // not a closed brush
        }
        for &p in &sides {
            let texture = rng.n(numtextures) as i32;
            ints(&mut m.lumps[SIDES], &[p, texture]);
            if m.version == 48 {
                ints(&mut m.lumps[SIDES], &[rng.u() as i32]);
            }
        }
        ints(&mut m.lumps[BRUSHES], &[first, sides.len() as i32, rng.n(numtextures) as i32]);
    }

    // lightmaps; for deluxemapping the faces may use the even ones only
    let numlightmaps = rng.pick(&[0, 1, 2, 2, 3, 4, 5, 6, 9]);
    let blank = rng.chance(2);
    let seed = rng.u() as usize;
    for i in 0..numlightmaps {
        m.lumps[LIGHTMAPS].extend((0..RECORD[LIGHTMAPS]).map(|b| if blank && i == 1 { 0 } else { ((b * 13 + i * 77 + seed) ^ (b >> 7)) as u8 }));
    }
    let evenlightmaps = rng.chance(2);

    // faces
    let mut lodgroup = [0.0f32; 6];
    let mut edge: Option<Vec<[f32; 3]>> = None; // the last column of the patch before
    for _ in 0..size.faces {
        let kind = rng.pick(&[1, 1, 1, 2, 2, 3, 3, 3, 4]);
        let firstvertex = m.count(VERTICES);
        let firstelement = m.count(TRIANGLES);
        let base: [f32; 3] = std::array::from_fn(|_| rng.range(-900.0, 900.0).round());
        let mut patch = [0i32; 2];
        let mut elements = vec![];
        let mut vertices: Vec<[f32; 3]> = vec![];
        if kind == 2 {
            patch = [rng.pick(&[3, 3, 5, 7]), rng.pick(&[3, 3, 5, 9])];
            let bend = rng.pick(&[0.0, 4.0, 40.0, 150.0]);
            let step = rng.pick(&[0.25, 8.0, 32.0, 32.0]);
            for y in 0..patch[1] {
                for x in 0..patch[0] {
                    vertices.push([base[0] + x as f32 * step, base[1] + y as f32 * step, base[2] + rng.range(-1.0, 1.0) * bend]);
                }
            }
            // half of them join onto the one before (same LOD group, same edge)
            match &edge {
                Some(e) if e.len() == patch[1] as usize && rng.chance(2) => {
                    for (y, v) in e.iter().enumerate() {
                        let shift: [f32; 3] = std::array::from_fn(|i| v[i] - vertices[y * patch[0] as usize][i]);
                        for x in 0..patch[0] as usize {
                            let p = &mut vertices[y * patch[0] as usize + x];
                            *p = std::array::from_fn(|i| if x == 0 { v[i] } else { p[i] + shift[i] });
                        }
                    }
                }
                _ => lodgroup = std::array::from_fn(|i| if rng.chance(8) { [0.0, -0.0][i % 2] } else { base[i % 3] + i as f32 }),
            }
            let w = patch[0] as usize;
            edge = Some((0..patch[1] as usize).map(|y| vertices[y * w + w - 1]).collect());
        } else {
            let n = if kind == 1 { 3 + rng.n(6) } else { rng.pick(&[0, 1, 2, 3, 4, 12, 40]) };
            let normal = slanted(rng);
            for _ in 0..n {
                let mut v: [f32; 3] = std::array::from_fn(|i| base[i] + rng.range(-60.0, 60.0));
                if kind == 1 {
                    let d: f32 = (0..3).map(|i| (v[i] - base[i]) * normal[i]).sum();
                    v = std::array::from_fn(|i| v[i] - normal[i] * d);
                }
                vertices.push(v);
            }
            let n = n as i32;
            if kind == 1 {
                (2..n).for_each(|i| elements.extend([0, i - 1, i]));
            } else if n > 0 {
                (0..rng.n(30) * 3).for_each(|_| elements.push(rng.n(n as usize) as i32));
                // elements that aren't its own; the lump must stay within all vertices
                if rng.chance(12) && !elements.is_empty() && firstvertex > n {
                    let i = rng.n(elements.len());
                    elements[i] = n + rng.n((firstvertex - n) as usize) as i32;
                }
            }
        }
        for v in &vertices {
            floats(&mut m.lumps[VERTICES], v);
            let normal = slanted(rng);
            floats(&mut m.lumps[VERTICES], &[v[0] / 64.0, v[1] / 64.0, rng.unit(), rng.unit(), normal[0], normal[1], normal[2]]);
            let color = rng.u() | if rng.chance(3) { 0xFFFFFF } else { 0 };
            m.lumps[VERTICES].extend(color.to_le_bytes());
        }
        ints(&mut m.lumps[TRIANGLES], &elements);
        let lightmap = match numlightmaps {
            _ if rng.chance(6) => -(1 + rng.n(3) as i32),
            0 => rng.n(3) as i32,
            n if evenlightmaps => (rng.n(n) & !1) as i32,
            n => rng.n(n) as i32,
        };
        let effect = rng.n(numeffects + 1) as i32 - 1;
        ints(&mut m.lumps[FACES], &[rng.n(numtextures) as i32, effect, kind, firstvertex, vertices.len() as i32, firstelement, elements.len() as i32, lightmap, 0, 0, 128, 128]);
        ints(&mut m.lumps[FACES], &[0, 0, 0]);
        floats(&mut m.lumps[FACES], &lodgroup);
        ints(&mut m.lumps[FACES], &[0, 0, 0, patch[0], patch[1]]);
    }
    // a map without vertices has no triangles
    let (numfaces, numbrushes) = (size.faces, size.brushes);

    // the world, and models with their own faces and brushes
    let (mut face, mut brush) = (0, 0);
    let numlast = [numfaces, numbrushes];
    for i in 0..size.models {
        let last = i + 1 == size.models;
        let faces = if last { numlast[0] - face } else { rng.n(numlast[0] - face + 1) };
        let brushes = if last { numlast[1] - brush } else { rng.n(numlast[1] - brush + 1) };
        let b = [rng.range(-700.0, 0.0), rng.range(-700.0, 0.0), rng.range(-400.0, 0.0), rng.range(1.0, 700.0), rng.range(1.0, 700.0), rng.range(1.0, 300.0)];
        floats(&mut m.lumps[MODELS], &b);
        ints(&mut m.lumps[MODELS], &[face as i32, faces as i32, brush as i32, brushes as i32]);
        face += faces;
        brush += brushes;
    }

    // the tree
    let numclusters = 1 + rng.n(1 << size.depth);
    struct Tree { numclusters: usize, numfaces: usize, numbrushes: usize }
    fn grow(m: &mut Map, rng: &mut Rng, t: &Tree, depth: usize, mins: [f32; 3], maxs: [f32; 3]) -> i32 {
        let bounds: Vec<i32> = mins.iter().chain(&maxs).map(|&x| x as i32).collect();
        if depth == 0 || (depth < 4 && m.count(NODES) > 0 && rng.chance(8)) {
            let mut leaf = vec![rng.n(t.numclusters + 1) as i32 - 1, rng.n(4) as i32 - 1];
            leaf.extend(&bounds);
            for (lump, limit) in [(LEAFFACES, t.numfaces), (LEAFBRUSHES, t.numbrushes)] {
                let n = if limit == 0 { 0 } else { rng.n(6) };
                leaf.extend([m.count(lump), n as i32]);
                (0..n).for_each(|_| ints(&mut m.lumps[lump], &[rng.n(limit) as i32]));
            }
            ints(&mut m.lumps[LEAFS], &leaf);
            return -m.count(LEAFS);
        }
        let node = m.count(NODES);
        let axis = rng.n(3);
        let mid: f32 = ((mins[axis] + maxs[axis]) / 2.0 + rng.range(-0.3, 0.3) * (maxs[axis] - mins[axis])).round();
        let mut normal = [0.0; 3];
        normal[axis] = 1.0;
        let mut dist = mid;
        if rng.chance(4) {
            // nearly along the axis, through the middle of the box
            normal = std::array::from_fn(|i| normal[i] + rng.range(-0.4, 0.4));
            let l = normal.iter().map(|x| x * x).sum::<f32>().sqrt();
            normal = normal.map(|x| x / l);
            dist = (0..3).map(|i| normal[i] * if i == axis { mid } else { (mins[i] + maxs[i]) / 2.0 }).sum();
        }
        floats(&mut m.lumps[PLANES], &[normal[0], normal[1], normal[2], dist]);
        let p = m.count(PLANES) - 1;
        let mut record = vec![p, 0, 0];
        record.extend(&bounds);
        ints(&mut m.lumps[NODES], &record);
        let (mut front, mut back) = (mins, maxs);
        front[axis] = mid;
        back[axis] = mid;
        // leaf 0 may be used by many nodes (as the solid leaf of a Quake map is), but not on both sides of one
        let shared = if rng.chance(4) { rng.n(2) } else { 2 };
        let a = if shared == 0 { -1 } else { grow(m, rng, t, depth - 1, front, maxs) };
        let b = if shared == 1 && a != -1 { -1 } else { grow(m, rng, t, depth - 1, mins, back) };
        m.set(NODES, node as usize, 4, a);
        m.set(NODES, node as usize, 8, b);
        node
    }
    let tree = Tree { numclusters, numfaces, numbrushes };
    ints(&mut m.lumps[LEAFS], &[-1, -1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]); // leaf 0
    grow(&mut m, rng, &tree, size.depth.max(1), [-1024.0; 3], [1024.0; 3]);
    // sometimes leafs that the tree doesn't have, as real maps do
    for _ in 0..rng.n(3) {
        ints(&mut m.lumps[LEAFS], &[-1, -1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
    }

    if !rng.chance(4) {
        let chain = numclusters.div_ceil(8) + rng.n(3);
        ints(&mut m.lumps[PVS], &[numclusters as i32, chain as i32]);
        let mut bytes: Vec<u8> = (0..(numclusters * chain).max(1)).map(|_| rng.u() as u8).collect();
        bytes.extend(vec![1; rng.n(2) * 4]);
        m.lumps[PVS].extend(bytes);
    }
    m
}

/// the number of cells of the light grid, as Mod_Q3BSP_LoadLightGrid finds it
fn gridcells(m: &Map, cellsize: [f32; 3]) -> usize {
    (0..3).map(|i| {
        let bound = |o: usize| f32::from_bits(m.at(MODELS, 0, o) as u32);
        let scale = 1.0 / cellsize[i];
        ((bound(12 + i * 4) * scale).floor() as i64 - (bound(i * 4) * scale).ceil() as i64 + 1).max(0) as usize
    }).product()
}

fn settings(rng: &mut Rng) -> Settings {
    let mut s = DEFAULTS;
    if rng.chance(4) {
        return s;
    }
    s.dedicated = rng.chance(6) as c_int;
    s.developer = rng.chance(2) as c_int;
    s.srgblightmaps = rng.chance(2) as c_int;
    s.srgb = rng.chance(2) as c_int;
    s.srgbfallback = rng.chance(2) as c_int;
    s.srgb3d = rng.chance(3) as c_int;
    s.areaweighting = rng.n(2) as c_int;
    s.mergepower = rng.n(9) as c_int - 1;
    s.maxtexturesize = rng.pick(&[128, 256, 1024, 8192]);
    s.lightgridtexture = rng.n(2) as c_int;
    s.recalculatenodeboxes = rng.n(2) as c_int;
    s.portalize = rng.n(4).min(1) as c_int;
    s.nolightmaps = rng.chance(10) as c_int;
    s.compress = rng.n(4) as c_int;
    s.maxvertices = rng.pick(&[65536, 65536, 40, 20]);
    s.collisionmaxvertices = rng.pick(&[4225, 4225, 30]);
    s.tolerance = rng.pick(&[4.0, 1.0, 0.5, 15.0, 100.0]);
    s.collisiontolerance = rng.pick(&[15.0, 4.0, 1.0, 50.0]);
    s.mintess = rng.pick(&[0, 0, 1, 2]);
    s.maxtess = rng.pick(&[1024, 1024, 3, 1, 0]);
    s.collisionmintess = rng.pick(&[0, 0, 1, 3]);
    s.collisionmaxtess = rng.pick(&[1024, 1024, 2, 0]);
    s.cellsize = rng.pick(&[[64.0, 64.0, 128.0], [128.0, 96.0, 200.0], [33.3, 70.0, 64.0]]);
    s
}

/// light for the grid: right, more than needed, too little or none
fn light(rng: &mut Rng, m: &mut Map, s: &Settings) {
    if m.count(MODELS) == 0 || rng.chance(5) {
        return;
    }
    let n = gridcells(m, s.cellsize) * 8;
    let n = match rng.n(8) { 0 => n + 8, 1 => n.saturating_sub(8), _ => n };
    m.lumps[LIGHTGRID] = (0..n).map(|_| rng.u() as u8).collect();
}

#[test]
fn valid() {
    let (mut loaded, mut bytes) = (0, 0);
    for seed in seeds(500) {
        let mut rng = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) + 1);
        let size = Size {
            depth: 1 + rng.n(7),
            faces: rng.pick(&[0, 1, 5, 20, 60, 120]),
            brushes: rng.pick(&[0, 1, 10, 60]),
            models: 1 + rng.n(4),
        };
        let mut map = make(&mut rng, &size);
        let mut s = settings(&mut rng);
        light(&mut rng, &mut map, &s);
        if map.count(LIGHTMAPS) == 0 && rng.chance(2) {
            s.externals = rng.pick(&[1, 2, 3, 4, 7]);
            let side = rng.pick(&[64, 128, 256]);
            (s.externalwidth, s.externalheight, s.lastwidth, s.lastheight) = (side, side, side, side);
            if s.externals > 1 && rng.chance(4) {
                s.lastheight /= 2; // it doesn't fit the others
            }
            s.maxtexturesize = s.maxtexturesize.max(side);
        }
        // (with an odd number of lightmaps the C writes textures past the end of its list)
        if (map.count(LIGHTMAPS) + s.externals - (s.lastheight != s.externalheight) as c_int) % 2 == 0 && (0..map.count(FACES)).all(|f| map.at(FACES, f as usize, 28) & 1 == 0) {
            s.deluxemapping = rng.chance(3) as c_int;
        }
        let file = map.file(&mut rng);
        let c = compare(&file, &s, &format!("seed {seed}"));
        assert!(c.ok, "seed {seed}: {}", c.log);
        loaded += 1;
        bytes += c.dump.len();
    }
    println!("{loaded} maps, {} MB of model data compared", bytes >> 20);
}

/// Every check the C has, set off on purpose, one or two at a time. Only values with which the C stays in bounds.
#[test]
fn corrupted() {
    let mut messages = std::collections::BTreeMap::<String, usize>::new();
    let mut failed = 0;
    for seed in seeds(4000) {
        let mut rng = Rng(seed.wrapping_mul(0xD1342543DE82EF95) + 7);
        let size = Size { depth: 1 + rng.n(4), faces: 1 + rng.n(30), brushes: 1 + rng.n(10), models: 1 + rng.n(3) };
        let mut m = make(&mut rng, &size);
        let mut s = settings(&mut rng);
        s.developer = 1;
        light(&mut rng, &mut m, &s);
        let mut cut = None;
        for _ in 0..1 + rng.n(2) {
            let last = |m: &Map, lump: usize| (m.count(lump) as usize).max(1) - 1;
            let mut r = |m: &Map, lump: usize| Rng(seed ^ rng.u() as u64).n((m.count(lump) as usize).max(1));
            let (side, brush, effect, triangle, model, leaf, node) = (r(&m, SIDES), r(&m, BRUSHES), r(&m, EFFECTS), r(&m, TRIANGLES), r(&m, MODELS), r(&m, LEAFS), r(&m, NODES));
            let (leafface, leafbrush, face) = (r(&m, LEAFFACES), r(&m, LEAFBRUSHES), r(&m, FACES));
            // a value past the end, far past it, or negative
            let bad = |rng: &mut Rng, m: &Map, lump: usize| { let n = m.count(lump); rng.pick(&[n, n + 1, n + 100000, -1, -70000]) };
            let present = |m: &Map, lump: usize| m.count(lump) > 0;
            match rng.n(37) {
                0 if present(&m, SIDES) => { let v = bad(&mut rng, &m, PLANES); m.set(SIDES, side, 0, v) }
                1 if present(&m, SIDES) => { let v = bad(&mut rng, &m, TEXTURES); m.set(SIDES, side, 4, v) }
                2 => { let v = bad(&mut rng, &m, SIDES); m.set(BRUSHES, brush, 0, v) }
                3 => { let v = m.count(SIDES) + 1; m.set(BRUSHES, brush, 4, v) }
                4 => { let v = bad(&mut rng, &m, TEXTURES); m.set(BRUSHES, brush, 8, v) }
                5 if present(&m, EFFECTS) => { let v = bad(&mut rng, &m, BRUSHES); m.set(EFFECTS, effect, 64, v) }
                6 | 7 if present(&m, TRIANGLES) => { let v = bad(&mut rng, &m, VERTICES); m.set(TRIANGLES, triangle, 0, v) }
                8 => m.set(FACES, face, 8, rng.pick(&[0, 5, -1, 1000])),
                // faces the C leaves without a texture: only it may not be in a model
                9 => {
                    let f = last(&m, FACES);
                    let v = bad(&mut rng, &m, TEXTURES);
                    m.set(FACES, f, 0, v);
                    let l = last(&m, MODELS);
                    let n = m.at(MODELS, l, 28).max(1) - 1;
                    m.set(MODELS, l, 28, n);
                }
                10 => { let v = bad(&mut rng, &m, EFFECTS); m.set(FACES, face, 4, v) }
                11 | 12 => { let v = bad(&mut rng, &m, LIGHTMAPS); m.set(FACES, face, 28, v) }
                13 => { let v = bad(&mut rng, &m, VERTICES); m.set(FACES, face, 12, v) }
                14 => { let v = m.count(VERTICES) + 1; m.set(FACES, face, 16, v) }
                15 => { let v = bad(&mut rng, &m, TRIANGLES); m.set(FACES, face, 20, v) }
                16 => { let v = m.at(FACES, face, 24); m.set(FACES, face, 24, v + 1) }
                17 => { let v = m.count(TRIANGLES) + 3; m.set(FACES, face, 24, v - v % 3) }
                18 => m.set(FACES, face, 96, rng.pick(&[0, 1, 2, 4, 6, -3, 1001])),
                19 => m.set(FACES, face, 100, rng.pick(&[0, 1, 2, 4, 6, -3, 1001])),
                20 => { let v = bad(&mut rng, &m, FACES); m.set(MODELS, model, 24, v) }
                21 => { let v = m.count(FACES) + 1; m.set(MODELS, model, 28, v) }
                22 => { let v = bad(&mut rng, &m, BRUSHES); m.set(MODELS, model, 32, v) }
                23 => { let v = m.count(BRUSHES) + 1; m.set(MODELS, model, 36, v) }
                24 => { let v = bad(&mut rng, &m, LEAFFACES); m.set(LEAFS, leaf, 32, v) }
                25 => { let v = m.count(LEAFFACES) + 1; m.set(LEAFS, leaf, 36, v) }
                26 => { let v = bad(&mut rng, &m, LEAFBRUSHES); m.set(LEAFS, leaf, 40, v) }
                27 => { let v = m.count(LEAFBRUSHES) + 1; m.set(LEAFS, leaf, 44, v) }
                28 if present(&m, LEAFFACES) => { let v = bad(&mut rng, &m, FACES); m.set(LEAFFACES, leafface, 0, v) }
                29 if present(&m, LEAFBRUSHES) => { let v = bad(&mut rng, &m, BRUSHES); m.set(LEAFBRUSHES, leafbrush, 0, v) }
                30 => { let v = bad(&mut rng, &m, PLANES); m.set(NODES, node, 0, v) }
                31 => { let v = rng.pick(&[m.count(NODES), m.count(NODES) + 9, -m.count(LEAFS) - 1, i32::MIN + 1]); m.set(NODES, node, 4 + 4 * rng.n(2), v) }
                // one byte, or a record, too little
                32 | 33 => {
                    let lump = 1 + rng.n(16);
                    let n = m.lumps[lump].len();
                    if lump == PVS && rng.chance(2) {
                        m.lumps[lump].truncate(1 + rng.n(8));
                    } else if lump != LIGHTGRID || rng.chance(2) {
                        m.lumps[lump].truncate(n.saturating_sub(rng.pick(&[1, 2, 3])));
                    }
                }
                34 => {
                    let lump = rng.pick(&[NODES, PVS, TEXTURES, PLANES, BRUSHES, LEAFS, FACES, LIGHTMAPS, VERTICES]);
                    // (without vertices the C still copies those of the faces)
                    m.lumps[lump].clear();
                }
                35 => cut = Some(rng.unit()),
                36 if m.lumps[PVS].len() >= 8 => {
                    let v = i32::from_le_bytes(m.lumps[PVS][..4].try_into().unwrap());
                    let bytes = i32::from_le_bytes(m.lumps[PVS][4..8].try_into().unwrap());
                    if rng.chance(2) {
                        m.lumps[PVS][..4].copy_from_slice(&(bytes * 8 + 1).to_le_bytes());
                    } else {
                        m.lumps[PVS][4..8].copy_from_slice(&(bytes + v * 20 + 64).to_le_bytes());
                    }
                }
                _ => m.version = rng.pick(&[0, 45, 49, 1_000_000, m.version]),
            }
        }
        // what damages the C: a face with no texture in a model
        let usable = (0..m.count(FACES) as usize).all(|f| (0..m.count(TEXTURES)).contains(&m.at(FACES, f, 0)) && [1, 2, 3, 4].contains(&m.at(FACES, f, 8)));
        if !usable {
            for i in 0..m.count(MODELS) as usize {
                let (first, n) = (m.at(MODELS, i, 24).max(0), m.at(MODELS, i, 28));
                let fine = (first..first.saturating_add(n).min(m.count(FACES))).take_while(|&f| (0..m.count(TEXTURES)).contains(&m.at(FACES, f as usize, 0)) && [1, 2, 3, 4].contains(&m.at(FACES, f as usize, 8))).count();
                if first + n <= m.count(FACES) {
                    m.set(MODELS, i, 28, fine as i32);
                }
            }
        }
        let mut file = m.file(&mut rng);
        if let Some(cut) = cut {
            let n = (file.len() as f32 * cut * cut) as usize;
            file.truncate(if n < 400 { n & 255 } else { n });
        }
        // no models: the C reads the bounds of one that isn't there
        if m.count(MODELS) == 0 {
            continue;
        }
        let c = compare(&file, &s, &format!("seed {seed}"));
        failed += !c.ok as usize;
        for line in c.log.lines().filter(|l| l.contains("Mod_") || l.contains("Host_Error")) {
            let kind: String = line.chars().filter(|c| !c.is_ascii_digit() && *c != '-').collect::<String>().split(['"', '%']).step_by(2).collect();
            *messages.entry(kind.chars().take(110).collect()).or_default() += 1;
        }
    }
    println!("{failed} ended in Host_Error; {} kinds of messages", messages.len());
    for (m, n) in &messages {
        println!("{n:6} {m}");
    }
    // all that these maps can cause
    for expected in [
        "smaller than its header", "wrong version number", "starts outside the file", "ends outside the file",
        "LoadPlanes: funny lump size", "LoadBrushSides: funny", "LoadBrushSides: invalid planeindex", "LoadBrushSides: invalid textureindex",
        "LoadBrushes: funny", "LoadBrushes: invalid brushside range", "LoadBrushes: invalid textureindex", "LoadEffects: funny", "LoadEffects: invalid brushindex",
        "LoadVertices: funny", "LoadTriangles: funny", "LoadTriangles: invalid vertexindex", "has triangles but no vertexes", "LoadLightmaps: funny", "LoadFaces: funny",
        "unknown face type", "invalid textureindex", "invalid effectindex", "invalid lightmapindex", "not a multiple of", "invalid vertex range", "invalid element range",
        "invalid patchsize", "FLARE not supported", "invalid elements", "has no vertices", "has no triangles", "curve subdivided", "curve became",
        "LoadModels: funny", "invalid face range", "invalid brush range", "LoadLeafBrushes: funny", "invalid brush index", "LoadLeafFaces: funny", "invalid face index",
        "LoadLeafs: funny", "invalid leafsurface range", "invalid leafbrush range", "LoadNodes: funny", "missing BSP tree", "LoadNodes: invalid planeindex",
        "invalid child node", "invalid child leaf", "LoadLightGrid: funny", "invalid lightgrid lump size", "calculated lightgrid size", "LoadPVS: funny", "LoadPVS: (chainlength", "lump too small",
    ] {
        assert!(messages.keys().any(|m| m.contains(expected)), "nothing caused: {expected}");
    }
}

/// Files that the C can't cope with (it reads and writes out of bounds, or doesn't end). The Rust has to end in
/// Host_Error or load something consistent: the dump checks every pointer, and the memory has guard bytes.
#[test]
fn damaged() {
    let (mut ok, mut errors) = (0, std::collections::BTreeMap::<String, usize>::new());
    for seed in seeds(6000) {
        let mut rng = Rng(seed.wrapping_mul(0xA0761D6478BD642F) + 3);
        let size = Size { depth: 1 + rng.n(4), faces: rng.n(20), brushes: rng.n(8), models: rng.n(3) };
        let mut m = make(&mut rng, &size);
        if m.lumps[LIGHTMAPS].len() > RECORD[LIGHTMAPS] * 3 {
            m.lumps[LIGHTMAPS].truncate(RECORD[LIGHTMAPS] * 3);
        }
        let mut s = settings(&mut rng);
        light(&mut rng, &mut m, &s);
        s.deluxemapping = rng.chance(3) as c_int;
        if rng.chance(3) {
            s.externals = rng.n(5) as c_int;
            let mut side = || rng.pick(&[1, 3, 64, 100, 128, 200]);
            (s.externalwidth, s.externalheight, s.lastwidth, s.lastheight) = (side(), side(), side(), side());
            m.lumps[LIGHTMAPS].clear();
        }
        if rng.chance(10) {
            s.cellsize = rng.pick(&[[1e-3; 3], [0.0; 3], [-64.0; 3], [f32::NAN; 3], [1e30; 3], [0.4, 0.4, 0.4]]);
        }
        const NASTY: [i32; 16] = [0, 1, 2, 3, -1, -2, -3, i32::MAX, i32::MIN, i32::MAX - 2, 0x4000_0000, 0x7FC0_0000, 0x7F80_0000, -0x0080_0000, 65536, 1025];
        for _ in 0..1 + rng.n(3) {
            let lump = 1 + rng.n(16);
            let bytes = &mut m.lumps[lump];
            if bytes.len() < 4 {
                continue;
            }
            for _ in 0..rng.pick(&[1, 1, 1, 5]) {
                let at = rng.n(bytes.len() / 4) * 4;
                // mostly a field near the start, where the ones that matter are
                let old = i32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
                let value = if rng.chance(3) { old.wrapping_add(rng.pick(&[1, -1, 2, 100])) } else if rng.chance(4) { rng.u() as i32 * 2 } else { rng.pick(&NASTY) };
                bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
            }
        }
        let mut file = m.file(&mut rng);
        if rng.chance(6) {
            // the header itself
            let at = 8 + rng.n(36) * 4;
            let value = rng.pick(&NASTY);
            file[at..at + 4].copy_from_slice(&value.to_le_bytes());
        }
        let r = load(R_q3load, &file, &s);
        if r.ok {
            ok += 1;
        } else {
            let line = r.log.lines().last().unwrap_or("").to_string();
            *errors.entry(line.chars().filter(|c| !c.is_ascii_digit() && *c != '-').take(80).collect()).or_default() += 1;
        }
    }
    println!("{ok} loaded, {} kinds of errors", errors.len());
    for (e, n) in &errors {
        println!("{n:6} {e}");
    }
}

/// one long chain of nodes that the C walks by recursion, and one that goes in circles
#[test]
fn odd_trees() {
    let mut rng = Rng(5);
    let mut m = make(&mut rng, &Size { depth: 1, faces: 3, brushes: 2, models: 1 });
    m.lumps[NODES].clear();
    m.lumps[PVS].clear();
    let n = 3000;
    for i in 0..n {
        // the same plane for all: every other child is empty space
        ints(&mut m.lumps[NODES], &[0, if i + 1 == n { -1 } else { i + 1 }, -1, -1024, -1024, -1024, 1024, 1024, 1024]);
    }
    let file = m.file(&mut rng);
    let mut s = DEFAULTS;
    s.portalize = 0;
    assert!(compare(&file, &s, "chain").ok);
    let mut circle = m.clone();
    circle.set(NODES, n as usize - 1, 4, 0);
    let file = circle.file(&mut rng);
    let r = load(R_q3load, &file, &s);
    assert!(!r.ok, "{}", r.log);
    println!("{}", r.log.lines().last().unwrap());
}

/// a map about as large as the larger ones of Xonotic
#[test]
#[ignore]
fn bench() {
    let mut rng = Rng(11);
    let mut m = make(&mut rng, &Size { depth: 14, faces: 20000, brushes: 9000, models: 20 });
    m.lumps[LIGHTMAPS] = (0..RECORD[LIGHTMAPS] * 24).map(|b| (b * 13 ^ b >> 7) as u8).collect();
    for f in 0..m.count(FACES) as usize {
        m.set(FACES, f, 28, (rng.n(12) * 2) as i32);
    }
    let bounds: [f32; 6] = [-1024.0, -1024.0, -1024.0, 1024.0, 1024.0, 1024.0];
    bounds.iter().enumerate().for_each(|(i, b)| m.set(MODELS, 0, i * 4, b.to_bits() as i32));
    let mut s = DEFAULTS;
    s.cellsize = [32.0, 32.0, 32.0];
    let n = gridcells(&m, s.cellsize) * 8;
    m.lumps[LIGHTGRID] = (0..n).map(|_| rng.u() as u8).collect();
    let full = m.file(&mut rng);
    println!("{} MB", full.len() >> 20);
    let mut run = |what: &str, m: &Map, s: &Settings| {
        let file = m.file(&mut rng);
        compare(&file, s, what);
        let s = Settings { dump: 0, ..s.clone() };
        let (mut c, mut r) = (f64::MAX, f64::MAX);
        for _ in 0..7 {
            c = c.min(load(C_q3load, &file, &s).seconds);
            r = r.min(load(R_q3load, &file, &s).seconds);
        }
        println!("{what:28} C {:8.2} ms  Rust {:8.2} ms  {:.2}x", c * 1e3, r * 1e3, c / r);
    };
    run("all", &m, &s);
    run("sRGB lightmaps", &m, &Settings { srgblightmaps: 1, srgb: 1, ..s.clone() });
    run("dedicated", &m, &Settings { dedicated: 1, ..s.clone() });
    run("without portals", &m, &Settings { portalize: 0, ..s.clone() });
    // one part at a time: the others empty where that's allowed
    let small = make(&mut Rng(3), &Size { depth: 1, faces: 1, brushes: 1, models: 1 });
    let mut only = |what: &str, lumps: &[usize], portalize: c_int| {
        let mut o = small.clone();
        o.version = m.version;
        o.lumps[LIGHTGRID].clear();
        o.lumps[LIGHTMAPS].clear();
        for &l in lumps {
            o.lumps[l] = m.lumps[l].clone();
        }
        if lumps.contains(&LIGHTGRID) {
            (0..6).for_each(|i| o.set(MODELS, 0, i * 4, m.at(MODELS, 0, i * 4)));
        }
        run(what, &o, &Settings { portalize, ..s.clone() });
    };
    only("planes, sides, brushes", &[TEXTURES, PLANES, SIDES, BRUSHES], 0);
    only("vertices, triangles, faces", &[TEXTURES, EFFECTS, VERTICES, TRIANGLES, FACES], 0);
    only("lightmaps", &[LIGHTMAPS], 0);
    only("light grid", &[LIGHTGRID], 0);
    let tree = [TEXTURES, EFFECTS, PLANES, SIDES, BRUSHES, VERTICES, TRIANGLES, FACES, LEAFFACES, LEAFBRUSHES, LEAFS, NODES, PVS];
    only("tree and the above", &tree, 0);
    only("tree and portals", &tree, 1);
}
