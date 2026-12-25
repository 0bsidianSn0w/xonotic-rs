// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Text width: text.rs against gl_draw.c's DrawQ_TextWidth_UntilWidth_TrackColors_Scale. Random fonts (old-style
//! width tables only, or FreeType maps with some glyphs taken from the old-style table, sparse maps, kerning),
//! random strings (ASCII, spaces, 2-4 byte characters, U+E000-U+E0FF, invalid bytes, every kind of color code,
//! complete or cut off), every length limit, widths that cut the string anywhere (and <= 0: at least one
//! character), sizes 0, utf8_enable 0 and 1. Compared: the width bit for bit, the length, the color, and a hash
//! of every call into the font code with its arguments.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int};
use xrs::sys::{dp_font_t, ft2_font_s};
use xrs::text::{xrs_draw_textwidth, FontMap};

extern "C" {
    fn xrs_test_set_utf8(on: i32);
    static mut xrs_font_log: u64;
    static mut xrs_test_fmaps: [*mut FontMap; 16];
    fn C_DrawQ_TextWidth_UntilWidth_TrackColors_Scale(text: *const c_char, maxlen: *mut usize, w: f32, h: f32, sw: f32, sh: f32, outcolor: *mut c_int, ignorecolorcodes: bool, fnt: *const dp_font_t, maxwidth: f32) -> f32;
}

/// the tests share the C side's globals (font maps, utf8_enable, the call log): one at a time
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn n(&mut self, n: u32) -> u32 {
        self.u() % n
    }
    fn f(&mut self) -> f32 {
        self.u() as f32 / 4294967296.0
    }
}

fn enc(c: u32, out: &mut Vec<u8>) {
    let mut b = [0u8; 4];
    match char::from_u32(c) {
        Some(ch) => out.extend_from_slice(ch.encode_utf8(&mut b).as_bytes()),
        None => out.push(0xed),
    }
}

fn string(r: &mut Rng) -> Vec<u8> {
    let mut v = vec![];
    for _ in 0..r.n(20) {
        match r.n(14) {
            0..=3 => v.push(0x21 + r.n(0x5e) as u8),
            4 | 5 => v.push(b' '),
            6 => enc(0x80 + r.n(0x780), &mut v),
            7 => enc(0xe000 + r.n(0x100), &mut v),
            8 => enc([0xe000, 0xe0ff, 0xe100, 0xdfff + 1, 0x100, 0xff, 0x2000 + r.n(0x2000), 0x1f600][r.n(8) as usize], &mut v),
            9 => v.extend_from_slice([&b"^1"[..], b"^7", b"^x1aF", b"^xF00", b"^^", b"^", b"^x12", b"^xg00", b"^z", b"^x"][r.n(10) as usize]),
            10 => v.push(0x80 + r.n(0x80) as u8),
            11 => v.push(r.n(256) as u8),
            _ => v.extend_from_slice(b"ab"),
        }
    }
    v.extend_from_slice(&[0; 8]);
    v
}

unsafe fn font(r: &mut Rng, maps: &mut [Box<FontMap>]) -> Box<dp_font_t> {
    let mut f: Box<dp_font_t> = Box::new(std::mem::zeroed());
    for w in f.width_of.iter_mut() {
        *w = r.f();
    }
    for t in f.width_of_ft2.iter_mut() {
        for w in t.iter_mut() {
            *w = r.f() * 1.5;
        }
    }
    f.settings.scale = [1.0, 0.75, 1.25, r.f() * 2.0][r.n(4) as usize];
    f.ft2 = if r.n(3) == 0 { std::ptr::null_mut() } else { 0x1000 as *mut ft2_font_s };
    for (k, m) in maps.iter_mut().enumerate() {
        for g in m.glyphs.iter_mut() {
            g.image = r.n(4) == 0;
            g.advance_x = r.f() * 1.3 - 0.1;
        }
        xrs_test_fmaps[k] = if r.n(4) == 0 { std::ptr::null_mut() } else { &mut **m };
    }
    f
}

