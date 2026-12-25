// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Spawning of particles: src/particles against cl_particles.c. The whole file runs twice, as the original C and with
//! the Rust linked in (difftest/particles_spawn.rs): loading effectinfo.txt (random files, whole and damaged), the
//! particle font, and long random series of effects, trails, explosions, rain, decals and single particles with random
//! settings, on a list with holes in it. Compared after every step: every byte of every particle, the slots, the
//! messages, the next rand() and a log of all calls into the engine (traces, contents, lights, decals, stains,
//! textures) with their arguments.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, CStr, CString};
use xrs::sys::particle_t;

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Log {
    kind: c_int,
    i: [c_int; 7],
    f: [f32; 20],
}

#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Op {
    op: c_int,
    i: [c_int; 8],
    seed: u32,
    a: [f32; 3],
    b: [f32; 3],
    c: [f32; 3],
    d: [f32; 3],
    f: [f32; 24],
}

#[repr(C)]
struct Raw {
    particles: *const particle_t,
    log: *const Log,
    text: *const c_char,
    names: *const [c_char; 64],
    num: c_int,
    free: c_int,
    max: c_int,
    nlog: c_int,
    next: c_int,
    numlights: c_int,
    trail: f32,
    tex: [[f32; 5]; 256],
}

macro_rules! sides {
    ($($name:ident: fn($($a:ident: $t:ty),*) $(-> $r:ty)?;)*) => {
        mod c { use super::*; extern "C" { $(#[link_name = concat!("C_", stringify!($name))] pub fn $name($($a: $t),*) $(-> $r)?;)* } }
        mod r { use super::*; extern "C" { $(#[link_name = concat!("R_", stringify!($name))] pub fn $name($($a: $t),*) $(-> $r)?;)* } }
    };
}
sides! {
    ps_init: fn(palette: *const u8);
    ps_cvar: fn(name: *const c_char, value: *const c_char) -> c_int;
    ps_file: fn(k: c_int, name: *const c_char, data: *const u8, len: c_int);
    ps_world: fn(i: *const c_int, f: *const f32, time: f64, oldtime: f64, allow: u32);
    ps_load: fn(start: c_int, font: c_int, beam: c_int, seed: u32, r: *mut Raw);
    ps_index: fn(name: *const c_char) -> c_int;
    ps_call: fn(o: *const Op, trail: f32, r: *mut Raw);
    ps_bench: fn(o: *const Op, n: c_int, rounds: c_int) -> f64;
}

/// the port's functions the C glue calls, so the linker keeps them
#[used]
static KEEP: [unsafe extern "C" fn(&xrs::particles::Env, &xrs::particles::Spawn); 1] = [xrs::particles::xrs_particle_effect];

/// the tests share the C side's globals and rand(): one at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static INIT: std::sync::Once = std::sync::Once::new();
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    INIT.call_once(|| {
        let palette: Vec<u8> = (0..768u32).map(|i| (i.wrapping_mul(2654435761) >> 13) as u8).collect();
        unsafe {
            c::ps_init(palette.as_ptr());
            r::ps_init(palette.as_ptr());
        }
    });
    guard
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 32) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        (self.u() >> 8) % n
    }
    fn i(&mut self, a: c_int, b: c_int) -> c_int {
        a + self.n((b - a) as u32) as c_int
    }
    fn f(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * (self.u() as f32 / 4294967296.0)
    }
    fn chance(&mut self, n: u32) -> bool {
        self.n(n) == 0
    }
    fn v(&mut self, s: f32) -> [f32; 3] {
        [self.f(-s, s), self.f(-s, s), self.f(-s, s)]
    }
    fn pick<T: Copy>(&mut self, a: &[T]) -> T {
        a[self.n(a.len() as u32) as usize]
    }
}

fn cvar(name: &str, value: &str) {
    let (n, v) = (CString::new(name).unwrap(), CString::new(value).unwrap());
    unsafe {
        assert_eq!(c::ps_cvar(n.as_ptr(), v.as_ptr()), 1, "{name}");
        assert_eq!(r::ps_cvar(n.as_ptr(), v.as_ptr()), 1, "{name}");
    }
}

const DEFAULTS: &[(&str, &str)] = &[
    ("cl_particles", "1"), ("cl_particles_quality", "1"), ("cl_particles_alpha", "1"), ("cl_particles_size", "1"), ("cl_particles_quake", "0"), ("cl_particles_blood", "1"),
    ("cl_particles_blood_alpha", "1"), ("cl_particles_blood_bloodhack", "1"), ("cl_particles_bulletimpacts", "1"), ("cl_particles_explosions_sparks", "1"), ("cl_particles_explosions_shell", "0"),
    ("cl_particles_rain", "1"), ("cl_particles_snow", "1"), ("cl_particles_smoke", "1"), ("cl_particles_smoke_alpha", "0.5"), ("cl_particles_smoke_alphafade", "0.55"), ("cl_particles_sparks", "1"),
    ("cl_particles_bubbles", "1"), ("cl_particles_forcetraileffects", "0"), ("cl_decals", "1"), ("cl_decals_newsystem_immediatebloodstain", "2"), ("cl_decals_newsystem_intensitymultiplier", "2"), ("cl_decals_newsystem_bloodsmears", "1"),
];

fn defaults() {
    DEFAULTS.iter().for_each(|(n, v)| cvar(n, v));
}

fn random_cvars(g: &mut Rng) {
    defaults();
    for (name, default) in DEFAULTS {
        if !g.chance(5) {
            continue;
        }
        let v = match *name {
            "cl_particles_quality" => g.pick(&["0.25", "0.5", "0.77", "2", "3.3", "0"]),
            "cl_particles_quake" | "cl_decals_newsystem_immediatebloodstain" => g.pick(&["0", "1", "2"]),
            _ if default.contains('.') || name.ends_with("alpha") || name.ends_with("size") => g.pick(&["0", "0.3", "1", "1.7"]),
            _ => g.pick(&["0", "1"]),
        };
        cvar(name, v);
    }
}

fn file(k: c_int, name: &str, data: Option<&[u8]>) {
    let n = CString::new(name).unwrap();
    let (p, len) = data.map_or((std::ptr::null(), 0), |d| (d.as_ptr(), d.len() as c_int));
    unsafe {
        c::ps_file(k, n.as_ptr(), p, len);
        r::ps_file(k, n.as_ptr(), p, len);
    }
}

/// the bits of a float; which NaN it is is up to the compiler
fn bits(f: f32) -> u32 {
    if f.is_nan() { 0x7fc00000 } else { f.to_bits() }
}

/// messages without line numbers of the source file
fn text(p: *const c_char) -> String {
    let s = String::from_utf8_lossy(unsafe { CStr::from_ptr(p) }.to_bytes()).into_owned();
    let mut out = String::new();
    for line in s.split_inclusive('\n') {
        match line.find(": src string unterminated") {
            Some(i) => {
                let j = line[..i].rfind(':').unwrap();
                out += &line[..j];
                out += &line[i..];
            }
            None => out += line,
        }
    }
    out
}

/// what the compared runs did, so a test can say it did something
#[derive(Default)]
struct Seen {
    particles: usize,
    kinds: [usize; 32],
}

fn compare(what: &dyn Fn() -> String, a: &Raw, b: &Raw, seen: &mut Seen) {
    unsafe {
        let (la, lb) = (std::slice::from_raw_parts(a.log.cast::<Log>(), if a.nlog == 0 { 0 } else { a.nlog as usize }), std::slice::from_raw_parts(b.log, b.nlog as usize));
        for (k, (x, y)) in la.iter().zip(lb).enumerate() {
            assert!((x.kind, x.i, x.f.map(bits)) == (y.kind, y.i, y.f.map(bits)), "{}: call {k}\nC {x:?}\nR {y:?}", what());
            seen.kinds[x.kind as usize] += 1;
        }
        assert_eq!(a.nlog, b.nlog, "{}: calls", what());
        assert_eq!(text(a.text), text(b.text), "{}", what());
        assert_eq!((a.num, a.free, a.max), (b.num, b.free, b.max), "{}: slots", what());
        const WORDS: usize = std::mem::size_of::<particle_t>() / 4;
        let words = |p: *const particle_t, n: c_int| std::slice::from_raw_parts(p.cast::<[u32; WORDS]>(), n as usize);
        for (k, (x, y)) in words(a.particles, a.num).iter().zip(words(b.particles, b.num)).enumerate() {
            if x != y && x.map(|w| bits(f32::from_bits(w))) != y.map(|w| bits(f32::from_bits(w))) {
                let w = (0..WORDS).find(|&w| x[w] != y[w]).unwrap();
                panic!("{}: particle {k} byte {}: C {:x} {} R {:x} {}", what(), w * 4, x[w], f32::from_bits(x[w]), y[w], f32::from_bits(y[w]));
            }
        }
        seen.particles += a.num as usize;
        assert_eq!((a.next, a.numlights, bits(a.trail)), (b.next, b.numlights, bits(b.trail)), "{}: rand, lights, trail_time", what());
        for k in 0..256 {
            assert_eq!(a.tex[k].map(bits), b.tex[k].map(bits), "{}: texture {k}", what());
        }
    }
}

/// loads effects and font on both sides
fn load(g: &mut Rng, start: bool, font: bool, beam: bool, seen: &mut Seen) {
    let mut a: Raw = unsafe { std::mem::zeroed() };
    let mut b: Raw = unsafe { std::mem::zeroed() };
    let seed = g.u();
    unsafe {
        c::ps_load(start as c_int, font as c_int, beam as c_int, seed, &mut a);
        r::ps_load(start as c_int, font as c_int, beam as c_int, seed, &mut b);
        compare(&|| "load".into(), &a, &b, seen);
        let names = |r: &Raw| std::slice::from_raw_parts(r.names, 4096);
        for (k, (x, y)) in names(&a).iter().zip(names(&b)).enumerate() {
            assert_eq!(CStr::from_ptr(x.as_ptr()), CStr::from_ptr(y.as_ptr()), "name {k}");
        }
    }
}

fn world(g: &mut Rng, room: c_int) {
    let i = [g.pick(&[0, 0, 5, 8, 16]), g.chance(3) as c_int, !g.chance(6) as c_int, g.pick(&[0, 3, 254, 255, 256]), g.n(2) as c_int, room];
    let f = [-900.0, -900.0, g.pick(&[-900.0, 100.0]), 900.0, 900.0, 900.0, g.pick(&[800.0, 0.0])];
    let time = g.pick(&[0.0, 12.3, 5000.7]) + g.f(0.0, 1.0) as f64;
    let old = time - g.pick(&[0.0, 0.007, 0.016, 0.3]);
    let allow = g.u();
    unsafe {
        c::ps_world(i.as_ptr(), f.as_ptr(), time, old, allow);
        r::ps_world(i.as_ptr(), f.as_ptr(), time, old, allow);
    }
}

const STANDARD: &[&str] = &["TE_GUNSHOT", "TE_GUNSHOTQUAD", "TE_SPIKE", "TE_EXPLOSION", "TE_BLOOD", "TR_ROCKET", "TR_GRENADE", "TR_BLOOD", "TR_VORESPIKE", "TR_NEXUIZPLASMA", "SVC_PARTICLE", "EF_FLAME"];
const TYPES: &[&str] = &["alphastatic", "static", "spark", "beam", "rain", "raindecal", "snow", "bubble", "blood", "smoke", "decal", "entityparticle"];

fn number(g: &mut Rng, s: f32) -> String {
    match g.n(6) {
        0 => "0".into(),
        1 => format!("{}", g.i(-(s as c_int) - 1, s as c_int + 2)),
        2 => format!("{:e}", g.f(0.0, s)),
        _ => {
            let low = if g.chance(3) { -s } else { 0.0 };
            format!("{:.3}", g.f(low, s))
        }
    }
}

/// a file of random effects, names repeated and from a few files so that later ones add to earlier ones
fn effectinfo(g: &mut Rng, entries: u32) -> String {
    let mut s = String::from("// comment\r\n\n");
    for _ in 0..entries {
        match g.n(5) {
            0 => s += &format!("effect {}\n", g.pick(STANDARD)),
            1 => s += &format!("effect TR_X{}\n", g.n(8)),
            _ => s += &format!("effect fx{}\n", g.n(30)),
        }
        if g.chance(25) {
            continue;
        }
        if !g.chance(8) {
            s += &format!("type {}\n", if g.chance(4) { "decal" } else { g.pick(TYPES) });
        }
        for _ in 0..g.n(16) {
            let words = |g: &mut Rng, name: &str, n: usize, scale: f32| {
                let mut l = name.to_string();
                (0..n).for_each(|_| l += &format!(" {}", number(g, scale)));
                l
            };
            let line = match g.n(42) {
                0 => words(g, "countabsolute", 1, 6.0),
                1 | 2 => words(g, "count", 1, 4.0),
                3 => format!("blend {}", g.pick(&["alpha", "add", "invmod", "what"])),
                4 => format!("orientation {}", g.pick(&["billboard", "spark", "oriented", "beam", "what"])),
                5 => format!("color 0x{:x} {}", g.n(1 << 24), g.n(1 << 24)),
                6..=8 => {
                    let t = g.i(0, 250);
                    format!("tex {t} {}", t + g.i(0, 6))
                }
                9 => words(g, "size", 2, 20.0),
                10 => words(g, "sizeincrease", 1, 10.0),
                11 => words(g, "alpha", 3, 400.0),
                12 => words(g, "time", 2, 5.0),
                13 => words(g, "gravity", 1, 2.0),
                14 => words(g, "bounce", 1, 2.0),
                15 => words(g, "airfriction", 1, 5.0),
                16 => words(g, "liquidfriction", 1, 5.0),
                17 => words(g, "originoffset", 3, 10.0),
                18 => words(g, "relativeoriginoffset", 3, 10.0),
                19 => words(g, "velocityoffset", 3, 50.0),
                20 => words(g, "relativevelocityoffset", 3, 50.0),
                21 | 22 => words(g, "originjitter", 3, 20.0),
                23 | 24 => words(g, "velocityjitter", 3, 200.0),
                25 => words(g, "velocitymultiplier", 1, 2.0),
                26 => words(g, "lightradius", 1, 300.0),
                27 => words(g, "lightradiusfade", 1, 600.0),
                28 => words(g, "lighttime", 1, 3.0),
                29 => words(g, "lightcolor", 3, 4.0),
                30 => format!("{} {}", g.pick(&["lightshadow", "lightcubemapnum"]), g.i(-1, 4)),
                31 => format!("lightcorona {} {}", g.i(0, 3), g.i(0, 3)),
                32 => g.pick(&["underwater", "notunderwater"]).to_string(),
                33 => words(g, "trailspacing", 1, 40.0),
                34 => words(g, "stretchfactor", 1, 3.0),
                35 => format!("staincolor 0x{:x} 0x{:x}", g.n(1 << 24), g.n(1 << 24)),
                36 => words(g, "stainalpha", 2, 2.0),
                37 => words(g, "stainsize", 2, 10.0),
                38 => {
                    let t = g.i(-2, 250);
                    format!("staintex {t} {}", t + g.i(0, 6))
                }
                39 => "stainless".into(),
                40 => words(g, "rotate", 4, 360.0),
                _ => "forcenearest".into(),
            };
            s += &line;
            s += g.pick(&["\n", "\n", "\r\n", " // x\n", "\n\n", "\n\t"]);
        }
    }
    s
}

/// Makes an effects file wrong in a few places. Texture numbers stay as they are: the C reads outside its table.
fn damage(g: &mut Rng, s: String) -> Vec<u8> {
    let mut out = Vec::new();
    let often = g.pick(&[30, 300]);
    for line in s.split_inclusive('\n') {
        let mut l = line.as_bytes().to_vec();
        if !line.trim_start().starts_with("tex") && !line.trim_start().starts_with("staintex") && g.chance(often) {
            let at = g.n(l.len() as u32) as usize;
            match g.n(8) {
                0 => l[at] = g.pick(b"\"\\/ \t\n;{}9ax.-'"),
                1 => l.insert(at, g.pick(b"\"\\/ \t\n;{}9ax.-'")),
                2 => l.truncate(at),
                3 => l = vec![b'q'; g.pick(&[63, 64, 200, 1023, 1024, 5000])],
                4 => l = [&b"effect "[..], &vec![b'n'; g.pick(&[62, 63, 64, 200, 1500])], b"\n"].concat(),
                5 => l = (0..g.n(20)).flat_map(|_| b"word ".to_vec()).chain(*b"\n").collect(),
                6 => l = g.pick(&[&b"effect \"\"\n"[..], b"effect\n", b"effect a b\n", b"type nonsense\n", b"\"\" 1\n", b"\"size\" \"3\" 4\n"]).to_vec(),
                _ => l[at] = 128 + g.n(128) as u8,
            }
        }
        out.extend(l);
    }
    out
}

fn random_files(g: &mut Rng, broken: bool) {
    let n = g.pick(&[5, 40, 150]);
    for (k, name) in ["effectinfo.txt", "maps/test_effectinfo.txt"].iter().enumerate() {
        let s = effectinfo(g, if k == 0 { n } else { 10 });
        let s = if broken { damage(g, s) } else { s.into_bytes() };
        let there = !g.chance(4);
        file(k as c_int, name, there.then_some(&s[..]));
    }
}

fn spawn_op(g: &mut Rng) -> Op {
    let mut o = Op { op: g.pick(&[0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 2, 2, 3, 4, 5, 6, 6, 7, 8, 9, 10, 11, 11, 11]), i: [0; 8], seed: g.u(), a: g.v(800.0), b: [0.0; 3], c: [0.0; 3], d: [0.0; 3], f: [0.0; 24] };
    o.f.iter_mut().for_each(|f| *f = g.f(0.0, 1.0));
    let color = |g: &mut Rng| g.n(1 << 24) as c_int;
    match o.op {
        0 | 1 => {
            // one point, a small box, or a line; the same velocity or a range
            let s = g.pick(&[0.0, 0.0, 10.0, 200.0]);
            o.b = std::array::from_fn(|k| o.a[k] + if s == 0.0 { 0.0 } else { g.f(-s, s) });
            if g.chance(8) {
                (o.b[0], o.b[1]) = (o.a[0], o.a[1]);
            }
            o.c = if g.chance(4) { [0.0; 3] } else { g.v(300.0) };
            o.d = if g.chance(2) { o.c } else { g.v(300.0) };
            o.i = [if g.chance(2) { g.i(0, 36) } else { g.i(1, 80) }, g.n(2) as c_int, g.n(2) as c_int, g.i(0, 256), g.n(2) as c_int, !g.chance(6) as c_int, g.chance(2) as c_int, 0];
            if o.op == 1 && g.chance(3) {
                o.i[0] = 35;
                o.i[3] = g.pick(&[73, 225, 0]);
            }
            o.f[0] = g.pick(&[1.0, 1.0, 0.0, 0.5, 5.0, 20.0, 1024.0, -1.0]);
            o.f[1] = if g.chance(2) { 1.0 } else { g.f(0.0, 1.0) };
            // QuakeC and the network can bring anything
            if g.chance(25) {
                let v = g.pick(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1e30, 1e-30]);
                let k = g.n(3) as usize;
                match g.n(4) {
                    0 => o.a[k] = v,
                    1 => o.b[k] = v,
                    2 => o.c[k] = v,
                    _ => (o.c[k], o.d[k]) = (v, v),
                }
            }
        }
        2 => {
            (o.b, o.c) = (g.v(500.0), g.v(500.0));
            let stain = [-1, color(g)];
            o.i = [g.i(0, 14), if g.chance(8) { -1 } else { color(g) }, color(g), g.i(0, 256), g.i(0, 128), g.pick(&stain), g.pick(&stain), g.pick(&[-2, -1, 3, 200])];
            for k in 0..16 {
                o.f[k] = g.f(-1.0, 10.0);
            }
            o.f[2] = g.f(0.0, 400.0);
            o.f[8] = g.pick(&[0.0, 5.0]);
            o.f[9] = g.pick(&[0.0, 50.0]);
            o.f[10] = g.pick(&[0.0, 1.5]);
        }
        4 => {
            let start = g.i(0, 256);
            o.i = [start, g.i(1, 257 - start), 0, 0, 0, 0, 0, 0];
        }
        5 | 6 => {
            o.b = std::array::from_fn(|k| o.a[k] + if g.chance(5) { 0.0 } else { g.f(0.0, 300.0) });
            o.c = if g.chance(6) { [10.0, 5.0, 0.0] } else { g.v(400.0) };
            o.i = [g.pick(&[0, 1, 10, 100]), g.i(0, 253), g.n(3) as c_int, 0, 0, 0, 0, 0];
            o.f[0] = g.pick(&[0.0, 1.0]);
            o.f[1] = g.pick(&[0.0, 30.0]);
        }
        8 | 9 => {
            let v = g.v(1.0);
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            o.b = v.map(|x| x / l);
            o.i = [g.i(0, 256), color(g), color(g), g.i(0, 256), 0, 0, 0, 0];
            o.f[0] = g.f(1.0, 30.0);
            o.f[1] = g.f(0.0, 300.0);
            o.f[2] = g.pick(&[6.0, 50.0]);
        }
        10 => {
            (o.b, o.c) = (g.v(500.0), g.v(500.0));
            o.i = [g.i(0, 14), color(g), color(g), 0, 0, 0, 0, 0];
            (o.f[0], o.f[5]) = (g.f(1.0, 5.0), g.f(0.1, 2.0));
        }
        11 => o.f[0] = g.pick(&[0.0, 0.01, 0.016, 0.4, 3.0]),
        _ => {}
    }
    o
}

fn run(g: &mut Rng, steps: u32, seen: &mut Seen) {
    let mut trail = 0.0;
    for step in 0..steps {
        if g.chance(12) {
            random_cvars(g);
        }
        if step == 0 || g.chance(12) {
            let room = if step == 0 || g.chance(6) { g.pick(&[60, 700, 3000]) } else { 0 };
            world(g, room);
        }
        let o = spawn_op(g);
        if g.chance(6) {
            trail = g.f(-20.0, 20.0);
        }
        let mut a: Raw = unsafe { std::mem::zeroed() };
        let mut b: Raw = unsafe { std::mem::zeroed() };
        unsafe {
            c::ps_call(&o, trail, &mut a);
            r::ps_call(&o, trail, &mut b);
        }
        compare(&|| format!("step {step} {o:?}"), &a, &b, seen);
        trail = a.trail;
    }
}

/// number of files and series: more with XRS_FUZZ
fn rounds(n: u64) -> u64 {
    n * std::env::var("XRS_FUZZ").ok().and_then(|s| s.parse().ok()).unwrap_or(1)
}

/// every kind of call must have happened often
fn enough(seen: &Seen, kinds: &[usize]) {
    println!("{} particles, calls {:?}", seen.particles, seen.kinds);
    assert!(seen.particles > 10000);
    kinds.iter().for_each(|&k| assert!(seen.kinds[k] > 100, "call {k}: {}", seen.kinds[k]));
}

#[test]
fn effects() {
    let _s = serial();
    let mut seen = Seen::default();
    for seed in 0..rounds(150) {
        let g = &mut Rng(seed * 7919 + 1);
        random_files(g, false);
        load(g, false, false, false, &mut seen);
        run(g, 150, &mut seen);
    }
    enough(&seen, &[1, 2, 3, 4, 5, 6, 7, 8, 30]);
}

#[test]
fn damaged_effects() {
    let _s = serial();
    let mut seen = Seen::default();
    for seed in 0..rounds(300) {
        let g = &mut Rng(seed * 104729 + 5);
        random_files(g, true);
        load(g, false, false, false, &mut seen);
        run(g, 40, &mut seen);
    }
    enough(&seen, &[1, 2, 4, 5]);
}

/// no effectinfo.txt: everything is built in
#[test]
fn fallback() {
    let _s = serial();
    let mut seen = Seen::default();
    file(0, "", None);
    file(1, "", None);
    for seed in 0..rounds(150) {
        let g = &mut Rng(seed * 6151 + 3);
        load(g, false, false, false, &mut seen);
        run(g, 150, &mut seen);
    }
    enough(&seen, &[1, 2, 3, 4, 5, 6, 7, 8, 30]);
}

/// more names and effects than there is room for
#[test]
fn full_tables() {
    let _s = serial();
    let mut seen = Seen::default();
    let g = &mut Rng(9);
    for names in [4059, 4060, 4061, 5000, 10] {
        let s: String = (0..9000).map(|i| format!("effect name{}\ncount 1\n", i % names)).collect();
        file(0, "effectinfo.txt", Some(s.as_bytes()));
        file(1, "maps/test_effectinfo.txt", Some(b"effect name3\ncount 2\neffect other\ncount 1\n"));
        load(g, false, false, false, &mut seen);
        for i in (0..5100).step_by(7) {
            let n = CString::new(format!("name{i}")).unwrap();
            unsafe { assert_eq!(c::ps_index(n.as_ptr()), r::ps_index(n.as_ptr()), "{n:?}") };
        }
        for n in ["", "SVC_PARTICLE", "te_gunshot", "TE_GUNSHOT", "other"] {
            let n = CString::new(n).unwrap();
            unsafe { assert_eq!(c::ps_index(n.as_ptr()), r::ps_index(n.as_ptr()), "{n:?}") };
        }
        random_cvars(g);
        run(g, 40, &mut seen);
    }
}

/// the generated textures, texture coordinates and particlefont.txt
#[test]
fn font() {
    let _s = serial();
    let mut seen = Seen::default();
    file(0, "", None);
    file(1, "", None);
    for seed in 0..rounds(40) {
        let g = &mut Rng(seed * 3571 + 11);
        world(g, 0);
        let mut s = String::from("// texnum s1 t1 s2 t2\n");
        for _ in 0..g.n(80) {
            s += &format!("{}", g.i(-2, 260));
            let n = g.pick(&[0, 1, 2, 3, 4, 4, 4, 4, 5, 6]);
            (0..n).for_each(|_| s += &format!(" {}", number(g, 1.0)));
            if g.chance(3) {
                s += &format!(" particles/pic{}", g.n(20));
            }
            if g.chance(40) {
                s += &"long".repeat(g.pick(&[31, 32, 60]));
            }
            s += "\n";
        }
        let s = if g.chance(2) { damage(g, s) } else { s.into_bytes() };
        file(2, "particles/particlefont.txt", (!g.chance(4)).then_some(&s[..]));
        let (font, beam) = (!g.chance(3), g.chance(2));
        load(g, true, font, beam, &mut seen);
    }
    file(2, "", None);
    assert!(seen.kinds[20] > 100 && seen.kinds[21] > 5 && seen.kinds[24] > 10, "{:?}", seen.kinds);
}

/// effects of about the size of Xonotic's: a few entries each of sparks, smoke, a decal, a light
fn fight_effects() -> String {
    let mut s = String::new();
    for (name, spark, smoke, radius) in [("machinegun_impact", 8.0, 2.0, 0.0), ("rocket_explode", 60.0, 24.0, 300.0), ("electro_impact", 30.0, 8.0, 200.0), ("shotgun_impact", 5.0, 1.0, 0.0), ("hagar_explode", 30.0, 10.0, 150.0), ("crylink_impact", 12.0, 4.0, 80.0)] {
        s += &format!("effect {name}\ntype decal\ntex 8 16\nsize 24 24\nalpha 256 256 0\noriginjitter 5 5 5\nlightradius {radius}\nlightradiusfade 600\nlightcolor 4 2 1\n");
        s += &format!("effect {name}\ntype smoke\ncountabsolute {smoke}\nnotunderwater\ntex 0 8\nsize 6 9\nsizeincrease 20\nalpha 100 200 400\ncolor 0x202020 0x404040\nairfriction 3\noriginjitter 8 8 8\nvelocityjitter 80 80 80\nvelocitymultiplier 0.1\n");
        s += &format!("effect {name}\ntype spark\ncount {spark}\ntex 40 41\nsize 1 2\nalpha 200 255 400\ncolor 0xFF8010 0xFFFFA0\ngravity 1\nbounce 1.5\nvelocityjitter 300 300 300\nvelocityoffset 0 0 60\nvelocitymultiplier 0.3\n");
        s += &format!("effect {name}\ntype bubble\nunderwater\ncount 10\ntex 62 63\nsize 1 2\nalpha 128 256 256\n");
    }
    for name in ["TR_ROCKET", "TR_NEXUIZPLASMA", "TR_GRENADE"] {
        s += &format!("effect {name}\nnotunderwater\ntype smoke\ntrailspacing 6\ntex 0 8\nsize 2 3\nsizeincrease 12\nalpha 60 120 200\nvelocityjitter 10 10 10\n");
        s += &format!("effect {name}\nnotunderwater\ntype spark\ntrailspacing 12\ntex 40 41\nsize 1 1\nalpha 100 200 500\nvelocityjitter 40 40 40\n");
    }
    s += "effect blood\ntype blood\ncount 0.5\ntex 24 32\nsize 4 8\nalpha 256 256 128\nairfriction 1\nvelocityjitter 60 60 60\nstaintex 16 24\nstainsize 20 30\n";
    // the rest of the table
    for i in 0..790 {
        s += &format!("effect other{}\ntype static\ncount 1\ntex 0 8\nsize 1 2\nalpha 1 2 3\ncolor 0x808080 0xFFFFFF\nvelocityjitter 1 2 3\n", i / 3);
    }
    s
}

/// cargo test ... -- --ignored --nocapture bench; XRS_EFFECTINFO: a file to use instead
#[test]
#[ignore]
fn bench() {
    let _s = serial();
    let g = &mut Rng(1);
    defaults();
    let s = std::env::var("XRS_EFFECTINFO").map_or_else(|_| fight_effects(), |f| std::fs::read_to_string(f).unwrap());
    file(0, "effectinfo.txt", Some(s.as_bytes()));
    file(1, "", None);
    let time = |f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        f();
        t.elapsed().as_secs_f64()
    };
    let mut raw: Raw = unsafe { std::mem::zeroed() };
    let (mut cb, mut rb) = (f64::MAX, f64::MAX);
    for _ in 0..15 {
        cb = cb.min(time(&mut || unsafe { c::ps_load(0, 1, 1, 1, &mut raw) }));
        rb = rb.min(time(&mut || unsafe { r::ps_load(0, 1, 1, 1, &mut raw) }));
    }
    println!("reading effectinfo.txt: C {:.0} us, Rust {:.0} us, C/Rust {:.2}", cb * 1e6, rb * 1e6, cb / rb);

    let i = [0, 1, 1, 0, 0, 16384];
    let f = [-900.0f32, -900.0, -900.0, 900.0, 900.0, 900.0, 800.0];
    unsafe {
        c::ps_world(i.as_ptr(), f.as_ptr(), 10.0, 9.99, !0);
        r::ps_world(i.as_ptr(), f.as_ptr(), 10.0, 9.99, !0);
    }
    let index = |n: &str| unsafe { c::ps_index(CString::new(n).unwrap().as_ptr()) };
    let mut op = |name: &str, trail: bool, count: f32| {
        let mut o = Op { op: 0, i: [index(name), trail as c_int, trail as c_int, 0, 1, 1, 0, 0], seed: 0, a: g.v(700.0), b: [0.0; 3], c: g.v(100.0), d: [0.0; 3], f: [0.0; 24] };
        o.b = if trail { [o.a[0] + 14.0, o.a[1] + 7.0, o.a[2]] } else { o.a };
        o.d = o.c;
        (o.f[0], o.f[1]) = (count, 1.0);
        o
    };
    let impacts = ["machinegun_impact", "rocket_explode", "electro_impact", "shotgun_impact", "hagar_explode", "crylink_impact", "machinegun_impact", "blood"];
    let hits: Vec<Op> = (0..40).map(|k| op(impacts[k % 8], false, if k % 8 == 7 { 20.0 } else { 1.0 })).collect();
    let trails: Vec<Op> = (0..40).map(|k| op(["TR_ROCKET", "TR_NEXUIZPLASMA", "TR_GRENADE"][k % 3], true, 1.0)).collect();
    let all: Vec<Op> = hits.iter().chain(&trails).copied().collect();
    for (name, ops) in [("impacts, explosions, blood", &hits), ("trails", &trails), ("both", &all)] {
        let (mut a, mut b) = (f64::MAX, f64::MAX);
        for _ in 0..40 {
            unsafe {
                a = a.min(c::ps_bench(ops.as_ptr(), ops.len() as c_int, 20));
                b = b.min(r::ps_bench(ops.as_ptr(), ops.len() as c_int, 20));
            }
        }
        println!("{name}: {} effects: C {:.1} us, Rust {:.1} us, C/Rust {:.2}", ops.len(), a / 20.0 * 1e6, b / 20.0 * 1e6, a / b);
    }
}
