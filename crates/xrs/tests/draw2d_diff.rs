// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! 2D drawing: src/draw2d/ against gl_draw.c and sbar.c. difftest/draw2d_harness.c drives both with the same random
//! calls: pictures by name (cached, replaced, freed, too long names, a full table, changed cvars), all shapes with odd
//! coordinates, loadfont with odd arguments and width files; then the HUD with random state in every game mode.
//! Compared: a log of every call into the engine with all its arguments (floats as bits), the results, the whole table of
//! pictures, the fonts, and the UI mesh with its vertex hash.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_void, CStr};
use xrs::sys::{dp_font_t, ft2_font_s, model_t};
use xrs::text::FontMap;

macro_rules! side {
    ($m:ident $($f:ident $g:ident $h:ident $i:ident $j:ident $k:ident)*) => { mod $m { use super::*; extern "C" { $(
        pub fn $f(seed: u64, ops: c_int);
        pub fn $g(seed: u64);
        pub fn $h(len: *mut c_int) -> *const c_char;
        pub fn $i() -> *mut model_t;
        pub fn $j(rounds: c_int, count: c_int);
        pub fn $k(rounds: c_int, count: c_int) -> c_int;
    )* } } }
}
side!(c draw2d_C_run_pics draw2d_C_run_hud draw2d_C_dump_log draw2d_C_mesh draw2d_C_bench_pics draw2d_C_bench_sort);
side!(r draw2d_R_run_pics draw2d_R_run_hud draw2d_R_dump_log draw2d_R_mesh draw2d_R_bench_pics draw2d_R_bench_sort);

// string drawing, as set up for text_diff
extern "C" {
    fn xrs_test_set_utf8(on: i32);
    fn xrs_test_set_draw(shadow: f32, nearest: i32, contrast: f32, brightness: f32, vw: i32, vh: i32, cw: f32, ch: f32);
    fn xrs_test_pic(k: i32) -> *mut std::ffi::c_void;
    static mut xrs_test_uimesh: *mut model_t;
    static mut xrs_test_fmaps: [*mut FontMap; 16];
    fn Mod_Mesh_GetTexture(m: *mut model_t, name: *const c_char, drawflags: c_int, texflags: c_int, materialflags: c_int) -> *mut c_void;
    fn draw2d_C_Mod_Mesh_Reset(m: *mut model_t);
    fn C_DrawQ_String_Scale(x: f32, y: f32, text: *const c_char, maxlen: usize, w: f32, h: f32, sw: f32, sh: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int, outcolor: *mut c_int, ign: bool, fnt: *const dp_font_t) -> f32;
    fn R_DrawQ_String_Scale(x: f32, y: f32, text: *const c_char, maxlen: usize, w: f32, h: f32, sw: f32, sh: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int, outcolor: *mut c_int, ign: bool, fnt: *const dp_font_t) -> f32;
}
type DrawString = unsafe extern "C" fn(f32, f32, *const c_char, usize, f32, f32, f32, f32, f32, f32, f32, f32, c_int, *mut c_int, bool, *const dp_font_t) -> f32;

/// the text of a HUD with scoreboard, notifications and chat, over 100 materials of its pictures
unsafe fn draw_text(m: &mut model_t, draw: DrawString, fnt: &dp_font_t) {
    const TEXT: [&CStr; 10] = [
        c"100", c"25", c"12:34", c"^7Player", c"^xF80[^7clan^xF80] ^7some^1one^7", c"^1Red^7 was fragged by ^4Blue^7's Vortex",
        c"^3PlayerName^7: good game everyone, one more on this map?", c"60 fps", c"FRAGS", c"^2+1",
    ];
    xrs_test_uimesh = m;
    draw2d_C_Mod_Mesh_Reset(m);
    for i in 0..100 {
        let name = format!("gfx/hud/luma/picture{i}\0");
        Mod_Mesh_GetTexture(m, name.as_ptr() as *const c_char, 0, 0x21, 0);
    }
    for i in 0..60 {
        let text = TEXT[i % 10];
        draw((i / 20 * 260) as f32, (i % 20 * 24) as f32, text.as_ptr(), 0, 11.0, 11.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.9, 0, std::ptr::null_mut(), false, fnt);
    }
}

