// Copyright (C) 2026 xonotic-rs contributors
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! BIH: the Rust port against the engine's original bih.c, on random, clustered and degenerate leaf sets.
#![cfg(feature = "difftest")]

use std::os::raw::c_int;
use xrs::bih::{Bih, BihLeaf, BihNode, BIH_Build, BIH_GetTriangleListForBox};

extern "C" {
    fn C_BIH_Build(bih: *mut Bih, numleafs: c_int, leafs: *mut BihLeaf, maxnodes: c_int, nodes: *mut BihNode, s: *mut c_int, t: *mut c_int) -> c_int;
    fn C_BIH_GetTriangleListForBox(bih: *const Bih, max: c_int, idx: *mut c_int, surf: *mut c_int, mins: *const f32, maxs: *const f32) -> c_int;
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn f(&mut self, scale: f32) -> f32 {
        (self.next() as f32 / u32::MAX as f32 - 0.5) * scale
    }
}

fn leaves(rng: &mut Rng, n: usize, mode: u32) -> Vec<BihLeaf> {
    (0..n)
        .map(|i| {
            let (c, e) = match mode {
                0 => ([rng.f(8192.0), rng.f(8192.0), rng.f(2048.0)], [rng.f(64.0).abs(), rng.f(64.0).abs(), rng.f(64.0).abs()]),
                1 => ([rng.f(16.0).round() * 64.0, rng.f(16.0).round() * 64.0, 0.0], [32.0, 32.0, 8.0]), // grid: many ties
                2 => ([0.0, 0.0, 0.0], [1.0, 1.0, 1.0]),                                                 // all identical
                _ => ([rng.f(1e6), rng.f(1e-3), rng.f(1.0)], [0.0, rng.f(1e-6).abs(), 0.0]),           // extreme scales
            };
            BihLeaf {
                kind: 4 + (rng.next() % 3) as c_int,
                mins: [c[0] - e[0], c[1] - e[1], c[2] - e[2]],
                maxs: [c[0] + e[0], c[1] + e[1], c[2] + e[2]],
                textureindex: i as c_int,
                surfaceindex: (i / 7) as c_int,
                itemindex: i as c_int,
            }
        })
        .collect()
}

fn bytes<T>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, std::mem::size_of_val(v)) }
}

fn build(c: bool, l: &mut [BihLeaf], maxnodes: usize) -> (Bih, Vec<BihNode>, c_int) {
    let n = l.len();
    let mut nodes = vec![BihNode { kind: 7, mins: [9.0; 3], maxs: [9.0; 3], u: [5; 8] }; maxnodes];
    let (mut s, mut t) = (vec![0; n], vec![0; n]);
    let mut b: Bih = unsafe { std::mem::zeroed() };
    let e = unsafe {
        if c {
            C_BIH_Build(&mut b, n as c_int, l.as_mut_ptr(), maxnodes as c_int, nodes.as_mut_ptr(), s.as_mut_ptr(), t.as_mut_ptr())
        } else {
            BIH_Build(&mut b, n as c_int, l.as_mut_ptr(), maxnodes as c_int, nodes.as_mut_ptr(), s.as_mut_ptr(), t.as_mut_ptr())
        }
    };
    (b, nodes, e)
}

#[test]
fn same_tree_and_queries() {
    let mut rng = Rng(12345);
    let mut checked = 0;
    for round in 0..400 {
        let mode = round % 4;
        let n = 1 + (rng.next() % if round % 10 == 0 { 20000 } else { 600 }) as usize;
        let base = leaves(&mut rng, n, mode);
        // enough nodes, and sometimes too few (the out-of-nodes path)
        let maxnodes = if round % 7 == 3 { (n / 8).max(1) } else { n * 2 + 1 };
        let (mut lc, mut lr) = (base.clone(), base.clone());
        let (bc, nc, ec) = build(true, &mut lc, maxnodes);
        let (br, nr, er) = build(false, &mut lr, maxnodes);
        assert_eq!(ec, er, "error, round {round}");
        assert_eq!((bc.numnodes, bc.rootnode, bc.error), (br.numnodes, br.rootnode, br.error), "round {round}");
        assert_eq!(bytes(&bc.mins), bytes(&br.mins));
        assert_eq!(bytes(&bc.maxs), bytes(&br.maxs));
        assert_eq!(bytes(&nc), bytes(&nr), "nodes differ, round {round} n {n} mode {mode}");
        if ec != 0 {
            continue; // the C walks a broken tree in that case; callers don't query it
        }
        for q in 0..50 {
            let c = [rng.f(9000.0), rng.f(9000.0), rng.f(2500.0)];
            let e = [rng.f(800.0).abs(), rng.f(800.0).abs(), rng.f(300.0).abs()];
            let (mins, maxs) = ([c[0] - e[0], c[1] - e[1], c[2] - e[2]], [c[0] + e[0], c[1] + e[1], c[2] + e[2]]);
            let max = if q % 5 == 0 { 3 } else { 4096 };
            let (mut ic, mut sc, mut ir, mut sr) = (vec![-9; max], vec![-9; max], vec![-9; max], vec![-9; max]);
            let surf = q % 2 == 0;
            let kc = unsafe { C_BIH_GetTriangleListForBox(&bc, max as c_int, ic.as_mut_ptr(), if surf { sc.as_mut_ptr() } else { std::ptr::null_mut() }, mins.as_ptr(), maxs.as_ptr()) };
            let kr = unsafe { BIH_GetTriangleListForBox(&br, max as c_int, ir.as_mut_ptr(), if surf { sr.as_mut_ptr() } else { std::ptr::null_mut() }, mins.as_ptr(), maxs.as_ptr()) };
            assert_eq!(kc, kr, "count, round {round} query {q}");
            assert_eq!(ic, ir);
            assert_eq!(sc, sr);
            checked += 1;
        }
    }
    assert!(checked > 10000);
}
