// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The trace cache: the Rust port against the engine's C on the same stream of lookups over many frames (repeats,
//! near misses, growth past 128 slots, stale slots, the byte sequence wrapping, the cache switched off and on).
//! Compared: every returned trace, how many traces really ran, and the cached/traced statistics.
#![cfg(feature = "difftest")]

use xrs::sys::{matrix4x4_t, model_t, trace_t};
use xrs::tracecache::*;

extern "C" {
    fn C_Collision_Cache_Init(pool: *mut std::ffi::c_void);
    fn C_Collision_Cache_Reset(resetlimits: bool);
    fn C_Collision_Cache_NewFrame();
    fn C_Collision_Cache_ClipLineToGenericEntitySurfaces(t: *mut trace_t, m: *mut model_t, mx: *mut matrix4x4_t, imx: *mut matrix4x4_t, s: *const f32, e: *const f32, h: i32, sk: i32, sm: i32);
    fn C_Collision_Cache_ClipLineToWorldSurfaces(t: *mut trace_t, m: *mut model_t, s: *const f32, e: *const f32, h: i32, sk: i32, sm: i32);
    fn xrs_test_refstat(cached: i32) -> i32;
    static mut xrs_test_stats: [i32; 2];
    static mut xrs_test_traces: i32;
    static mut collision_cache: xrs::sys::cvar_t;
}

struct Rng(u64);
impl Rng {
    fn u(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
}

#[test]
fn cache_matches() {
    let mut rng = Rng(7);
    unsafe {
        C_Collision_Cache_Init(std::ptr::null_mut());
        xrs_cache_init(std::ptr::null_mut());
        let models = [8usize as *mut model_t, 16usize as *mut model_t, 24usize as *mut model_t];
        let mut mats: Vec<matrix4x4_t> = (0..4).map(|k| matrix4x4_t { m: [[1.0, 0.0, 0.0, k as f32 * 8.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, -0.0], [0.0, 0.0, 0.0, 1.0]] }).collect();
        let (mut hits, mut ctr, mut rtr) = (0, 0, 0);
        for frame in 0..1200 {
            if frame % 97 == 50 {
                collision_cache.integer = 0; // off for a while: the cache shrinks to one slot
            }
            if frame % 97 == 60 {
                collision_cache.integer = 1;
            }
            if frame == 700 {
                C_Collision_Cache_Reset(true);
                xrs_cache_reset(true);
            }
            C_Collision_Cache_NewFrame();
            xrs_cache_newframe();
            // a working set that grows and shrinks over time, past 128 slots at times
            let set = 20 + (frame * 7 % 400) as u32;
            for _ in 0..(rng.u() % 300) {
                let k = rng.u() % set;
                let s = [(k % 13) as f32 * 4.0, (k / 13) as f32, if k % 5 == 0 { -0.0 } else { 0.0 }];
                let e = [s[0] + 64.0, s[1] - 32.0, (k % 3) as f32];
                let h = (k % 4) as i32;
                let (mut tc, mut tr): (trace_t, trace_t) = (std::mem::zeroed(), std::mem::zeroed());
                let before = xrs_test_traces;
                if k % 3 == 0 {
                    C_Collision_Cache_ClipLineToWorldSurfaces(&mut tc, models[(k % 2) as usize], s.as_ptr(), e.as_ptr(), h, 1, 2);
                    ctr += xrs_test_traces - before;
                    let before = xrs_test_traces;
                    xrs_cache_clip_line_to_world_surfaces(&mut tr, models[(k % 2) as usize], s.as_ptr(), e.as_ptr(), h, 1, 2);
                    rtr += xrs_test_traces - before;
                } else {
                    let mi = (k % 4) as usize;
                    let m: *mut matrix4x4_t = &mut mats[mi];
                    C_Collision_Cache_ClipLineToGenericEntitySurfaces(&mut tc, models[(k % 3) as usize], m, m, s.as_ptr(), e.as_ptr(), h, 0, 4);
                    ctr += xrs_test_traces - before;
                    let before = xrs_test_traces;
                    xrs_cache_clip_line_to_generic_entity_surfaces(&mut tr, models[(k % 3) as usize], m, m, s.as_ptr(), e.as_ptr(), h, 0, 4);
                    rtr += xrs_test_traces - before;
                }
                let bc = std::slice::from_raw_parts(&tc as *const trace_t as *const u8, std::mem::size_of::<trace_t>());
                let br = std::slice::from_raw_parts(&tr as *const trace_t as *const u8, std::mem::size_of::<trace_t>());
                assert_eq!(bc, br, "trace differs, frame {frame}");
                assert_eq!(ctr, rtr, "traces run differ, frame {frame}");
            }
            if frame % 50 == 0 {
                mats[3].m[0][3] += 1.0; // an entity that moved
            }
            assert_eq!(xrs_test_refstat(1), xrs_test_stats[1], "cached count, frame {frame}");
            assert_eq!(xrs_test_refstat(0), xrs_test_stats[0], "traced count, frame {frame}");
            hits = xrs_test_stats[1];
        }
        assert!(hits > 50_000 && ctr > 20_000, "hits {hits}, traces {ctr}");
    }
}