// the port has some state of its own (what it remembers of lookups): one test at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

unsafe fn text(f: unsafe extern "C" fn(*mut c_int) -> *const c_char) -> Vec<u8> {
    let mut n = 0;
    let p = f(&mut n) as *const u8;
    std::slice::from_raw_parts(p, n as usize).to_vec()
}

fn same_log(a: &[u8], b: &[u8], what: &str) {
    if a != b {
        let (a, b) = (String::from_utf8_lossy(a), String::from_utf8_lossy(b));
        for (i, (x, y)) in a.lines().zip(b.lines()).enumerate() {
            assert!(x == y, "{what}, line {i}\n   C {x}\nRust {y}");
        }
        panic!("{what}: one log is longer");
    }
}

unsafe fn arr<T: Copy>(p: *const T, n: usize) -> Vec<T> {
    if p.is_null() || n == 0 { vec![] } else { std::slice::from_raw_parts(p, n).to_vec() }
}

/// A NaN's sign comes from which operand the compiler puts first in an addition, so one NaN is as good as another.
fn bits(f: &f32) -> u64 {
    if f.is_nan() { 0x7fc0_0000 } else { f.to_bits() as u64 }
}

/// everything a draw leaves in the UI mesh
unsafe fn mesh_state(m: &model_t) -> Vec<u64> {
    let mut o = vec![m.num_textures as u64, m.num_surfaces as u64];
    for t in arr(m.data_textures, m.num_textures as usize) {
        o.extend(t.name.iter().map(|&c| c as u8 as u64));
        o.extend([t.mesh_drawflag, t.mesh_defaulttexflags, t.mesh_defaultmaterialflags, t.basematerialflags].map(|v| v as u64));
    }
    for s in arr(m.data_surfaces, m.num_surfaces as usize) {
        o.push(s.texture.offset_from(m.data_textures) as u64);
        o.extend([s.num_firsttriangle, s.num_triangles, s.num_firstvertex, s.num_vertices].map(|v| v as u64));
        o.extend(s.mins.iter().chain(s.maxs.iter()).map(bits));
    }
    let sm = &m.surfmesh;
    let (nv, nt) = (sm.num_vertices as usize, sm.num_triangles as usize);
    o.extend([sm.num_vertices, sm.num_triangles, sm.max_vertices, sm.max_triangles, sm.num_vertexhashsize].map(|v| v as u64));
    for (p, n) in [(sm.data_vertex3f, 3), (sm.data_normal3f, 3), (sm.data_texcoordtexture2f, 2), (sm.data_texcoordlightmap2f, 2), (sm.data_lightmapcolor4f, 4)] {
        o.extend(arr(p, nv * n).iter().map(bits));
    }
    o.extend(arr(sm.data_element3i, nt * 3).iter().map(|&e| e as u64));
    o.extend(arr(sm.data_element3s, nt * 3).iter().map(|&e| e as u64));
    o.extend(arr(sm.data_vertexhash, sm.num_vertexhashsize as usize).iter().map(|&e| e as u64));
    o.extend(arr(sm.data_vertexhashslot, nv).iter().map(|&e| e as u64));
    o
}

#[test]
fn pictures_and_shapes_match() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (mut verts, mut lines, mut full) = (0, 0, 0);
    unsafe {
        for seed in 0..1500u64 {
            // some long runs, which fill the table of pictures and make the mesh grow
            let ops = if seed % 150 == 7 { 6000 } else { 300 };
            c::draw2d_C_run_pics(seed, ops);
            r::draw2d_R_run_pics(seed, ops);
            let a = text(c::draw2d_C_dump_log);
            same_log(&a, &text(r::draw2d_R_dump_log), &format!("seed {seed}"));
            let (mc, mr) = (&*c::draw2d_C_mesh(), &*r::draw2d_R_mesh());
            let (sc, sr) = (mesh_state(mc), mesh_state(mr));
            if let Some(i) = (0..sc.len().min(sr.len())).find(|&i| sc[i] != sr[i]) {
                panic!("mesh differs, seed {seed}, item {i}: C {:x} Rust {:x}", sc[i], sr[i]);
            }
            assert!(sc.len() == sr.len(), "mesh differs, seed {seed}");
            verts += mc.surfmesh.num_vertices;
            lines += a.iter().filter(|&&c| c == b'\n').count();
            full += a.windows(15).filter(|w| w == b"MAX_CACHED_PICS").count();
        }
    }
    println!("vertices {verts}, log lines {lines}, table full {full}");
    assert!(verts > 200_000 && lines > 200_000);
}

