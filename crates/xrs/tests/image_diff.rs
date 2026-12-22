// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The image module against image.c: every decoder on valid, truncated and corrupted files (pixels, sizes, null
//! results and printed messages), every pixel routine on random images of awkward sizes. `cargo test ... --
//! --ignored --nocapture` runs the benchmark.
#![cfg(feature = "difftest")]

use std::ffi::{c_char, c_int, c_void, CStr};
use std::ptr::null_mut;
use xrs::image::{decode::*, pixels::*, resample::*, tga::*};

type Load = unsafe extern "C" fn(*const u8, c_int, *mut c_int) -> *mut u8;

extern "C" {
    static mut C_image_palette: [u32; 256];
    fn C_image_log(side: c_int) -> *const c_char;
    fn C_image_clearlog();
    fn C_image_size(p: *const c_void) -> usize;
    fn C_image_free(p: *mut c_void) -> c_int;
    fn C_image_dims(i: c_int) -> *mut c_int;
    fn C_LoadTGA_BGRA(f: *const u8, n: c_int, m: *mut c_int) -> *mut u8;
    fn C_LoadPCX_BGRA(f: *const u8, n: c_int, m: *mut c_int) -> *mut u8;
    fn C_LoadWAL_BGRA(f: *const u8, n: c_int, m: *mut c_int) -> *mut u8;
    fn C_LoadLMP_BGRA(f: *const u8, n: c_int, m: *mut c_int) -> *mut u8;
    fn C_LoadConChars_BGRA(f: *const u8, n: c_int, m: *mut c_int) -> *mut u8;
    fn C_LoadPCX_QWSkin(f: *const u8, n: c_int, pixels: *mut u8, w: c_int, h: c_int) -> bool;
    fn C_LoadPCX_PaletteOnly(f: *const u8, n: c_int, p: *mut u8) -> bool;
    fn C_LoadWAL_GetMetadata(f: *const u8, n: c_int, w: *mut c_int, h: *mut c_int, fl: *mut c_int, v: *mut c_int, c: *mut c_int, a: *mut c_char) -> bool;
    fn C_Image_CopyAlphaFromBlueBGRA(o: *mut u8, i: *const u8, w: c_int, h: c_int);
    fn C_Image_CopyMux(o: *mut u8, i: *const u8, w: c_int, h: c_int, fx: bool, fy: bool, fd: bool, no: c_int, ni: c_int, idx: *mut c_int);
    fn C_Image_GammaRemapRGB(i: *const u8, o: *mut u8, n: c_int, r: *const u8, g: *const u8, b: *const u8);
    fn C_Image_Copy8bitBGRA(i: *const u8, o: *mut u8, n: c_int, pal: *const u32);
    fn C_Image_MakeLinearColorsFromsRGB(o: *mut u8, i: *const u8, n: c_int);
    fn C_Image_MakesRGBColorsFromLinear_Lightmap(o: *mut u8, i: *const u8, n: c_int);
    fn C_fixtransparentpixels(d: *mut u8, w: c_int, h: c_int) -> c_int;
    fn C_Image_Resample32(i: *const u8, iw: c_int, ih: c_int, id: c_int, o: *mut u8, ow: c_int, oh: c_int, od: c_int, q: c_int);
    fn C_Image_MipReduce32(i: *const u8, o: *mut u8, w: *mut c_int, h: *mut c_int, d: *mut c_int, dw: c_int, dh: c_int, dd: c_int);
    fn C_Image_HeightmapToNormalmap_BGRA(i: *const u8, o: *mut u8, w: c_int, h: c_int, clamp: c_int, bump: f32);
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
    fn b(&mut self) -> u8 {
        (self.u() >> 8) as u8
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.b()).collect()
    }
}

fn logs() -> (String, String) {
    unsafe {
        let s = |i| CStr::from_ptr(C_image_log(i)).to_string_lossy().into_owned();
        let l = (s(0), s(1));
        C_image_clearlog();
        l
    }
}

/// the palette both sides use: the same for every test, as tests run in parallel
fn palette() -> *const u32 {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let mut r = Rng(5);
        unsafe { (0..256).for_each(|i| (&raw mut C_image_palette).cast::<u32>().add(i).write(r.u() ^ r.u() << 16)) }
    });
    (&raw const C_image_palette).cast()
}

