// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Brushes built from planes: the Rust port against the engine's C, on q3map-style brushes (6 axial planes first,
//! then bevels and slanted cuts), redundant planes, open plane sets and overfull ones; console output compared too.
#![cfg(feature = "difftest")]

use xrs::brushbuild::xrs_collision_newbrushfromplanes;
use xrs::sys::{colbrushf_t, colplanef_t, texture_t};

extern "C" {
    fn C_Collision_NewBrushFromPlanes(pool: *mut std::ffi::c_void, n: i32, planes: *const colplanef_t, sc: i32, q3: i32, t: *const texture_t, hasaabb: i32) -> *mut colbrushf_t;
    fn xrs_test_log_take(out: *mut u8, max: usize) -> usize;
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn f(&mut self, scale: f32) -> f32 {
        (self.u() as f32 / u32::MAX as f32 - 0.5) * scale
    }
}

fn log() -> Vec<u8> {
    let mut b = vec![0u8; 65536];
    let n = unsafe { xrs_test_log_take(b.as_mut_ptr(), b.len()) };
    b.truncate(n);
    b
}

fn plane(n: [f32; 3], d: f32, i: usize, tex: &[texture_t]) -> colplanef_t {
    let mut p: colplanef_t = unsafe { std::mem::zeroed() };
    p.__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], d];
    p.q3surfaceflags = i as i32;
    p.texture = &tex[i % tex.len()];
    p
}

/// The brush's whole allocation, pointers made relative to it. Without what only the port has: 2 instead of 1 in
/// `hasaabbplanes`, and in the padding of each plane how far the brush reaches along it.
unsafe fn image(b: *mut colbrushf_t) -> Vec<u8> {
    let br = &*b;
    let size = std::mem::size_of::<colbrushf_t>() + 12 * br.numpoints as usize + 12 * br.numedgedirs as usize + 32 * br.numplanes as usize + 4 * br.numtriangles as usize * 3;
    let mut v = std::slice::from_raw_parts(b as *const u8, size).to_vec();
    let base = b as usize;
    // fix up the four self pointers by offset (planes, edgedirs, points, elements)
    let fix = |v: &mut Vec<u8>, at: usize, p: usize| v[at..at + 8].copy_from_slice(&((p - base) as u64).to_le_bytes());
    fix(&mut v, std::mem::offset_of!(colbrushf_t, planes), br.planes as usize);
    fix(&mut v, std::mem::offset_of!(colbrushf_t, edgedirs), br.edgedirs as usize);
    fix(&mut v, std::mem::offset_of!(colbrushf_t, points), br.points as usize);
    fix(&mut v, std::mem::offset_of!(colbrushf_t, elements), br.elements as usize);
    let at = std::mem::offset_of!(colbrushf_t, hasaabbplanes);
    v[at..at + 4].copy_from_slice(&((br.hasaabbplanes != 0) as i32).to_le_bytes());
    for i in 0..br.numplanes as usize {
        let at = br.planes as usize - base + i * 32 + 28;
        v[at..at + 4].fill(0);
    }
    v
}

#[test]
fn brushes_match() {
    let mut rng = Rng(42);
    let tex: Vec<texture_t> = (0..4).map(|_| unsafe { std::mem::zeroed() }).collect();
    let (mut built, mut failed) = (0, 0);
    for i in 0..20_000 {
        let c = [(rng.f(8192.0) / 8.0).round() * 8.0, (rng.f(8192.0) / 8.0).round() * 8.0, (rng.f(2048.0) / 8.0).round() * 8.0];
        let x = [(rng.f(512.0).abs() / 8.0).round() * 8.0 + 8.0, (rng.f(512.0).abs() / 8.0).round() * 8.0 + 8.0, (rng.f(256.0).abs() / 8.0).round() * 8.0 + 8.0];
        let mut ps = Vec::new();
        let axial = i % 4 != 3;
        if axial {
            // q3map order: -x +x -y +y -z +z (shuffled sometimes)
            let mut ax = vec![
                ([-1.0, 0.0, 0.0], -(c[0] - x[0])), ([1.0, 0.0, 0.0], c[0] + x[0]),
                ([0.0, -1.0, 0.0], -(c[1] - x[1])), ([0.0, 1.0, 0.0], c[1] + x[1]),
                ([0.0, 0.0, -1.0], -(c[2] - x[2])), ([0.0, 0.0, 1.0], c[2] + x[2]),
            ];
            if i % 5 == 0 {
                ax.swap(0, 5);
                ax.swap(2, 3);
            }
            if i % 11 == 0 {
                ax.truncate(4); // open: not a closed brush
            }
            for (k, (n, d)) in ax.into_iter().enumerate() {
                ps.push(plane(n, d, k, &tex));
            }
        }
        // slanted cuts and bevels through the box
        for k in 0..(rng.u() % if axial { 4 } else { 9 }) as usize {
            let n = if i % 7 == 0 { [0.70710677, 0.0, 0.70710677] } else { [rng.f(2.0), rng.f(2.0), rng.f(2.0)] };
            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-3);
            let n = [n[0] / l, n[1] / l, n[2] / l];
            let d = n[0] * c[0] + n[1] * c[1] + n[2] * c[2] + rng.f(400.0).abs() * if i % 13 == 0 { -1.0 } else { 1.0 };
            ps.push(plane(n, d, 6 + k, &tex));
        }
        if i % 17 == 0 && !ps.is_empty() {
            let dup = ps[0];
            ps.push(dup); // redundant
        }
        if i % 997 == 0 && !ps.is_empty() {
            while ps.len() < 300 {
                let p = ps[ps.len() % 6.min(ps.len())];
                ps.push(p); // too many planes
            }
        }
        let hasaabb = (i % 2) as i32;
        let bc = unsafe { C_Collision_NewBrushFromPlanes(std::ptr::null_mut(), ps.len() as i32, ps.as_ptr(), 1, 5, &tex[0], hasaabb) };
        let lc = log();
        let br = unsafe { xrs_collision_newbrushfromplanes(std::ptr::null_mut(), ps.len() as i32, ps.as_ptr(), 1, 5, &tex[0], hasaabb) };
        let lr = log();
        assert_eq!(String::from_utf8_lossy(&lc), String::from_utf8_lossy(&lr), "console differs, case {i}");
        assert_eq!(bc.is_null(), br.is_null(), "built or not differs, case {i}");
        if bc.is_null() {
            failed += 1;
            continue;
        }
        unsafe {
            assert_eq!(image(bc), image(br), "brush differs, case {i}");
            #[cfg(target_arch = "x86_64")]
            assert_eq!((*br).hasaabbplanes, hasaabb * 2, "case {i}");
            if (*br).hasaabbplanes == 2 {
                let points = std::slice::from_raw_parts((*br).points, (*br).numpoints as usize);
                for k in 0..(*br).numplanes as usize {
                    let p = (*br).planes.add(k);
                    let n = (*p).__bindgen_anon_1.normal_and_dist;
                    // furthestplanedist_float
                    let far = points.iter().map(|p| p.v[0] * n[0] + p.v[1] * n[1] + p.v[2] * n[2]).reduce(|a, b| if a > b { a } else { b }).unwrap_or(0.0);
                    assert_eq!((*(p as *const f32).add(7)).to_bits(), far.to_bits(), "reach of plane {k}, case {i}");
                }
            }
        }
        built += 1;
    }
    assert!(built > 10_000 && failed > 50, "built {built}, failed {failed}");
}
