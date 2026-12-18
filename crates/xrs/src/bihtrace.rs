// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_brush.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Traces through a model's BIH (replaces Mod_CollisionBIH_TraceLineShared in engine/model_brush.c). Exact: the
//! same node order, the same clipped segments (float math in the C's order) and the same leaf tests.

use crate::bih::{Bih, BihLeaf, BihNode, BIH_SPLITX, BIH_UNORDERED};
use crate::collision::{
    xrs_collision_tracebrush_brush, xrs_collision_tracebrush_triangle, xrs_collision_tracepoint_brush, xrs_collision_traceline_brush,
    xrs_collision_traceline_triangle,
};
use crate::sys::colbrushf_t;
use crate::sys::{q3mbrush_s, texture_t, trace_t};
use std::mem::MaybeUninit;

const BIH_BRUSH: i32 = 4;
const BIH_COLLISIONTRIANGLE: i32 = 5;
const BIH_RENDERTRIANGLE: i32 = 6;
const STACK: usize = 1024;

/// What the walk needs of a model, filled in by the C (so the Rust doesn't mirror all of model_t).
#[repr(C)]
pub struct XrsBihModel {
    pub bih: *const Bih,
    pub brushes: *const q3mbrush_s,
    pub collisionvertex3f: *const f32,
    pub collisionelement3i: *const i32,
    pub rendervertex3f: *const f32,
    pub renderelement3i: *const i32,
    pub textures: *const texture_t,
    pub impactnudge: f32,
    /// collision_bih_fullrecursion.integer
    pub fullrecursion: i32,
    /// mod_q3bsp_curves_collisions.integer
    pub curvecollisions: i32,
    /// collision_triangle_bevelsides.integer, collision_triangle_axialsides.integer
    pub trianglebevelsides: i32,
    pub triangleaxialsides: i32,
}

#[inline]
fn lerp(a: &[f32; 3], f: f32, b: &[f32; 3]) -> [f32; 3] {
    [a[0] + f * (b[0] - a[0]), a[1] + f * (b[1] - a[1]), a[2] + f * (b[2] - a[2])]
}

#[inline]
fn overlap(amins: &[f32; 3], amaxs: &[f32; 3], bmins: &[f32; 3], bmaxs: &[f32; 3]) -> bool {
    amins[0] <= bmaxs[0] && amaxs[0] >= bmins[0] && amins[1] <= bmaxs[1] && amaxs[1] >= bmins[1] && amins[2] <= bmaxs[2] && amaxs[2] >= bmins[2]
}

/// per-axis min and max of two points, as the C's min()/max() macros: (a < b ? a : b), (a > b ? a : b)
#[inline]
fn sweep_raw(s: &[f32; 3], e: &[f32; 3]) -> ([f32; 3], [f32; 3]) {
    let mn = |a: f32, b: f32| if a < b { a } else { b };
    let mx = |a: f32, b: f32| if a > b { a } else { b };
    ([mn(s[0], e[0]), mn(s[1], e[1]), mn(s[2], e[2])], [mx(s[0], e[0]), mx(s[1], e[1]), mx(s[2], e[2])])
}

/// the line walk's sweep box: the segment's bounds grown by 1
#[inline]
fn sweep(s: &[f32; 3], e: &[f32; 3]) -> ([f32; 3], [f32; 3]) {
    let (lo, hi) = sweep_raw(s, e);
    ([lo[0] - 1.0, lo[1] - 1.0, lo[2] - 1.0], [hi[0] + 1.0, hi[1] + 1.0, hi[2] + 1.0])
}

/// Clips the segment to [mins, maxs] on one axis as the C does; false when it misses.
#[inline]
fn clip_axis(s: &mut [f32; 3], e: &mut [f32; 3], axis: usize, mins: &[f32; 3], maxs: &[f32; 3]) -> bool {
    let d1 = s[axis] - mins[axis];
    let d2 = e[axis] - mins[axis];
    if d1 < 0.0 {
        if d2 < 0.0 {
            return false;
        }
        let f = d1 / (d1 - d2);
        *s = lerp(s, f, e);
    } else if d2 < 0.0 {
        let f = d1 / (d1 - d2);
        *e = lerp(s, f, e);
    }
    let d1 = maxs[axis] - s[axis];
    let d2 = maxs[axis] - e[axis];
    if d1 < 0.0 {
        if d2 < 0.0 {
            return false;
        }
        let f = d1 / (d1 - d2);
        *s = lerp(s, f, e);
    } else if d2 < 0.0 {
        let f = d1 / (d1 - d2);
        *e = lerp(s, f, e);
    }
    true
}