unsafe fn take(p: *mut u8) -> Option<Vec<u8>> {
    (!p.is_null()).then(|| {
        let v = std::slice::from_raw_parts(p, C_image_size(p as _)).to_vec();
        assert_eq!(C_image_free(p as _), 1, "wrote past the end of the image");
        v
    })
}

/// Runs both decoders on a copy of the file with slack behind it (the C reads a truncated colormap from there);
/// returns the message and whether there was an image.
fn compare_load(what: &str, c: Load, rust: impl Fn(*const u8, c_int, *mut c_int, *mut c_int) -> *mut u8, file: &[u8]) -> (String, bool) {
    let mut padded = file.to_vec();
    padded.resize(file.len() + 4096, 0xA5);
    let (f, n) = (padded.as_ptr(), file.len() as c_int);
    unsafe {
        let (cw, ch) = (C_image_dims(0), C_image_dims(1));
        (*cw, *ch) = (-7, -8);
        let (mut w, mut h) = (-7, -8);
        let a = take(c(f, n, null_mut()));
        let b = take(rust(f, n, &mut w, &mut h));
        let (la, lb) = logs();
        assert_eq!((*cw, *ch, &la), (w, h, &lb), "{what}");
        assert!(a == b, "{what}: pixels differ, {w}x{h}, header {:?}", &file[..file.len().min(18)]);
        (la, a.is_some())
    }
}

/// cuts the file short, or changes some bytes (mostly in the first `header`)
fn damage(r: &mut Rng, f: &mut Vec<u8>, header: usize) {
    match r.n(6) {
        0 | 1 => f.truncate(r.n(f.len() + 1)),
        2 => (0..1 + r.n(3)).for_each(|_| {
            let i = r.n(f.len().min(header));
            f[i] = r.b();
        }),
        3 => (0..1 + r.n(8)).for_each(|_| {
            let i = r.n(f.len());
            f[i] = r.b();
        }),
        _ => {}
    }
}

fn tga(r: &mut Rng, w: usize, h: usize, kind: u8, pixel_size: u8, attributes: u8) -> Vec<u8> {
    let bpp = pixel_size as usize / 8;
    let id = if r.n(3) == 0 { r.n(256) } else { 0 };
    let map = kind & 7 == 1 || r.n(8) == 0;
    let mapsize = [24u8, 32][r.n(2)];
    let maplen = if map { [256, r.n(257)][r.n(2)] } else { r.n(300) };
    let mut f = vec![id as u8, map as u8, kind, 0, 0, maplen as u8, (maplen >> 8) as u8, mapsize, r.b(), r.b(), r.b(), r.b(), w as u8, (w >> 8) as u8, h as u8, (h >> 8) as u8, pixel_size, attributes];
    f.extend(r.bytes(id));
    if map {
        f.extend(r.bytes(maplen * mapsize as usize / 8));
    }
    if kind & 8 == 0 {
        f.extend(r.bytes(w * h * bpp));
        return f;
    }
    for _ in 0..h {
        let mut x = 0;
        while x < w {
            let run = 1 + r.n((w - x).min(128));
            let repeat = r.n(2) == 0;
            f.push((run - 1) as u8 | (repeat as u8) << 7);
            f.extend(r.bytes(if repeat { bpp } else { bpp * run }));
            x += run;
        }
    }
    f
}

fn rust_tga(f: *const u8, n: c_int, w: *mut c_int, h: *mut c_int) -> *mut u8 {
    unsafe { xrs_image_loadtga(f, n, w, h) }
}

#[test]
fn tga_matches() {
    let mut r = Rng(1);
    let mut messages = std::collections::BTreeSet::new();
    let (mut images, mut corrupt) = (0, 0);
    for i in 0..60000 {
        let kind = [1u8, 2, 2, 3, 9, 10, 10, 11][r.n(8)];
        let pixel_size = if kind & 7 == 2 { [24, 32][r.n(2)] } else { 8 };
        let (w, h) = if i % 50 == 0 { (1 + r.n(700), 1 + r.n(9)) } else { (1 + r.n(40), 1 + r.n(12)) };
        let attributes = [0u8, 8, 0x20, 0x28][r.n(4)];
        let mut f = tga(&mut r, w, h, kind, pixel_size, attributes);
        damage(&mut r, &mut f, 18);
        let (msg, image) = compare_load("tga", C_LoadTGA_BGRA, rust_tga, &f);
        images += image as u32;
        corrupt += msg.contains("corrupt") as u32;
        messages.insert(msg.lines().next().unwrap_or("").split(", image_type").next().unwrap().replace(char::is_numeric, "#"));
    }
    // every message seen: 8 rejections, corrupt file, not enough memory, and none
    assert!(messages.len() >= 11 && images > 30000 && corrupt > 3000, "{images} {corrupt} {messages:#?}");
}

