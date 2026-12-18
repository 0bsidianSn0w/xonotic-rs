// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The client traces (CL_TracePoint/Line/Box, CL_GenericHitSuperContentsMask): the Rust port against the engine's
//! C, both run on the same random client state (network brush models and players, CSQC entities with random
//! fields: owners, clip groups, monsters, point-sized boxes, every solid and move type, bad owner numbers) and
//! the same fake clip functions, which log every call's arguments and return traces derived from them.
//! Compared: the returned trace, the entity number hit, the full call log, the console.
#![cfg(feature = "difftest")]

use std::ptr::{addr_of_mut, null_mut};
use xrs::cltrace::*;
use xrs::sys::*;

extern "C" {
    fn C_CL_TracePoint(start: *const f32, type_: i32, pass: *mut prvm_edict_t, h: i32, s: i32, sm: i32, nb: bool, np: bool, hne: *mut i32, hc: bool) -> trace_t;
    fn C_CL_TraceLine(start: *const f32, end: *const f32, type_: i32, pass: *mut prvm_edict_t, h: i32, s: i32, sm: i32, extend: f32, nb: bool, np: bool, hne: *mut i32, hc: bool, hs: bool) -> trace_t;
    fn C_CL_TraceBox(start: *const f32, mins: *const f32, maxs: *const f32, end: *const f32, type_: i32, pass: *mut prvm_edict_t, h: i32, s: i32, sm: i32, extend: f32, nb: bool, np: bool, hne: *mut i32, hc: bool) -> trace_t;
    fn C_CL_GenericHitSuperContentsMask(pass: *const prvm_edict_t) -> i32;
    fn xrs_test_log2_take(out: *mut u64, max: usize) -> usize;
    fn xrs_test_log_take(out: *mut u8, max: usize) -> usize;
    fn xrs_test_hullround(m: *mut model_t, a: *const f32, b: *const f32, c: *mut f32, d: *mut f32);
    static mut xrs_test_touch: [*mut prvm_edict_t; 64];
    static mut xrs_test_ntouch: i32;
    static mut xrs_test_models: [*mut model_t; 64];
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
    fn f(&mut self, scale: f32) -> f32 {
        (self.u() as f32 / u32::MAX as f32 - 0.5) * scale
    }
    fn v(&mut self, scale: f32) -> [f32; 3] {
        // sometimes on the 1/8 grid, so equal coordinates happen
        if self.n(3) == 0 {
            [(self.f(scale) * 8.0).round() / 8.0, (self.f(scale) * 8.0).round() / 8.0, (self.f(scale) * 8.0).round() / 8.0]
        } else {
            [self.f(scale), self.f(scale), self.f(scale)]
        }
    }
}

const NED: usize = 48;
const NFIELDS: usize = 24;
// field offsets used by the test VM
const F_SOLID: i32 = 0;
const F_OWNER: i32 = 1;
const F_CLIPGROUP: i32 = 2;
const F_MINS: i32 = 3;
const F_MAXS: i32 = 6;
const F_FLAGS: i32 = 9;
const F_ORIGIN: i32 = 10;
const F_ANGLES: i32 = 13;
const F_DPHIT: i32 = 16;

fn take() -> (Vec<u64>, Vec<u8>) {
    let mut l = vec![0u64; 1 << 16];
    let n = unsafe { xrs_test_log2_take(l.as_mut_ptr(), l.len()) };
    l.truncate(n);
    let mut c = vec![0u8; 65536];
    let m = unsafe { xrs_test_log_take(c.as_mut_ptr(), c.len()) };
    c.truncate(m);
    (l, c)
}

fn bytes(t: &trace_t) -> &[u8] {
    unsafe { std::slice::from_raw_parts(t as *const trace_t as *const u8, std::mem::size_of::<trace_t>()) }
}