/// `Mod_CollisionBIH_TraceLineShared` after its start == end and no-nodes checks (the C keeps those).
///
/// # Safety
/// `m` describes a loaded model whose BIH has nodes; trace, start and end valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_bih_traceline(
    m: *const XrsBihModel,
    trace: *mut trace_t,
    start: *const f32,
    end: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
) {
    let m = &*m;
    let bih = &*m.bih;
    let start = &*(start as *const [f32; 3]);
    let end = &*(end as *const [f32; 3]);
    let nodes = std::slice::from_raw_parts(bih.nodes as *const BihNode, bih.numnodes.max(0) as usize);
    let leafs = std::slice::from_raw_parts(bih.leafs as *const BihLeaf, bih.numleafs.max(0) as usize);

    std::ptr::write_bytes(trace, 0, 1);
    let t = &mut *trace;
    t.fraction = 1.0;
    t.hitsupercontentsmask = hitsupercontentsmask;
    t.skipsupercontentsmask = skipsupercontentsmask;
    t.skipmaterialflagsmask = skipmaterialflagsmask;

    let full = m.fullrecursion != 0;
    // (node, segment start, segment end); slots are written before they are read
    let mut stack: [MaybeUninit<(i32, [f32; 3], [f32; 3])>; STACK] = [const { MaybeUninit::uninit() }; STACK];
    stack[0].write((bih.rootnode, *start, *end));
    let mut pos = 1usize;
    while pos > 0 {
        pos -= 1;
        let (nodenum, mut ns, mut ne) = stack[pos].assume_init();
        let node = &nodes[nodenum as usize];
        let (smins, smaxs) = sweep(&ns, &ne);
        if !overlap(&smins, &smaxs, &node.mins, &node.maxs) && !full {
            continue;
        }
        if node.kind != BIH_UNORDERED {
            if pos > STACK - 2 {
                continue; // out of stack
            }
            let axis = (node.kind - BIH_SPLITX) as usize;
            let backmax = f32::from_bits(node.u[3] as u32);
            let frontmin = f32::from_bits(node.u[2] as u32);
            let (mut d1, mut d2, mut d3, mut d4) = (backmax - ns[axis], backmax - ne[axis], ns[axis] - frontmin, ne[axis] - frontmin);
            let f = 1.0f32 / (ne[axis] - ns[axis]);
            if full {
                (d1, d2, d3, d4) = (1.0, 1.0, 1.0, 1.0);
            }
            // back child unless both ends are past backmax; an end that is gets the crossing point
            if !(d1 < 0.0 && d2 < 0.0) {
                let s = if d1 < 0.0 { lerp(&ns, d1 * f, &ne) } else { ns };
                let e = if d2 < 0.0 { lerp(&ns, d1 * f, &ne) } else { ne };
                stack[pos].write((node.u[1], s, e));
                pos += 1;
            }
            if !(d3 < 0.0 && d4 < 0.0) {
                let s = if d3 < 0.0 { lerp(&ns, -d3 * f, &ne) } else { ns };
                let e = if d4 < 0.0 { lerp(&ns, -d3 * f, &ne) } else { ne };
                stack[pos].write((node.u[0], s, e));
                pos += 1;
            }
            continue;
        }
        // clip the line to the node box
        if !clip_axis(&mut ns, &mut ne, 0, &node.mins, &node.maxs)
            || !clip_axis(&mut ns, &mut ne, 1, &node.mins, &node.maxs)
            || !clip_axis(&mut ns, &mut ne, 2, &node.mins, &node.maxs)
        {
            continue;
        }
        let (smins, smaxs) = sweep(&ns, &ne);
        for &child in node.u.iter() {
            if child < 0 {
                break;
            }
            let leaf = &leafs[child as usize];
            if !overlap(&smins, &smaxs, &leaf.mins, &leaf.maxs) {
                continue;
            }
            match leaf.kind {
                BIH_BRUSH => {
                    let brush = (*m.brushes.add(leaf.itemindex as usize)).colbrushf;
                    xrs_collision_traceline_brush(trace, start.as_ptr(), end.as_ptr(), brush, brush, m.impactnudge);
                }
                BIH_COLLISIONTRIANGLE => {
                    if m.curvecollisions == 0 {
                        continue;
                    }
                    let e = m.collisionelement3i.add(3 * leaf.itemindex as usize);
                    let tex = m.textures.add(leaf.textureindex as usize);
                    let v = m.collisionvertex3f;
                    xrs_collision_traceline_triangle(
                        trace, start.as_ptr(), end.as_ptr(),
                        v.add(*e as usize * 3), v.add(*e.add(1) as usize * 3), v.add(*e.add(2) as usize * 3),
                        (*tex).supercontents, (*tex).surfaceflags, tex, m.impactnudge,
                    );
                }
                BIH_RENDERTRIANGLE => {
                    let e = m.renderelement3i.add(3 * leaf.itemindex as usize);
                    let tex = m.textures.add(leaf.textureindex as usize);
                    let v = m.rendervertex3f;
                    xrs_collision_traceline_triangle(
                        trace, start.as_ptr(), end.as_ptr(),
                        v.add(*e as usize * 3), v.add(*e.add(1) as usize * 3), v.add(*e.add(2) as usize * 3),
                        (*tex).supercontents, (*tex).surfaceflags, tex, m.impactnudge,
                    );
                }
                _ => {}
            }
        }
    }
}