fn pcx(r: &mut Rng, w: usize, h: usize) -> Vec<u8> {
    let (x, y) = (r.n(3), r.n(3));
    let mut f = r.bytes(128);
    f[..4].copy_from_slice(&[0x0a, 5, 1, 8]);
    for (i, v) in [x, y, x + w - 1, y + h - 1].into_iter().enumerate() {
        f[4 + i * 2..6 + i * 2].copy_from_slice(&(v as u16).to_le_bytes());
    }
    for _ in 0..h {
        let mut x = 0;
        while x < w {
            if r.n(3) == 0 {
                // sometimes empty, sometimes over the end of the row
                let run = if r.n(60) == 0 { r.n(64) } else { r.n((w - x).min(63) + 1) };
                f.extend([0xc0 | run as u8, r.b()]);
                x += run;
            } else {
                f.push(r.b() % 0xc0);
                x += 1;
            }
        }
    }
    f.extend(r.bytes(768));
    f
}

#[test]
fn pcx_matches() {
    let mut r = Rng(2);
    let (mut images, mut skins) = (0, 0);
    for i in 0..30000 {
        let (w, h) = if i % 20 == 0 { (1 + r.n(330), 1 + r.n(20)) } else { (1 + r.n(40), 1 + r.n(20)) };
        let mut f = pcx(&mut r, w, h);
        if r.n(3) == 0 {
            // drop data before the palette, not the palette
            let cut = r.n(f.len() - 128 - 768 + 1);
            f.drain(128..128 + cut);
        }
        damage(&mut r, &mut f, 16);
        images += compare_load("pcx", C_LoadPCX_BGRA, |f, n, w, h| unsafe { xrs_image_loadpcx(f, n, w, h) }, &f).1 as u32;

        let (ow, oh) = if i % 20 == 0 { (296, 194) } else { (1 + r.n(45), 1 + r.n(25)) };
        let mut a = r.bytes(ow * oh);
        let mut b = a.clone();
        unsafe {
            (*C_image_dims(0), *C_image_dims(1)) = (-7, -8);
            let (mut w, mut h) = (-7, -8);
            let ra = C_LoadPCX_QWSkin(f.as_ptr(), f.len() as c_int, a.as_mut_ptr(), ow as c_int, oh as c_int);
            let rb = xrs_image_loadpcx_qwskin(f.as_ptr(), f.len() as c_int, b.as_mut_ptr(), ow as c_int, oh as c_int, &mut w, &mut h);
            assert_eq!((ra, *C_image_dims(0), *C_image_dims(1)), (rb, w, h));
            assert!(a == b);
            skins += ra as u32;
            let (mut a, mut b) = ([1u8; 768], [1u8; 768]);
            assert_eq!(C_LoadPCX_PaletteOnly(f.as_ptr(), f.len() as c_int, a.as_mut_ptr()), xrs_image_loadpcx_palette(f.as_ptr(), f.len() as c_int, b.as_mut_ptr()));
            assert!(a == b);
        }
    }
    assert!(images > 15000 && skins > 8000, "{images} {skins}");
}