#[test]
fn textwidth_matches() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(11);
    let mut maps: Vec<Box<FontMap>> = (0..16).map(|_| unsafe { Box::new(std::mem::zeroed()) }).collect();
    let (mut cut, mut ft2calls, mut colors) = (0u64, 0u64, 0u64);
    unsafe {
        for round in 0..6000 {
            let fnt = font(&mut r, &mut maps);
            xrs_test_set_utf8((round % 4 != 0) as i32);
            for _ in 0..4 {
                let v = string(&mut r);
                let s = v.as_ptr() as *const c_char;
                let len = v.len() - 8;
                let wh = [0.0, 8.0, 12.0, 4.5, 16.0, 3.0 + r.f() * 20.0];
                let (w, h) = (wh[r.n(6) as usize], wh[r.n(6) as usize]);
                let (sw, sh) = ([1.0, 0.5, 2.0, r.f() * 3.0][r.n(4) as usize], 1.0);
                for k in 0..=len + 1 {
                    let maxwidth = match r.n(5) {
                        0 => 1e9,
                        1 => 0.0,
                        2 => -r.f() * 40.0,
                        _ => r.f() * 80.0,
                    };
                    let ign = r.n(3) == 0;
                    let oc = [-1, 0, 7, 0x1abcf][r.n(4) as usize];
                    let nullc = r.n(4) == 0;
                    let (mut la, mut lb) = (k, k);
                    let (mut ca, mut cb) = (oc, oc);
                    xrs_font_log = 0;
                    let xa = C_DrawQ_TextWidth_UntilWidth_TrackColors_Scale(s, &mut la, w, h, sw, sh, if nullc { std::ptr::null_mut() } else { &mut ca }, ign, &*fnt, maxwidth);
                    let ha = xrs_font_log;
                    xrs_font_log = 0;
                    let xb = xrs_draw_textwidth(s, &mut lb, w, h, sw, sh, if nullc { std::ptr::null_mut() } else { &mut cb }, ign, &*fnt, maxwidth);
                    let hb = xrs_font_log;
                    assert_eq!((xa.to_bits(), la, ca, ha), (xb.to_bits(), lb, cb, hb), "k {k} w {w} h {h} sw {sw} maxwidth {maxwidth} ign {ign} oc {oc} {v:?}");
                    cut += (la < len && la < k) as u64;
                    ft2calls += (ha != 0) as u64;
                    colors += (ca != oc) as u64;
                }
            }
        }
    }
    assert!(cut > 50_000 && ft2calls > 100_000 && colors > 20_000, "cut {cut} ft2 {ft2calls} colors {colors}");
}

extern "C" {
    fn xrs_test_set_draw(shadow: f32, nearest: i32, contrast: f32, brightness: f32, vw: i32, vh: i32, cw: f32, ch: f32);
    fn xrs_test_set_draw2d(on: i32);
    fn xrs_test_pic(k: i32) -> *mut std::ffi::c_void;
    static mut xrs_test_uimesh: *mut xrs::sys::model_t;
    static mut DrawQ_Color: [f32; 4];
    fn C_DrawQ_String_Scale(x: f32, y: f32, text: *const c_char, maxlen: usize, w: f32, h: f32, sw: f32, sh: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int, outcolor: *mut c_int, ign: bool, fnt: *const dp_font_t) -> f32;
    fn R_DrawQ_String_Scale(x: f32, y: f32, text: *const c_char, maxlen: usize, w: f32, h: f32, sw: f32, sh: f32, r: f32, g: f32, b: f32, a: f32, flags: c_int, outcolor: *mut c_int, ign: bool, fnt: *const dp_font_t) -> f32;
}

unsafe fn arr<T: Copy>(p: *const T, n: usize) -> Vec<T> {
    if p.is_null() || n == 0 { vec![] } else { std::slice::from_raw_parts(p, n).to_vec() }
}

/// everything a draw leaves in the UI mesh: textures (name and lookup keys), surfaces, vertices, triangles
unsafe fn mesh_state(m: &xrs::sys::model_t) -> Vec<u64> {
    let mut o = vec![m.num_textures as u64, m.num_surfaces as u64];
    for t in arr(m.data_textures, m.num_textures as usize) {
        o.extend(t.name.iter().map(|&c| c as u8 as u64));
        o.extend([t.mesh_drawflag as u64, t.mesh_defaulttexflags as u64, t.mesh_defaultmaterialflags as u64, t.basematerialflags as u64]);
    }
    for s in arr(m.data_surfaces, m.num_surfaces as usize) {
        o.push(s.texture.offset_from(m.data_textures) as u64);
        o.extend([s.num_firsttriangle, s.num_triangles, s.num_firstvertex, s.num_vertices].map(|v| v as u64));
        o.extend(s.mins.iter().chain(s.maxs.iter()).map(|f| f.to_bits() as u64));
    }
    let sm = &m.surfmesh;
    let nv = sm.num_vertices as usize;
    o.extend([sm.num_vertices, sm.num_triangles].map(|v| v as u64));
    for (p, n) in [(sm.data_vertex3f, 3), (sm.data_normal3f, 3), (sm.data_texcoordtexture2f, 2), (sm.data_lightmapcolor4f, 4)] {
        o.extend(arr(p, nv * n).iter().map(|f| f.to_bits() as u64));
    }
    o.extend(arr(sm.data_element3i, sm.num_triangles as usize * 3).iter().map(|&e| e as u64));
    o
}