/// `Mod_CollisionBIH_TracePoint` (on the collision BIH): only brushes have volume, triangles are skipped.
///
/// # Safety
/// `m.bih` and `m.brushes` describe a loaded model; trace and start valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_bih_tracepoint(
    m: *const XrsBihModel,
    trace: *mut trace_t,
    start: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
) {
    std::ptr::write_bytes(trace, 0, 1);
    let t = &mut *trace;
    t.fraction = 1.0;
    t.hitsupercontentsmask = hitsupercontentsmask;
    t.skipsupercontentsmask = skipsupercontentsmask;
    t.skipmaterialflagsmask = skipmaterialflagsmask;
    let m = &*m;
    let bih = &*m.bih;
    if bih.nodes.is_null() {
        return;
    }
    let nodes = std::slice::from_raw_parts(bih.nodes as *const BihNode, bih.numnodes.max(0) as usize);
    let leafs = std::slice::from_raw_parts(bih.leafs as *const BihLeaf, bih.numleafs.max(0) as usize);
    let p = &*(start as *const [f32; 3]);
    let mut stack = [0i32; STACK];
    stack[0] = bih.rootnode;
    let mut pos = 1usize;
    while pos > 0 {
        pos -= 1;
        let node = &nodes[stack[pos] as usize];
        if !overlap(p, p, &node.mins, &node.maxs) {
            continue;
        }
        if node.kind != BIH_UNORDERED {
            if pos > STACK - 2 {
                continue; // out of stack
            }
            let axis = (node.kind - BIH_SPLITX) as usize;
            if p[axis] >= f32::from_bits(node.u[2] as u32) {
                stack[pos] = node.u[0];
                pos += 1;
            }
            if p[axis] <= f32::from_bits(node.u[3] as u32) {
                stack[pos] = node.u[1];
                pos += 1;
            }
            continue;
        }
        for &child in node.u.iter() {
            if child < 0 {
                break;
            }
            let leaf = &leafs[child as usize];
            if leaf.kind == BIH_BRUSH && overlap(p, p, &leaf.mins, &leaf.maxs) {
                let brush = (*m.brushes.add(leaf.itemindex as usize)).colbrushf;
                xrs_collision_tracepoint_brush(trace, start, brush);
            }
        }
    }
}