#[test]
fn client_traces_match() {
    let mut rng = Rng(99);
    unsafe {
        // the VM: edicts with their fields and engine-private parts
        let mut fields = vec![0f32; NED * NFIELDS];
        let mut privs: Vec<edict_engineprivate_s> = (0..NED).map(|_| std::mem::zeroed()).collect();
        let mut edicts: Vec<prvm_edict_t> = (0..NED).map(|_| std::mem::zeroed()).collect();
        for i in 0..NED {
            edicts[i].fields.fp = fields.as_mut_ptr().add(i * NFIELDS);
            edicts[i].priv_.server = &mut privs[i];
        }
        let prog = addr_of_mut!(prvm_prog_list[1]);
        (*prog).edicts = edicts.as_mut_ptr();
        (*prog).max_edicts = NED as i32;
        let fo = &mut (*prog).fieldoffsets;
        fo.solid = F_SOLID;
        fo.owner = F_OWNER;
        fo.clipgroup = F_CLIPGROUP;
        fo.mins = F_MINS;
        fo.maxs = F_MAXS;
        fo.flags = F_FLAGS;
        fo.origin = F_ORIGIN;
        fo.angles = F_ANGLES;
        fo.dphitcontentsmask = F_DPHIT;

        // the client: network entities, players, scores
        let mut ents: Vec<entity_t> = (0..64).map(|_| std::mem::zeroed()).collect();
        let mut active = vec![0u8; 64];
        let mut scores: Vec<scoreboard_t> = (0..16).map(|_| std::mem::zeroed()).collect();
        let mut bmodels = vec![0i32; 16];
        let mut world: Box<model_t> = Box::new(std::mem::zeroed());
        let c = &mut *addr_of_mut!(cl);
        c.entities = ents.as_mut_ptr();
        c.entities_active = active.as_mut_ptr();
        c.scores = scores.as_mut_ptr();
        c.brushmodel_entities = bmodels.as_mut_ptr();

        let (mut runs, mut csqc_clips, mut net_clips) = (0, 0, 0);
        for case in 0..30_000 {
            // a new scene every 50 traces
            if case % 50 == 0 {
                for v in fields.iter_mut() {
                    *v = 0.0;
                }
                for i in 1..NED {
                    let f = &mut fields[i * NFIELDS..(i + 1) * NFIELDS];
                    f[F_SOLID as usize] = [0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 2.5, -1.0][rng.n(8) as usize];
                    f[F_OWNER as usize] = f32::from_bits(match rng.n(10) { 0 => 1000, 1 => u32::MAX, _ => rng.n(NED as u32) });
                    f[F_CLIPGROUP as usize] = [0.0, 0.0, 1.0, 2.0, 1.5, f32::NAN][rng.n(6) as usize];
                    let o = rng.v(512.0);
                    let (mn, mx) = if rng.n(4) == 0 { ([0.0; 3], [0.0; 3]) } else { (rng.v(32.0).map(|x| -x.abs()), rng.v(32.0).map(|x| x.abs())) };
                    f[F_MINS as usize..F_MINS as usize + 3].copy_from_slice(&mn);
                    f[F_MAXS as usize..F_MAXS as usize + 3].copy_from_slice(&mx);
                    f[F_FLAGS as usize] = [0.0, 32.0, 33.0, 1.0, 3e9, f32::NAN][rng.n(6) as usize];
                    f[F_ORIGIN as usize..F_ORIGIN as usize + 3].copy_from_slice(&o);
                    let a = if rng.n(2) == 0 { [0.0; 3] } else { rng.v(360.0) };
                    f[F_ANGLES as usize..F_ANGLES as usize + 3].copy_from_slice(&a);
                    f[F_DPHIT as usize] = [0.0, 0.0, 0.0, 1.0, 33.0, 4e9][rng.n(6) as usize];
                    xrs_test_models[i] = if rng.n(3) == 0 { null_mut() } else { (0x1000 + i * 64) as *mut model_t };
                }
                let nt = rng.n(20) as usize;
                xrs_test_ntouch = nt as i32;
                for k in 0..nt {
                    xrs_test_touch[k] = edicts.as_mut_ptr().add(rng.n(NED as u32) as usize);
                }
                c.worldmodel = match rng.n(3) {
                    0 => null_mut(),
                    _ => &mut *world,
                };
                world.brush.RoundUpToHullSize = if rng.n(2) == 0 { None } else { Some(xrs_test_hullround) };
                c.maxclients = 1 + rng.n(15) as i32;
                c.playerentity = 1 + rng.n(c.maxclients as u32) as i32;
                c.playerstandmins = [-16.0, -16.0, -24.0];
                c.playerstandmaxs = [16.0, 16.0, 45.0];
                for i in 0..64 {
                    let r = &mut ents[i].render;
                    let o = rng.v(512.0);
                    r.matrix = matrix4x4_t { m: [[1.0, 0.0, 0.0, o[0]], [0.0, 1.0, 0.0, o[1]], [0.0, 0.0, 1.0, o[2]], [0.0, 0.0, 0.0, 1.0]] };
                    r.inversematrix = matrix4x4_t { m: [[1.0, 0.0, 0.0, -o[0]], [0.0, 1.0, 0.0, -o[1]], [0.0, 0.0, 1.0, -o[2]], [0.0, 0.0, 0.0, 1.0]] };
                    let e = rng.v(64.0).map(|x| x.abs() + 1.0);
                    r.mins = [o[0] - e[0], o[1] - e[1], o[2] - e[2]];
                    r.maxs = [o[0] + e[0], o[1] + e[1], o[2] + e[2]];
                    r.model = (0x9000 + i * 64) as *mut model_t;
                    active[i] = (rng.n(4) != 0) as u8;
                }
                for s in scores.iter_mut() {
                    s.name[0] = if rng.n(5) == 0 { 0 } else { b'p' as _ };
                    s.frags = [0, 3, -666, -616][rng.n(4) as usize];
                }
                c.num_brushmodel_entities = rng.n(16) as i32;
                for b in bmodels.iter_mut() {
                    *b = 1 + rng.n(63) as i32;
                }
                gamemode = if rng.n(4) == 0 { gamemode_t::GAME_NEXUIZ } else { gamemode_t::GAME_XONOTIC };
                sv_debugmove.integer = (rng.n(10) == 0) as i32;
            }

            let mode = rng.n(3) as i32;
            let start = rng.v(600.0);
            let end = match rng.n(5) {
                0 => start,
                _ => rng.v(600.0),
            };
            let (mins, maxs) = match rng.n(4) {
                0 => {
                    let m = rng.v(8.0);
                    (m, m)
                }
                _ => (rng.v(32.0).map(|x| -x.abs()), rng.v(32.0).map(|x| x.abs())),
            };
            let type_ = rng.n(5) as i32;
            let pass = match rng.n(4) {
                0 => null_mut(),
                1 => edicts.as_mut_ptr(),
                _ => edicts.as_mut_ptr().add(rng.n(NED as u32) as usize),
            };
            let (h, s, sm) = (rng.u() as i32, rng.n(4) as i32, rng.n(4) as i32);
            let extend = [0.0, 16.0, 1.5][rng.n(3) as usize];
            let (nb, np, hc, hs) = (rng.n(2) == 0, rng.n(2) == 0, rng.n(4) != 0, rng.n(2) == 0);
            let want_hne = rng.n(3) != 0;
            let (mut hc_, mut hr) = (-5i32, -5i32);
            let pc = if want_hne { &mut hc_ as *mut i32 } else { null_mut() };
            let pr = if want_hne { &mut hr as *mut i32 } else { null_mut() };

            let tc = match mode {
                MODE_POINT => C_CL_TracePoint(start.as_ptr(), type_, pass, h, s, sm, nb, np, pc, hc),
                MODE_LINE => C_CL_TraceLine(start.as_ptr(), end.as_ptr(), type_, pass, h, s, sm, extend, nb, np, pc, hc, hs),
                _ => C_CL_TraceBox(start.as_ptr(), mins.as_ptr(), maxs.as_ptr(), end.as_ptr(), type_, pass, h, s, sm, extend, nb, np, pc, hc),
            };
            let (lc, cc) = take();
            let mut tr: trace_t = std::mem::zeroed();
            xrs_cl_trace(&mut tr, mode, start.as_ptr(), mins.as_ptr(), maxs.as_ptr(), end.as_ptr(), type_, pass, h, s, sm, extend, nb, np, pr, hc, mode == MODE_LINE && hs);
            let (lr, cr) = take();
            assert_eq!(lc, lr, "call log differs, case {case} mode {mode}");
            assert_eq!(cc, cr, "console differs, case {case}");
            assert_eq!(bytes(&tc), bytes(&tr), "trace differs, case {case} mode {mode}");
            assert_eq!(hc_, hr, "hit entity differs, case {case}");
            runs += 1;
            csqc_clips += lc.iter().filter(|&&x| x == 10).count();
            net_clips += lc.windows(2).filter(|w| w[0] == 7 && w[1] == 0).count();

            // the hit contents mask of a random passedict
            let e = if rng.n(5) == 0 { std::ptr::null() } else { edicts.as_ptr().add(rng.n(NED as u32) as usize) };
            assert_eq!(C_CL_GenericHitSuperContentsMask(e), xrs_cl_generic_hit_supercontents_mask(e), "mask, case {case}");
        }
        assert!(runs == 30_000 && csqc_clips > 5_000 && net_clips > 5_000, "csqc model lookups {csqc_clips}, network combines {net_clips}");
    }
}