#[test]
fn drawstring_matches() {
    let _g = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut r = Rng(17);
    let mut maps: Vec<Box<FontMap>> = (0..16).map(|_| unsafe { Box::new(std::mem::zeroed()) }).collect();
    let (mut quads, mut ftglyphs, mut shadows, mut calls) = (0u64, 0u64, 0u64, 0u64);
    unsafe {
        for round in 0..1500 {
            let mut fnt = font(&mut r, &mut maps);
            fnt.pic = xrs_test_pic(r.n(8) as i32) as *mut _;
            for m in maps.iter_mut() {
                m.pic = xrs_test_pic(r.n(8) as i32) as *mut _;
                for g in m.glyphs.iter_mut() {
                    for c in g.coords.iter_mut() {
                        *c = r.f() * 2.0 - 0.5;
                    }
                }
            }
            xrs_test_set_utf8((round % 4 != 0) as i32);
            let shadow = [0.0, 0.0, 1.0, 1.5, -2.0][r.n(5) as usize];
            let (vw, vh) = [(1920, 1080), (1280, 720), (1366, 768), (800, 600)][r.n(4) as usize];
            let (cw, ch) = [(800.0, 600.0), (1024.0, 576.0), (vw as f32, vh as f32), (640.0, 480.0)][r.n(4) as usize];
            xrs_test_set_draw(shadow, r.n(2) as i32, [1.0, 0.8, 1.3][r.n(3) as usize], [0.0, 0.1][r.n(2) as usize], vw, vh, cw, ch);
            let mut mc: Box<xrs::sys::model_t> = Box::new(std::mem::zeroed());
            let mut mr: Box<xrs::sys::model_t> = Box::new(std::mem::zeroed());
            for _ in 0..30 {
                let v = string(&mut r);
                let s = v.as_ptr() as *const c_char;
                let len = v.len() - 8;
                let maxlen = [0, len, len + 3, r.n(len as u32 + 1) as usize][r.n(4) as usize];
                let wh = [0.0, 8.0, 12.0, 4.5, 16.0, 3.0 + r.f() * 20.0];
                let (w, h) = (wh[r.n(6) as usize], wh[r.n(6) as usize]);
                let (sw, sh) = ([1.0, 0.5, 2.0, r.f() * 3.0][r.n(4) as usize], [1.0, 0.75][r.n(2) as usize]);
                let (x, y) = (r.f() * 700.0 - 20.0, r.f() * 500.0 - 20.0);
                let col = [r.f(), r.f(), r.f(), [1.0, 0.5, 0.0, r.f()][r.n(4) as usize]];
                let flags = r.n(5) as c_int;
                let ign = r.n(3) == 0;
                let oc = [-1, 0, 3, 0x1abcf][r.n(4) as usize];
                let nullc = r.n(4) == 0;
                let (mut ca, mut cb) = (oc, oc);
                xrs_test_set_draw2d((r.n(20) != 0) as i32);
                xrs_test_uimesh = &mut *mc;
                let qa = mc.surfmesh.num_triangles;
                let xa = C_DrawQ_String_Scale(x, y, s, maxlen, w, h, sw, sh, col[0], col[1], col[2], col[3], flags, if nullc { std::ptr::null_mut() } else { &mut ca }, ign, &*fnt);
                let da = DrawQ_Color;
                xrs_test_uimesh = &mut *mr;
                let xb = R_DrawQ_String_Scale(x, y, s, maxlen, w, h, sw, sh, col[0], col[1], col[2], col[3], flags, if nullc { std::ptr::null_mut() } else { &mut cb }, ign, &*fnt);
                let db = DrawQ_Color;
                assert_eq!((xa.to_bits(), ca, da.map(f32::to_bits)), (xb.to_bits(), cb, db.map(f32::to_bits)), "round {round} {v:?}");
                quads += (mc.surfmesh.num_triangles - qa) as u64 / 2;
                ftglyphs += (!fnt.ft2.is_null()) as u64;
                shadows += (shadow != 0.0 && col[3] > 0.0) as u64;
                calls += 1;
            }
            assert!(mesh_state(&mc) == mesh_state(&mr), "mesh differs, round {round}");
        }
    }
    assert!(quads > 200_000 && ftglyphs > 20_000 && shadows > 10_000, "quads {quads} ft {ftglyphs} shadows {shadows} calls {calls}");
}