#[test]
fn hud_matches() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut lines = 0;
    unsafe {
        for seed in 0..20_000u64 {
            c::draw2d_C_run_hud(seed);
            r::draw2d_R_run_hud(seed);
            let a = text(c::draw2d_C_dump_log);
            same_log(&a, &text(r::draw2d_R_dump_log), &format!("seed {seed}"));
            lines += a.iter().filter(|&&c| c == b'\n').count();
        }
    }
    assert!(lines > 2_000_000, "{lines}");
}

/// cargo test --release -p xrs --features difftest --test draw2d_diff -- --ignored --nocapture bench
#[test]
#[ignore]
fn bench() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let compare = |what: &str, c: &mut dyn FnMut(), r: &mut dyn FnMut()| {
        let mut best = [f64::MAX; 2];
        for _ in 0..60 {
            let t = std::time::Instant::now();
            c();
            best[0] = best[0].min(t.elapsed().as_secs_f64());
            let t = std::time::Instant::now();
            r();
            best[1] = best[1].min(t.elapsed().as_secs_f64());
        }
        println!("{what}: C {:.3} ms, Rust {:.3} ms, C/Rust {:.2}", best[0] * 1e3, best[1] * 1e3, best[0] / best[1]);
    };
    unsafe {
        for count in [60, 300] {
            compare(&format!("100 frames of {count} pictures by name"), &mut || c::draw2d_C_bench_pics(100, count), &mut || r::draw2d_R_bench_pics(100, count));
        }
        for count in [8, 24, 64, 255] {
            compare(&format!("200 sorts of {count} players"), &mut || { c::draw2d_C_bench_sort(200, count); }, &mut || { r::draw2d_R_bench_sort(200, count); });
        }
        // a TrueType font and conchars, with the shadow Xonotic doesn't draw by default and without
        let mut map: Box<FontMap> = Box::new(std::mem::zeroed());
        map.pic = xrs_test_pic(1) as *mut _;
        for (i, g) in map.glyphs.iter_mut().enumerate() {
            g.image = i > 32;
            g.advance_x = 0.6;
            g.coords = std::array::from_fn(|k| (i * 8 + k) as f32 / 2100.0);
        }
        xrs_test_fmaps = [&mut *map; 16];
        let mut fnt: Box<dp_font_t> = Box::new(std::mem::zeroed());
        fnt.pic = xrs_test_pic(0) as *mut _;
        fnt.width_of = [0.6; 256];
        fnt.width_of_ft2.iter_mut().for_each(|w| *w = [0.6; 256]);
        fnt.settings.scale = 1.0;
        xrs_test_set_utf8(1);
        let (mut mc, mut mr): (Box<model_t>, Box<model_t>) = (Box::new(std::mem::zeroed()), Box::new(std::mem::zeroed()));
        for (what, ft2, shadow) in [("TrueType", 0x1000, 0.0), ("conchars", 0, 0.0), ("TrueType with shadow", 0x1000, 1.0)] {
            fnt.ft2 = ft2 as *mut ft2_font_s;
            xrs_test_set_draw(shadow, 0, 1.0, 0.0, 1920, 1080, 800.0, 600.0);
            compare(&format!("50 frames of HUD text, {what}"), &mut || (0..50).for_each(|_| draw_text(&mut mc, C_DrawQ_String_Scale, &fnt)), &mut || (0..50).for_each(|_| draw_text(&mut mr, R_DrawQ_String_Scale, &fnt)));
            assert!(mesh_state(&mc) == mesh_state(&mr));
        }
    }
}