/// `Mod_CollisionBIH_TraceBrush` after its optimized-traceline and no-nodes checks (the C keeps those): sweeps a
/// brush through the collision BIH, walking the segment between the brush centres with the box extents added.
///
/// # Safety
/// `m` describes a loaded model whose collision BIH has nodes; trace and brushes valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_bih_tracebrush(
    m: *const XrsBihModel,
    trace: *mut trace_t,
    thisbrush_start: *const colbrushf_t,
    thisbrush_end: *const colbrushf_t,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
) {
    let m = &*m;
    let bih = &*m.bih;
    let nodes = std::slice::from_raw_parts(bih.nodes as *const BihNode, bih.numnodes.max(0) as usize);
    let leafs = std::slice::from_raw_parts(bih.leafs as *const BihLeaf, bih.numleafs.max(0) as usize);
    let (bs, be) = (&*thisbrush_start, &*thisbrush_end);

    std::ptr::write_bytes(trace, 0, 1);
    let t = &mut *trace;
    t.fraction = 1.0;
    t.hitsupercontentsmask = hitsupercontentsmask;
    t.skipsupercontentsmask = skipsupercontentsmask;
    t.skipmaterialflagsmask = skipmaterialflagsmask;

    // tracebox-like parameters for culling: centre segment and the extents around it
    let mut start = [0f32; 3];
    let mut end = [0f32; 3];
    let (mut mins, mut maxs) = ([0f32; 3], [0f32; 3]);
    for k in 0..3 {
        start[k] = 0.5f32 * (bs.mins[k] + bs.maxs[k]);
        end[k] = 0.5f32 * (be.mins[k] + be.maxs[k]);
        let (smin, smax) = (bs.mins[k] - start[k], bs.maxs[k] - start[k]);
        let (emin, emax) = (be.mins[k] - end[k], be.maxs[k] - end[k]);
        mins[k] = if smin < emin { smin } else { emin };
        maxs[k] = if smax > emax { smax } else { emax };
    }
    let sweepbox = |s: &[f32; 3], e: &[f32; 3]| {
        let (lo, hi) = sweep_raw(s, e);
        (
            [lo[0] + mins[0] - 1.0, lo[1] + mins[1] - 1.0, lo[2] + mins[2] - 1.0],
            [hi[0] + maxs[0] + 1.0, hi[1] + maxs[1] + 1.0, hi[2] + maxs[2] + 1.0],
        )
    };

    let mut stack: [MaybeUninit<(i32, [f32; 3], [f32; 3])>; STACK] = [const { MaybeUninit::uninit() }; STACK];
    stack[0].write((bih.rootnode, start, end));
    let mut pos = 1usize;
    while pos > 0 {
        pos -= 1;
        let (nodenum, mut ns, mut ne) = stack[pos].assume_init();
        let node = &nodes[nodenum as usize];
        let (smins, smaxs) = sweepbox(&ns, &ne);
        if !overlap(&smins, &smaxs, &node.mins, &node.maxs) {
            continue;
        }
        if node.kind != BIH_UNORDERED {
            if pos > STACK - 2 {
                continue; // out of stack
            }
            let axis = (node.kind - BIH_SPLITX) as usize;
            let backmax = f32::from_bits(node.u[3] as u32);
            let frontmin = f32::from_bits(node.u[2] as u32);
            let d1 = backmax - mins[axis] - ns[axis];
            let d2 = backmax - mins[axis] - ne[axis];
            let d3 = ns[axis] - (frontmin - maxs[axis]);
            let d4 = ne[axis] - (frontmin - maxs[axis]);
            let f = 1.0f32 / (ne[axis] - ns[axis]);
            if !(d1 < 0.0 && d2 < 0.0) {
                let s = if d1 < 0.0 { lerp(&ns, d1 * f, &ne) } else { ns };
                let e = if d2 < 0.0 { lerp(&ns, d1 * f, &ne) } else { ne };
                stack[pos].write((node.u[1], s, e));
                pos += 1;
            }
            if !(d3 < 0.0 && d4 < 0.0) {
                let s = if d3 < 0.0 { lerp(&ns, -d3 * f, &ne) } else { ns };
                let e = if d4 < 0.0 { lerp(&ns, -d3 * f, &ne) } else { ne };
                stack[pos].write((node.u[0], s, e));
                pos += 1;
            }
            continue;
        }
        // clip the centre segment to the node box grown by the extents (Minkowski sum)
        let bigmins = [node.mins[0] - maxs[0], node.mins[1] - maxs[1], node.mins[2] - maxs[2]];
        let bigmaxs = [node.maxs[0] - mins[0], node.maxs[1] - mins[1], node.maxs[2] - mins[2]];
        if !clip_axis(&mut ns, &mut ne, 0, &bigmins, &bigmaxs)
            || !clip_axis(&mut ns, &mut ne, 1, &bigmins, &bigmaxs)
            || !clip_axis(&mut ns, &mut ne, 2, &bigmins, &bigmaxs)
        {
            continue;
        }
        let (smins, smaxs) = sweepbox(&ns, &ne);
        for &child in node.u.iter() {
            if child < 0 {
                break;
            }
            let leaf = &leafs[child as usize];
            if !overlap(&smins, &smaxs, &leaf.mins, &leaf.maxs) {
                continue;
            }
            let (v, el) = match leaf.kind {
                BIH_BRUSH => {
                    let brush = (*m.brushes.add(leaf.itemindex as usize)).colbrushf;
                    xrs_collision_tracebrush_brush(trace, bs, be, brush, brush, m.impactnudge);
                    continue;
                }
                BIH_COLLISIONTRIANGLE if m.curvecollisions != 0 => (m.collisionvertex3f, m.collisionelement3i),
                BIH_RENDERTRIANGLE => (m.rendervertex3f, m.renderelement3i),
                _ => continue,
            };
            let e = el.add(3 * leaf.itemindex as usize);
            let tex = m.textures.add(leaf.textureindex as usize);
            xrs_collision_tracebrush_triangle(
                trace, bs, be,
                v.add(*e as usize * 3), v.add(*e.add(1) as usize * 3), v.add(*e.add(2) as usize * 3),
                (*tex).supercontents, (*tex).surfaceflags, tex, m.impactnudge, m.trianglebevelsides, m.triangleaxialsides,
            );
        }
    }
}