#[test]
fn wal_lmp_conchars_match() {
    let mut r = Rng(3);
    let pal = palette() as usize;
    let mut images = [0; 3];
    for _ in 0..30000 {
        let (w, h) = (1 + r.n(40), 1 + r.n(20));
        let mut f = r.bytes(100);
        let offset = 100 + r.n(20);
        for (at, v) in [(32, w), (36, h), (40, offset)] {
            f[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
        }
        let extra = r.n(2) * r.n(50);
        f.extend(r.bytes(offset - 100 + w * h + extra));
        damage(&mut r, &mut f, 44);
        // where the C reads outside the file: an offset that is negative or makes its sum overflow
        let int = |i: usize| f.get(i..i + 4).map_or(0, |b| i32::from_le_bytes(b.try_into().unwrap()));
        let (o, ww, hh) = (int(40), int(32), int(36));
        let valid = (1..=32768).contains(&ww) && (1..=32768).contains(&hh);
        if f.len() >= 100 && valid && (o < 0 || o.checked_add(ww * hh).is_none()) {
            let (mut w, mut h) = (0, 0);
            assert!(unsafe { xrs_image_loadwal(f.as_ptr(), f.len() as c_int, &mut w, &mut h, palette()) }.is_null());
            assert_eq!(logs().1, "LoadWAL: invalid WAL file\n");
        } else {
            images[0] += compare_load("wal", C_LoadWAL_BGRA, |f, n, w, h| unsafe { xrs_image_loadwal(f, n, w, h, pal as _) }, &f).1 as u32;
        }
        let (mut a, mut b) = (([9 as c_int; 5], [9 as c_char; 32]), ([9 as c_int; 5], [9 as c_char; 32]));
        let want = r.u();
        unsafe {
            let p = |a: &mut [c_int; 5], i: usize| if want >> i & 1 != 0 { &mut a[i] as *mut c_int } else { null_mut() };
            let name = |n: &mut [c_char; 32]| if want >> 5 & 1 != 0 { n.as_mut_ptr() } else { null_mut() };
            let ra = C_LoadWAL_GetMetadata(f.as_ptr(), f.len() as c_int, p(&mut a.0, 0), p(&mut a.0, 1), p(&mut a.0, 2), p(&mut a.0, 3), p(&mut a.0, 4), name(&mut a.1));
            let rb = xrs_image_wal_metadata(f.as_ptr(), f.len() as c_int, p(&mut b.0, 0), p(&mut b.0, 1), p(&mut b.0, 2), p(&mut b.0, 3), p(&mut b.0, 4), name(&mut b.1));
            assert_eq!((ra, a), (rb, b));
            let (la, lb) = logs();
            assert_eq!(la, lb);
        }

        let mut f = vec![];
        f.extend((w as u32).to_le_bytes());
        f.extend((h as u32).to_le_bytes());
        let extra = r.n(3);
        f.extend(r.bytes(w * h + extra));
        damage(&mut r, &mut f, 8);
        // a size with the top bit set overflows the C's int arithmetic, from which gcc concludes that it can't be
        // negative and drops the check for it
        if f.len() >= 9 && (f[3] | f[7]) & 0x80 != 0 {
            let (mut w, mut h) = (0, 0);
            assert!(unsafe { xrs_image_loadlmp(f.as_ptr(), f.len() as c_int, &mut w, &mut h, palette()) }.is_null());
            assert_eq!(logs().1, "Bad lmp file\n");
        } else {
            images[1] += compare_load("lmp", C_LoadLMP_BGRA, |f, n, w, h| unsafe { xrs_image_loadlmp(f, n, w, h, pal as _) }, &f).1 as u32;
        }
    }
    for n in [0, 5, 16383, 16384, 17000] {
        let f = r.bytes(n);
        images[2] += compare_load("conchars", C_LoadConChars_BGRA, |f, n, w, h| unsafe { xrs_image_loadconchars(f, n, w, h, pal as _) }, &f).1 as u32;
    }
    assert!(images[0] > 15000 && images[1] > 12000 && images[2] == 2, "{images:?}");
}

/// images whose size in bytes doesn't fit an int: the C gets 0 or a negative size, here it is always this message
#[test]
fn huge_images_fail_cleanly() {
    for (w, h) in [(32768u16, 32768u16), (32768, 16384), (30000, 30000)] {
        let mut f = vec![0u8; 100];
        f[2] = 2;
        f[12..14].copy_from_slice(&w.to_le_bytes());
        f[14..16].copy_from_slice(&h.to_le_bytes());
        f[16] = 32;
        let (mut iw, mut ih) = (0, 0);
        assert!(rust_tga(f.as_ptr(), f.len() as c_int, &mut iw, &mut ih).is_null());
        assert_eq!(logs().1, format!("LoadTGA: not enough memory for {w} by {h} image\n"));
    }
}

#[test]
fn copymux_and_tables_match() {
    let mut r = Rng(4);
    for i in 0..20000 {
        let (w, h) = (r.n(40), r.n(40));
        let (no, ni) = ([4, 4, 3, 1 + r.n(5)][r.n(4)], [4, 4, 3, 1 + r.n(5)][r.n(4)]);
        let mut idx: Vec<c_int> = (0..no).map(|_| if r.n(6) == 0 { 0x80000000u32 as c_int | r.b() as c_int } else { r.n(ni) as c_int }).collect();
        if no == 4 && ni == 4 && r.n(2) == 0 {
            idx = [[2, 1, 0, 3], [0, 1, 2, 3]][r.n(2)].to_vec();
        }
        let flips = r.n(8);
        let (fx, fy, fd) = (flips & 1 != 0, flips & 2 != 0, flips & 4 != 0);
        let inp = r.bytes(w * h * ni);
        let mut a = r.bytes(w * h * no + 8);
        let mut b = a.clone();
        unsafe {
            C_Image_CopyMux(a.as_mut_ptr(), inp.as_ptr(), w as c_int, h as c_int, fx, fy, fd, no as c_int, ni as c_int, idx.as_mut_ptr());
            xrs_image_copymux(b.as_mut_ptr(), inp.as_ptr(), w as c_int, h as c_int, fx, fy, fd, no as c_int, ni as c_int, idx.as_ptr());
        }
        assert!(a == b, "mux {w}x{h} {ni}->{no} {idx:?} flips {flips}");

        let n = r.n(200);
        let inp = r.bytes(n * 4);
        let mut a = r.bytes(n * 4 + 8);
        let mut b = a.clone();
        let gamma = r.bytes(768);
        unsafe {
            let (ip, ap, bp, n) = (inp.as_ptr(), a.as_mut_ptr(), b.as_mut_ptr(), n as c_int);
            match i % 5 {
                0 => {
                    C_Image_CopyAlphaFromBlueBGRA(ap, ip, n, 1);
                    xrs_image_copyalphafromblue(bp, ip, n, 1);
                }
                1 => {
                    let (rr, g, bb) = (gamma.as_ptr(), gamma.as_ptr().add(256), gamma.as_ptr().add(512));
                    C_Image_GammaRemapRGB(ip, ap, n, rr, g, bb);
                    xrs_image_gammaremaprgb(ip, bp, n, rr, g, bb);
                }
                2 => {
                    let (mut a4, mut b4) = (vec![0u32; n as usize], vec![0u32; n as usize]);
                    C_Image_Copy8bitBGRA(ip, a4.as_mut_ptr() as _, n, palette());
                    xrs_image_copy8bit(ip, b4.as_mut_ptr() as _, n, palette());
                    assert_eq!(a4, b4);
                }
                // in place, as the engine calls them
                3 => {
                    C_Image_MakeLinearColorsFromsRGB(ap, ap, n);
                    xrs_image_makelinearfromsrgb(bp, bp, n);
                }
                _ => {
                    C_Image_MakesRGBColorsFromLinear_Lightmap(ap, ap, n);
                    xrs_image_makesrgbfromlinear_lightmap(bp, bp, n);
                }
            }
        }
        assert!(a == b, "table routine {} n {n}", i % 5);
    }
    // the whole of both sRGB tables
    let all: Vec<u8> = (0..1024).map(|i| (i / 4) as u8).collect();
    let mut out = [[0u8; 1024]; 4];
    unsafe {
        C_Image_MakeLinearColorsFromsRGB(out[0].as_mut_ptr(), all.as_ptr(), 256);
        xrs_image_makelinearfromsrgb(out[1].as_mut_ptr(), all.as_ptr(), 256);
        C_Image_MakesRGBColorsFromLinear_Lightmap(out[2].as_mut_ptr(), all.as_ptr(), 256);
        xrs_image_makesrgbfromlinear_lightmap(out[3].as_mut_ptr(), all.as_ptr(), 256);
    }
    assert!(out[0] == out[1] && out[2] == out[3]);
}

#[test]
fn resample_matches() {
    let mut r = Rng(6);
    for i in 0..12000 {
        let size = |r: &mut Rng| match r.n(6) {
            0 => 1 + r.n(3),
            1 if i % 40 == 0 => 1 + r.n(3000),
            _ => 1 + r.n(90),
        };
        let (iw, ih, ow, oh) = (size(&mut r), size(&mut r), size(&mut r), size(&mut r));
        // the C also reads the row after a one-row image
        let inp = r.bytes(iw * (ih + 1) * 4);
        let mut a = r.bytes(ow * oh * 4 + 16);
        let mut b = a.clone();
        let quality = r.n(3) as c_int - 1;
        let depth = if r.n(100) == 0 { (2, 1) } else { (1, 1) };
        unsafe {
            C_Image_Resample32(inp.as_ptr(), iw as c_int, ih as c_int, depth.0, a.as_mut_ptr(), ow as c_int, oh as c_int, depth.1, quality);
            xrs_image_resample32(inp.as_ptr(), iw as c_int, ih as c_int, depth.0, b.as_mut_ptr(), ow as c_int, oh as c_int, depth.1, quality);
        }
        let at = a.iter().zip(&b).position(|(a, b)| a != b).map(|i| (i / 4 % ow, i / 4 / ow, i % 4, a[i], b[i]));
        assert!(at.is_none(), "{iw}x{ih} -> {ow}x{oh} quality {quality}: (x, y, channel, C, Rust) {at:?}");
        let (la, lb) = logs();
        assert_eq!(la, lb);
    }
}

/// wider and higher than the C's int positions allow; checked against plain math
#[test]
fn resample_huge_stays_inside() {
    for quality in [0, 1] {
        for (iw, ih, ow, oh) in [(65536usize, 1usize, 16384usize, 1usize), (1, 65536, 1, 16384), (40000, 2, 7, 5), (32768, 1, 1, 3)] {
            let inp: Vec<u8> = (0..iw * ih * 4).map(|i| (i / 4 / 256) as u8).collect();
            let mut out = vec![0u8; ow * oh * 4];
            unsafe { xrs_image_resample32(inp.as_ptr(), iw as c_int, ih as c_int, 1, out.as_mut_ptr(), ow as c_int, oh as c_int, 1, quality) };
            if ow.max(oh) == 16384 {
                for (i, p) in out.chunks_exact(4).enumerate() {
                    assert_eq!(p[0], (i * 4 / 256) as u8);
                }
            }
        }
    }
}

#[test]
fn mipreduce_matches() {
    let mut r = Rng(7);
    for i in 0..40000 {
        let (w, h) = (r.n(50) as c_int, r.n(12) as c_int);
        let (dw, dh) = ([1, w, w / 2, 0][r.n(4)], [1, h, h / 2, 0][r.n(4)]);
        let (d, dd) = [(1, 1), (1, 1), (1, 1), (1, 1), (2, 1), (4, 2), (1, 3)][r.n(7)];
        let inp = r.bytes((w * h * 4) as usize + 64);
        let (mut sa, mut sb) = ([w, h, d], [w, h, d]);
        // in place, or to another buffer; then the rest of the buffer must stay as it was too
        let (mut a, mut b) = if i % 2 == 0 { (inp.clone(), inp.clone()) } else { (vec![7u8; inp.len()], vec![7u8; inp.len()]) };
        unsafe {
            let src = |p: *mut u8| if i % 2 == 0 { p as *const u8 } else { inp.as_ptr() };
            let (pa, pb) = (sa.as_mut_ptr(), sb.as_mut_ptr());
            C_Image_MipReduce32(src(a.as_mut_ptr()), a.as_mut_ptr(), pa, pa.add(1), pa.add(2), dw, dh, dd);
            xrs_image_mipreduce32(src(b.as_mut_ptr()), b.as_mut_ptr(), pb, pb.add(1), pb.add(2), dw, dh, dd);
        }
        assert_eq!(sa, sb);
        assert!(a == b, "{w}x{h}x{d} -> {dw}x{dh}x{dd}");
        let (la, lb) = logs();
        assert_eq!(la, lb);
    }
}

#[test]
fn normalmap_matches() {
    let mut r = Rng(8);
    for _ in 0..20000 {
        let (w, h) = (r.n(40), r.n(12));
        let mut inp = r.bytes(w * h * 4);
        match r.n(4) {
            0 => inp.fill(r.b()),                                    // flat
            1 => inp.iter_mut().for_each(|b| *b = 100 + *b % 4),     // gentle slopes
            2 => inp.iter_mut().for_each(|b| *b = (*b & 1).wrapping_neg()), // extremes
            _ => {}
        }
        let bump = [4.0, 1.0, 0.0, -0.0, -3.0, f32::NAN, f32::INFINITY, 1e30, 1e-30, 1e-36, 1530.0, f32::from_bits(r.u() << 1), r.u() as f32 / 1e7][r.n(13)];
        let mut a = r.bytes(w * h * 4 + 16);
        let mut b = a.clone();
        unsafe {
            C_Image_HeightmapToNormalmap_BGRA(inp.as_ptr(), a.as_mut_ptr(), w as c_int, h as c_int, 0, bump);
            xrs_image_heightmaptonormalmap(inp.as_ptr(), b.as_mut_ptr(), w as c_int, h as c_int, bump);
        }
        assert!(a == b, "{w}x{h} bumpscale {bump}");
    }
}

#[test]
fn fixtransparent_matches() {
    let mut r = Rng(9);
    let mut changed = 0u64;
    for _ in 0..20000 {
        let (w, h) = (1 + r.n(24) * r.n(2), 1 + r.n(24) * r.n(2));
        let mut a = r.bytes(w * h * 4);
        let solid = [0, 1, 5, 50, 95, 100][r.n(6)];
        for p in a.chunks_exact_mut(4) {
            p[3] = if r.n(100) < solid { [255, 1, r.b()][r.n(3)] } else { 0 };
        }
        let mut b = a.clone();
        let (na, nb) = unsafe { (C_fixtransparentpixels(a.as_mut_ptr(), w as c_int, h as c_int), xrs_image_fixtransparent(b.as_mut_ptr(), w as c_int, h as c_int)) };
        assert_eq!(na, nb, "{w}x{h}");
        assert!(a == b, "{w}x{h}");
        changed += na as u64;
    }
    assert!(changed > 200_000, "{changed}");
}

/// Prints the best of several runs of the C and the Rust, in turns so that other load hits both alike.
fn row(what: &str, mut c: impl FnMut(), mut x: impl FnMut()) {
    let mut best = [f64::MAX; 2];
    let run = |best: &mut f64, f: &mut dyn FnMut()| {
        let t = std::time::Instant::now();
        f();
        *best = best.min(t.elapsed().as_secs_f64() * 1e3);
    };
    for _ in 0..25 {
        run(&mut best[0], &mut c);
        run(&mut best[1], &mut x);
    }
    println!("{what:32} C {:8.3} ms   Rust {:8.3} ms   {:5.2}x", best[0], best[1], best[0] / best[1]);
}

#[test]
#[ignore]
fn bench() {
    let mut r = Rng(10);
    let (w, h) = (1024usize, 1024usize);
    let (wi, hi) = (w as c_int, h as c_int);
    let free = |p: *mut u8| assert_eq!(unsafe { C_image_free(p as _) }, 1);
    let mut dims = (0, 0);
    for (what, kind, size, attr) in [("tga 24", 2u8, 24u8, 0u8), ("tga 32 alpha", 2, 32, 8), ("tga 32 opaque", 2, 32, 0), ("tga paletted", 1, 8, 0), ("tga grey", 3, 8, 0), ("tga rle 24", 10, 24, 0), ("tga rle 32", 10, 32, 8), ("tga rle grey", 11, 8, 0)] {
        let f = tga(&mut r, w, h, kind, size, attr);
        let (p, n) = (f.as_ptr(), f.len() as c_int);
        row(what, || free(unsafe { C_LoadTGA_BGRA(p, n, null_mut()) }), || free(rust_tga(p, n, &mut dims.0, &mut dims.1)));
    }
    let f = pcx(&mut r, w, h);
    let (p, n) = (f.as_ptr(), f.len() as c_int);
    row("pcx", || free(unsafe { C_LoadPCX_BGRA(p, n, null_mut()) }), || free(unsafe { xrs_image_loadpcx(p, n, &mut dims.0, &mut dims.1) }));
    let mut f = [(w as u32).to_le_bytes(), (h as u32).to_le_bytes()].concat();
    f.extend(r.bytes(w * h));
    let (p, n) = (f.as_ptr(), f.len() as c_int);
    row("lmp", || free(unsafe { C_LoadLMP_BGRA(p, n, null_mut()) }), || free(unsafe { xrs_image_loadlmp(p, n, &mut dims.0, &mut dims.1, palette()) }));

    let inp = r.bytes(w * (h + 1) * 4);
    let ip = inp.as_ptr();
    let mut out = vec![0u8; 4 * w * h * 4];
    let o = out.as_mut_ptr();
    for (what, iw, ih, ow, oh, q) in [("resample lerp 1000->1024", 1000, 1000, 1024, 1024, 1), ("resample lerp 512->2048", 512, 512, 2048, 2048, 1), ("resample lerp 1024->600", 1024, 1024, 600, 600, 1), ("resample nearest 1000->1024", 1000, 1000, 1024, 1024, 0), ("resample nearest 512->2048", 512, 512, 2048, 2048, 0)] {
        row(what, || unsafe { C_Image_Resample32(ip, iw, ih, 1, o, ow, oh, 1, q) }, || unsafe { xrs_image_resample32(ip, iw, ih, 1, o, ow, oh, 1, q) });
    }
    for (what, dw, dh) in [("mip both", 1, 1), ("mip width", 1, hi), ("mip height", wi, 1)] {
        let run = |f: unsafe extern "C" fn(*const u8, *mut u8, *mut c_int, *mut c_int, *mut c_int, c_int, c_int, c_int)| move || {
            let mut s = [wi, hi, 1];
            let p = s.as_mut_ptr();
            unsafe { f(ip, o, p, p.add(1), p.add(2), dw, dh, 1) }
        };
        row(what, run(C_Image_MipReduce32), run(xrs_image_mipreduce32));
    }
    // a full mipmap chain of a small texture
    let chain = |f: unsafe extern "C" fn(*const u8, *mut u8, *mut c_int, *mut c_int, *mut c_int, c_int, c_int, c_int)| move || for _ in 0..100 {
        let mut s = [64, 64, 1];
        let p = s.as_mut_ptr();
        while s[0] > 1 {
            unsafe { f(ip, o, p, p.add(1), p.add(2), 1, 1, 1) }
        }
    };
    row("mip chain 64, 100 times", chain(C_Image_MipReduce32), chain(xrs_image_mipreduce32));
    row("normalmap", || unsafe { C_Image_HeightmapToNormalmap_BGRA(ip, o, wi, hi, 0, 4.0) }, || unsafe { xrs_image_heightmaptonormalmap(ip, o, wi, hi, 4.0) });
    for (what, idx, flips, no) in [("mux copy", [0, 1, 2, 3], 0, 4), ("mux rgba<->bgra", [2, 1, 0, 3], 0, 4), ("mux flipy 3 of 4", [2, 1, 0, 3], 2, 3), ("mux flipx", [0, 1, 2, 3], 1, 4), ("mux diagonal", [0, 1, 2, 3], 4, 4), ("mux special", [0, 1, 2, 0x800000ffu32 as c_int], 0, 4)] {
        let (fx, fy, fd) = (flips & 1 != 0, flips & 2 != 0, flips & 4 != 0);
        row(what, || unsafe { C_Image_CopyMux(o, ip, wi, hi, fx, fy, fd, no, 4, idx.as_ptr() as *mut c_int) }, || unsafe { xrs_image_copymux(o, ip, wi, hi, fx, fy, fd, no, 4, idx.as_ptr()) });
    }
    let n = wi * hi;
    let gamma = r.bytes(768);
    let g = gamma.as_ptr();
    row("alpha from blue", || unsafe { C_Image_CopyAlphaFromBlueBGRA(o, ip, wi, hi) }, || unsafe { xrs_image_copyalphafromblue(o, ip, wi, hi) });
    row("gamma rgb", || unsafe { C_Image_GammaRemapRGB(ip, o, n, g, g.add(256), g.add(512)) }, || unsafe { xrs_image_gammaremaprgb(ip, o, n, g, g.add(256), g.add(512)) });
    row("8 bit", || unsafe { C_Image_Copy8bitBGRA(ip, o, n, palette()) }, || unsafe { xrs_image_copy8bit(ip, o, n, palette()) });
    row("8 bit 32x32, 1000 times", || (0..1000).for_each(|_| unsafe { C_Image_Copy8bitBGRA(ip, o, 1024, palette()) }), || (0..1000).for_each(|_| unsafe { xrs_image_copy8bit(ip, o, 1024, palette()) }));
    row("linear from srgb", || unsafe { C_Image_MakeLinearColorsFromsRGB(o, o, n) }, || unsafe { xrs_image_makelinearfromsrgb(o, o, n) });
    row("srgb from linear 16x16 x1000", || (0..1000).for_each(|_| unsafe { C_Image_MakesRGBColorsFromLinear_Lightmap(o, o, 256) }), || (0..1000).for_each(|_| unsafe { xrs_image_makesrgbfromlinear_lightmap(o, o, 256) }));

    let mut img = inp[..512 * 512 * 4].to_vec();
    for (what, radius) in [("fixtrans opaque 512", 400i32), ("fixtrans thin edge 512", 250), ("fixtrans disc 512", 150)] {
        for (i, p) in img.chunks_exact_mut(4).enumerate() {
            let (x, y) = (i as i32 % 512 - 256, i as i32 / 512 - 256);
            p[3] = if x * x + y * y < radius * radius { 255 } else { 0 };
        }
        let (mut a, mut b) = (img.clone(), img.clone());
        row(what, || unsafe { a.copy_from_slice(&img); C_fixtransparentpixels(a.as_mut_ptr(), 512, 512); }, || unsafe { b.copy_from_slice(&img); xrs_image_fixtransparent(b.as_mut_ptr(), 512, 512); });
    }
}
