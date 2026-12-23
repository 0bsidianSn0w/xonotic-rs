// Copyright (C) 2002-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/collision.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Line traces against convex brushes and triangles (replaces Collision_TraceLineBrushFloat and
//! Collision_TraceLineTriangleFloat in engine/collision.c). Game logic: results must equal the C bit for bit, so
//! every expression keeps the C's order and its float/double conversions (trace fractions and start depths are
//! double, brush math is float).

use crate::sys::{colbrushf_t, colplanef_t, colpointf_t, texture_t, trace_t};
use crate::v4::V4;

#[cfg(target_arch = "x86_64")]
mod sweep;
#[cfg(target_arch = "x86_64")]
pub(crate) use sweep::{fit, Mover};

/// `hasaabbplanes` of a map brush whose planes also carry how far the brush reaches along them (`plane_furthest`).
/// The C only tests it for zero.
pub(crate) const PLANES_WITH_FURTHEST: i32 = 2;

/// `isaabb` of a box from `xrs_collision_brushforbox`: points, planes and edge directions are those of an axis-aligned
/// box, in that function's order (moving the brush keeps that). The C only tests it for zero.
const STANDARD_BOX: i32 = 2;

/// Where a map brush keeps `furthestplanedist_float` of its own points along a plane's normal: in the 4 bytes at the
/// end of colplanef_t that are padding in the C, next to the normal. Only valid in the brush's own allocation.
#[inline(always)]
#[cfg(target_arch = "x86_64")]
pub(crate) fn plane_furthest(p: *const colplanef_t) -> *const f32 {
    const _: () = assert!(std::mem::size_of::<colplanef_t>() == 32 && std::mem::offset_of!(colplanef_t, __bindgen_anon_1) == 12);
    (p as *const f32).wrapping_add(7)
}

#[inline]
fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[inline]
fn cross(a: &[f32; 3], b: &[f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[inline]
fn sub(a: &[f32; 3], b: &[f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// the C `bound(0, x, 1)` with int constants: a float result
#[inline]
fn bound01(x: f32) -> f32 {
    if x >= 0.0 {
        if x < 1.0 {
            x
        } else {
            1.0
        }
    } else {
        0.0
    }
}

#[inline]
unsafe fn material_flags(t: *const texture_t) -> i32 {
    if t.is_null() {
        0
    } else {
        (*t).currentmaterialflags
    }
}

/// `Collision_TraceLineBrushFloat` without its collision_debug_tracelineasbox path (the C wrapper keeps that).
///
/// # Safety
/// Valid trace, 3-float start/end, and brushes with `numplanes` planes each (other_end has at least as many as
/// other_start).
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_traceline_brush(
    trace: *mut trace_t,
    linestart: *const f32,
    lineend: *const f32,
    other_start: *const colbrushf_t,
    other_end: *const colbrushf_t,
    impactnudge: f32,
) {
    let trace = &mut *trace;
    let linestart = &*(linestart as *const [f32; 3]);
    let lineend = &*(lineend as *const [f32; 3]);
    let os = &*other_start;
    let oe = &*other_end;
    let numplanes = os.numplanes.max(0) as usize;
    let splanes = std::slice::from_raw_parts(os.planes, numplanes);
    let eplanes = std::slice::from_raw_parts(oe.planes, numplanes);

    let mut hitq3surfaceflags = 0;
    let (mut enterfrac, mut leavefrac, mut enterfrac2) = (-1f32, 1f32, -1f32);
    let mut newimpactplane = [0f32; 4];
    let mut hittexture: *const texture_t = std::ptr::null();
    let mut startdepth = 1f32;
    let mut startdepthnormal = [0f32; 3];
    let mut starttexture: *const texture_t = std::ptr::null();

    for nplane in 0..numplanes {
        let sp = &splanes[nplane];
        let ep = &eplanes[nplane];
        let spn = sp.__bindgen_anon_1.normal_and_dist;
        let epn = ep.__bindgen_anon_1.normal_and_dist;
        let startplane = spn;
        let endplane = epn;
        let startdist = dot(linestart, &[startplane[0], startplane[1], startplane[2]]) - startplane[3];
        let enddist = dot(lineend, &[endplane[0], endplane[1], endplane[2]]) - endplane[3];

        // aside from collisions, this is also used for error correction
        if startdist <= 0.0 && (startdepth < startdist || startdepth == 1.0) {
            startdepth = startdist;
            startdepthnormal = [startplane[0], startplane[1], startplane[2]];
            starttexture = sp.texture;
        }

        if startdist > enddist {
            // moving into brush
            if enddist > 0.0 {
                return;
            }
            if startdist > 0.0 {
                // enter
                let imove = 1.0f32 / (startdist - enddist);
                let f = startdist * imove;
                if enterfrac < f {
                    enterfrac = f;
                    if enterfrac > leavefrac {
                        return;
                    }
                    enterfrac2 = (startdist - impactnudge) * imove;
                    if enterfrac2 as f64 >= trace.fraction {
                        return;
                    }
                    let ie = 1.0f32 - enterfrac;
                    newimpactplane[0] = startplane[0] * ie + endplane[0] * enterfrac;
                    newimpactplane[1] = startplane[1] * ie + endplane[1] * enterfrac;
                    newimpactplane[2] = startplane[2] * ie + endplane[2] * enterfrac;
                    newimpactplane[3] = startplane[3] * ie + endplane[3] * enterfrac;
                    hitq3surfaceflags = sp.q3surfaceflags;
                    hittexture = sp.texture;
                }
            }
        } else {
            // moving out of brush
            if startdist > 0.0 {
                return;
            }
            if enddist > 0.0 {
                // leave
                let f = startdist / (startdist - enddist);
                if leavefrac > f {
                    leavefrac = f;
                    if enterfrac > leavefrac {
                        return;
                    }
                }
            }
        }
    }

    // the trace overlaps the brush: it was not rejected above
    if enterfrac > -1.0 {
        // started outside: a collision
        if (trace.hitsupercontentsmask & os.supercontents) != 0
            && (trace.skipsupercontentsmask & os.supercontents) == 0
            && (trace.skipmaterialflagsmask & material_flags(hittexture)) == 0
        {
            trace.hitsupercontents = os.supercontents;
            trace.hitq3surfaceflags = hitq3surfaceflags;
            trace.hittexture = hittexture;
            trace.fraction = bound01(enterfrac2) as f64;
            trace.plane.normal_and_dist = newimpactplane;
        }
    } else {
        // started inside
        trace.startsupercontents |= os.supercontents;
        if (trace.hitsupercontentsmask & os.supercontents) != 0
            && (trace.skipsupercontentsmask & os.supercontents) == 0
            && (trace.skipmaterialflagsmask & material_flags(starttexture)) == 0
        {
            trace.startsolid = true;
            if leavefrac < 1.0 {
                trace.allsolid = true;
            }
            trace.plane.normal_and_dist = newimpactplane;
            if trace.startdepth > startdepth as f64 {
                trace.startdepth = startdepth as f64;
                trace.startdepthnormal = [startdepthnormal[0] as f64, startdepthnormal[1] as f64, startdepthnormal[2] as f64];
                trace.starttexture = starttexture;
            }
        }
    }
}

/// `Collision_TraceLineTriangleFloat` (clockwise triangles; callers swap point0 and point2 for the other winding).
///
/// # Safety
/// Valid trace and texture, 3-float points.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_traceline_triangle(
    trace: *mut trace_t,
    linestart: *const f32,
    lineend: *const f32,
    point0: *const f32,
    point1: *const f32,
    point2: *const f32,
    supercontents: i32,
    q3surfaceflags: i32,
    texture: *const texture_t,
    impactnudge: f32,
) {
    let trace = &mut *trace;
    let linestart = &*(linestart as *const [f32; 3]);
    let lineend = &*(lineend as *const [f32; 3]);
    let p0 = &*(point0 as *const [f32; 3]);
    let p1 = &*(point1 as *const [f32; 3]);
    let p2 = &*(point2 as *const [f32; 3]);

    let edge01 = sub(p0, p1);
    let edge21 = sub(p2, p1);
    let faceplanenormal = cross(&edge01, &edge21);
    // degenerate triangle
    let faceplanenormallength2 = dot(&faceplanenormal, &faceplanenormal);
    if faceplanenormallength2 < 0.0001f32 {
        return;
    }
    let faceplanedist = dot(p0, &faceplanenormal);
    // starts behind: no collision (traces only hit the front)
    let d1 = dot(&faceplanenormal, linestart);
    if d1 <= faceplanedist {
        return;
    }
    let d2 = dot(&faceplanenormal, lineend);
    if d2 >= faceplanedist {
        return;
    }
    let d = 1.0f32 / (d1 - d2);
    let f = (d1 - faceplanedist) * d;
    let f2 = f - impactnudge * d;
    if f2 as f64 >= trace.fraction {
        return;
    }
    let impact = [
        linestart[0] + f * (lineend[0] - linestart[0]),
        linestart[1] + f * (lineend[1] - linestart[1]),
        linestart[2] + f * (lineend[2] - linestart[2]),
    ];
    // outside an edge: no collision
    let edgenormal = cross(&edge01, &faceplanenormal);
    if dot(&impact, &edgenormal) > dot(p1, &edgenormal) {
        return;
    }
    let edgenormal = cross(&faceplanenormal, &edge21);
    if dot(&impact, &edgenormal) > dot(p2, &edgenormal) {
        return;
    }
    let edge02 = sub(p0, p2);
    let edgenormal = cross(&faceplanenormal, &edge02);
    if dot(&impact, &edgenormal) > dot(p0, &edgenormal) {
        return;
    }
    if (supercontents & trace.hitsupercontentsmask) == 0
        || (supercontents & trace.skipsupercontentsmask) != 0
        || ((*texture).currentmaterialflags & trace.skipmaterialflagsmask) != 0
    {
        return;
    }
    trace.fraction = f2 as f64;
    // the C: d = 1.0 / sqrt(length2), double math stored into a float
    let d = (1.0f64 / (faceplanenormallength2 as f64).sqrt()) as f32;
    trace.plane.normal_and_dist = [faceplanenormal[0] * d, faceplanenormal[1] * d, faceplanenormal[2] * d, faceplanedist * d];
    trace.hitsupercontents = supercontents;
    trace.hitq3surfaceflags = q3surfaceflags;
    trace.hittexture = texture;
}

/// `Collision_TracePointBrushFloat`: is the point inside the brush (sets startsolid and the start depth).
///
/// # Safety
/// Valid trace, 3-float point, brush with `numplanes` planes.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_tracepoint_brush(trace: *mut trace_t, linestart: *const f32, other_start: *const colbrushf_t) {
    let trace = &mut *trace;
    let p = &*(linestart as *const [f32; 3]);
    let os = &*other_start;
    let planes = std::slice::from_raw_parts(os.planes, os.numplanes.max(0) as usize);
    let mut startdepth = 1f32;
    let mut startdepthnormal = [0f32; 3];
    let mut starttexture: *const texture_t = std::ptr::null();
    for pl in planes {
        let sp = pl.__bindgen_anon_1.normal_and_dist;
        let startdist = dot(p, &[sp[0], sp[1], sp[2]]) - sp[3];
        if startdist > 0.0 {
            return;
        }
        if startdepth < startdist || startdepth == 1.0 {
            startdepth = startdist;
            startdepthnormal = [sp[0], sp[1], sp[2]];
            starttexture = pl.texture;
        }
    }
    // inside
    trace.startsupercontents |= os.supercontents;
    if (trace.hitsupercontentsmask & os.supercontents) != 0
        && (trace.skipsupercontentsmask & os.supercontents) == 0
        && (trace.skipmaterialflagsmask & material_flags(starttexture)) == 0
    {
        trace.startsolid = true;
        trace.allsolid = true;
        trace.plane.normal_and_dist = [0.0; 4];
        if trace.startdepth > startdepth as f64 {
            trace.startdepth = startdepth as f64;
            trace.startdepthnormal = [startdepthnormal[0] as f64, startdepthnormal[1] as f64, startdepthnormal[2] as f64];
            trace.starttexture = starttexture;
        }
    }
}

/// Without vector code: the brush that moves, and the scalar sweeps.
#[cfg(not(target_arch = "x86_64"))]
pub(crate) struct Mover(*const colbrushf_t, *const colbrushf_t);

#[cfg(not(target_arch = "x86_64"))]
impl Mover {
    /// # Safety
    /// Valid brushes with the same counts, which outlive the Mover.
    pub(crate) unsafe fn new(ts: *const colbrushf_t, te: *const colbrushf_t) -> Mover {
        Mover(ts, te)
    }
    /// # Safety
    /// Valid trace and brush.
    pub(crate) unsafe fn brush(&self, trace: *mut trace_t, other: *const colbrushf_t, impactnudge: f32) {
        brush_brush_scalar(trace, self.0, self.1, other, other, impactnudge);
    }
    /// # Safety
    /// Valid trace, 3-float vertices.
    pub(crate) unsafe fn triangle(&self, trace: *mut trace_t, v: [*const f32; 3], surface: &Surface, sides: TriangleSides, impactnudge: f32) {
        brush_triangle_scalar(trace, self.0, self.1, v, surface, sides, impactnudge);
    }
}

const EDGECROSS_MINLENGTH2: f32 = 1.0f32 / 4194304.0f32;

/// `nearestplanedist_float`: the smallest distance of the points along the normal (0 without points)
#[inline]
fn nearest(n: &[f32; 3], pts: &[colpointf_t]) -> f32 {
    let Some((first, rest)) = pts.split_first() else { return 0.0 };
    let mut best = dot(&first.v, n);
    for p in rest {
        let d = dot(&p.v, n);
        best = if best < d { best } else { d };
    }
    best
}

/// `furthestplanedist_float`
#[inline]
pub(crate) fn furthest(n: &[f32; 3], pts: &[colpointf_t]) -> f32 {
    let Some((first, rest)) = pts.split_first() else { return 0.0 };
    let mut best = dot(&first.v, n);
    for p in rest {
        let d = dot(&p.v, n);
        best = if best > d { best } else { d };
    }
    best
}

/// the C `VectorNormalize` macro: float length², double 1/sqrt, stored back as float
#[inline]
fn normalize(v: &mut [f32; 3]) {
    let mut il = dot(v, v);
    if il != 0.0 {
        il = (1.0f64 / (il as f64).sqrt()) as f32;
    }
    v[0] *= il;
    v[1] *= il;
    v[2] *= il;
}

#[inline]
unsafe fn slice<'a, T>(p: *const T, n: i32) -> &'a [T] {
    if n <= 0 || p.is_null() {
        &[]
    } else {
        std::slice::from_raw_parts(p, n as usize)
    }
}

/// `Collision_TraceBrushBrushFloat`: sweeps one convex brush (trace_start -> trace_end) against another (other,
/// possibly moving). Start and end of each pair have the same plane, point and edge counts.
///
/// # Safety
/// Valid trace and brushes.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_tracebrush_brush(
    trace: *mut trace_t,
    trace_start: *const colbrushf_t,
    trace_end: *const colbrushf_t,
    other_start: *const colbrushf_t,
    other_end: *const colbrushf_t,
    impactnudge: f32,
) {
    if other_start == other_end && (*other_start).hasaabbplanes == PLANES_WITH_FURTHEST {
        Mover::new(trace_start, trace_end).brush(trace, other_start, impactnudge);
    } else {
        brush_brush_scalar(trace, trace_start, trace_end, other_start, other_end, impactnudge);
    }
}

/// The 8 points of a box (turned or not), one coordinate per vector, for `nearestplanedist_float`.
struct Points8([[V4; 3]; 2]);

impl Points8 {
    #[inline(always)]
    unsafe fn new(points: &[colpointf_t]) -> Points8 {
        let half = |p: &[colpointf_t]| {
            // (4 floats of a point and the next one, but not past the last)
            let at = |i: usize| V4::load(p[i].v.as_ptr());
            let [x, y, z, _] = V4::transpose(at(0), at(1), at(2), V4::load3(p[3].v.as_ptr()));
            [x, y, z]
        };
        Points8([half(&points[..4]), half(&points[4..8])])
    }
    /// The smallest in the C's order, which decides between zeros of different sign.
    #[inline(always)]
    fn nearest(&self, n: &[f32; 3]) -> f32 {
        let n = n.map(V4::splat);
        let [a, b] = [&self.0[0], &self.0[1]].map(|p| (p[0] * n[0] + p[1] * n[1] + p[2] * n[2]).array());
        let mut best = a[0];
        for d in [a[1], a[2], a[3], b[0], b[1], b[2], b[3]] {
            best = if best < d { best } else { d };
        }
        best
    }
}

/// The C's loop as it is, for any pair of brushes. Only what is the same at the start and at the end (planes of a
/// brush that doesn't move, directions of one that doesn't turn) is not computed twice.
unsafe fn brush_brush_scalar(
    trace: *mut trace_t,
    trace_start: *const colbrushf_t,
    trace_end: *const colbrushf_t,
    other_start: *const colbrushf_t,
    other_end: *const colbrushf_t,
    impactnudge: f32,
) {
    let trace = &mut *trace;
    let (ts, te, os, oe) = (&*trace_start, &*trace_end, &*other_start, &*other_end);
    let tracenumedgedirs = ts.numedgedirs;
    let numplanes1 = os.numplanes;
    let mut numplanes2 = numplanes1 + ts.numplanes;
    let mut numplanes3 = numplanes2 + ts.numedgedirs * os.numedgedirs * 2;
    // AABB against compiled brushes, which begin with the AABB planes and have the bevels for it
    if ts.isaabb != 0 && os.hasaabbplanes != 0 {
        numplanes2 = numplanes1;
        numplanes3 = numplanes1;
    }
    let tsp = slice(ts.points, ts.numpoints);
    let tep = slice(te.points, ts.numpoints);
    let osp = slice(os.points, os.numpoints);
    let oep = slice(oe.points, os.numpoints);

    let mut hitq3surfaceflags = 0;
    let (mut enterfrac, mut leavefrac, mut enterfrac2) = (-1f32, 1f32, -1f32);
    let mut newimpactplane = [0f32; 4];
    let mut hittexture: *const texture_t = std::ptr::null();
    let mut startdepth = 1f32;
    let mut startdepthnormal = [0f32; 3];
    let mut starttexture: *const texture_t = std::ptr::null();

    let fixed = std::ptr::eq(other_start, other_end);
    let same = |a: &[f32; 3], b: &[f32; 3]| a.map(f32::to_bits) == b.map(f32::to_bits);

    let box8 = (tsp.len() == 8 && tep.len() == 8).then(|| (Points8::new(tsp), Points8::new(tep)));

    let mut nplane = 0;
    while nplane < numplanes3 {
        let (mut sp, mut ep): ([f32; 3], [f32; 3]);
        let nplane2;
        if nplane < numplanes1 {
            nplane2 = nplane;
            let a = (*os.planes.add(nplane2 as usize)).__bindgen_anon_1.normal_and_dist;
            let b = (*oe.planes.add(nplane2 as usize)).__bindgen_anon_1.normal_and_dist;
            sp = [a[0], a[1], a[2]];
            ep = [b[0], b[1], b[2]];
        } else if nplane < numplanes2 {
            nplane2 = nplane - numplanes1;
            let a = (*ts.planes.add(nplane2 as usize)).__bindgen_anon_1.normal_and_dist;
            let b = (*te.planes.add(nplane2 as usize)).__bindgen_anon_1.normal_and_dist;
            sp = [a[0], a[1], a[2]];
            ep = [b[0], b[1], b[2]];
        } else {
            // an edge direction from each brush, crossed
            nplane2 = nplane - numplanes2;
            let mut nedge1 = nplane2 >> 1;
            let nedge2 = nedge1 / tracenumedgedirs;
            nedge1 -= nedge2 * tracenumedgedirs;
            let tse = &(*ts.edgedirs.add(nedge1 as usize)).v;
            let tee = &(*te.edgedirs.add(nedge1 as usize)).v;
            let ose = &(*os.edgedirs.add(nedge2 as usize)).v;
            let oee = &(*oe.edgedirs.add(nedge2 as usize)).v;
            let odd = nplane2 & 1 != 0;
            sp = if odd { cross(tse, ose) } else { cross(ose, tse) };
            if dot(&sp, &sp) < EDGECROSS_MINLENGTH2 {
                nplane += 1;
                continue; // degenerate
            }
            if fixed && same(tse, tee) {
                normalize(&mut sp);
                ep = sp;
            } else {
                ep = if odd { cross(tee, oee) } else { cross(oee, tee) };
                if dot(&ep, &ep) < EDGECROSS_MINLENGTH2 {
                    nplane += 1;
                    continue;
                }
                normalize(&mut sp);
                normalize(&mut ep);
            }
        }
        let startplane = [sp[0], sp[1], sp[2], furthest(&sp, osp)];
        let endplane = [ep[0], ep[1], ep[2], if fixed && same(&sp, &ep) { startplane[3] } else { furthest(&ep, oep) }];
        let (near, endnear) = match &box8 {
            Some((s, e)) => (s.nearest(&sp), e.nearest(&ep)),
            None => (nearest(&sp, tsp), nearest(&ep, tep)),
        };
        let startdist = near - startplane[3];
        let enddist = endnear - endplane[3];

        // aside from collisions, this is also used for error correction
        if startdist <= 0.0 && nplane < numplanes1 && (startdepth < startdist || startdepth == 1.0) {
            startdepth = startdist;
            startdepthnormal = sp;
            starttexture = (*os.planes.add(nplane2 as usize)).texture;
        }

        if startdist > enddist {
            // moving into brush
            if enddist > 0.0 {
                return;
            }
            if startdist >= 0.0 {
                let imove = 1.0f32 / (startdist - enddist);
                let f = startdist * imove;
                if enterfrac < f {
                    enterfrac = f;
                    if enterfrac > leavefrac {
                        return;
                    }
                    enterfrac2 = (startdist - impactnudge) * imove;
                    if enterfrac2 as f64 >= trace.fraction {
                        return;
                    }
                    let ie = 1.0f32 - enterfrac;
                    newimpactplane[0] = startplane[0] * ie + endplane[0] * enterfrac;
                    newimpactplane[1] = startplane[1] * ie + endplane[1] * enterfrac;
                    newimpactplane[2] = startplane[2] * ie + endplane[2] * enterfrac;
                    newimpactplane[3] = startplane[3] * ie + endplane[3] * enterfrac;
                    if nplane < numplanes1 {
                        let p = &*os.planes.add(nplane as usize);
                        hitq3surfaceflags = p.q3surfaceflags;
                        hittexture = p.texture;
                    } else if nplane < numplanes2 {
                        let p = &*ts.planes.add((nplane - numplanes1) as usize);
                        hitq3surfaceflags = p.q3surfaceflags;
                        hittexture = p.texture;
                    } else {
                        hitq3surfaceflags = os.q3surfaceflags;
                        hittexture = os.texture;
                    }
                }
            }
        } else {
            // moving out of brush
            if startdist >= 0.0 {
                return;
            }
            if enddist > 0.0 {
                let f = startdist / (startdist - enddist);
                if leavefrac > f {
                    leavefrac = f;
                    if enterfrac > leavefrac {
                        return;
                    }
                }
            }
        }
        nplane += 1;
    }

    if enterfrac > -1.0 {
        if (trace.hitsupercontentsmask & os.supercontents) != 0
            && (trace.skipsupercontentsmask & os.supercontents) == 0
            && (trace.skipmaterialflagsmask & material_flags(hittexture)) == 0
        {
            trace.hitsupercontents = os.supercontents;
            trace.hitq3surfaceflags = hitq3surfaceflags;
            trace.hittexture = hittexture;
            trace.fraction = bound01(enterfrac2) as f64;
            trace.plane.normal_and_dist = newimpactplane;
        }
    } else {
        trace.startsupercontents |= os.supercontents;
        if (trace.hitsupercontentsmask & os.supercontents) != 0
            && (trace.skipsupercontentsmask & os.supercontents) == 0
            && (trace.skipmaterialflagsmask & material_flags(starttexture)) == 0
        {
            trace.startsolid = true;
            if leavefrac < 1.0 {
                trace.allsolid = true;
            }
            trace.plane.normal_and_dist = newimpactplane;
            if trace.startdepth > startdepth as f64 {
                trace.startdepth = startdepth as f64;
                trace.startdepthnormal = [startdepthnormal[0] as f64, startdepthnormal[1] as f64, startdepthnormal[2] as f64];
                trace.starttexture = starttexture;
            }
        }
    }
}

/// `Collision_SnapCopyPoints` with COLLISION_SNAPSCALE 32: floor(v * 32 + 0.5) * (1/32). The C does that in double,
/// but the floor of a float is a float and 1/32 only changes its exponent, so float gives the same (and needs no call
/// of libm's floor, which SSE2 has no instruction for).
#[inline]
fn snap(v: f32) -> f32 {
    let x = v * 32.0f32 + 0.5f32;
    // from 2^23 every float is whole
    let floor = if x.abs() < 8388608.0 {
        let t = x as i32 as f32;
        t - (t > x) as i32 as f32
    } else {
        x
    };
    floor * (1.0f32 / 32.0f32)
}

#[inline]
fn add(a: &[f32; 3], b: &[f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Side-plane rule of `Collision_CalcPlanesForTriangleBrushFloat` (collision_triangle_bevelsides / _axialsides)
#[derive(Clone, Copy, PartialEq)]
pub enum TriangleSides {
    Bevel,
    Axial,
    Perpendicular,
}

/// the axis with the largest component, the first of equals
#[inline]
fn main_axis(n: &[f32; 3]) -> usize {
    let mut best = 0;
    for i in 1..3 {
        if n[best].abs() < n[i].abs() {
            best = i;
        }
    }
    best
}

/// `Collision_CalcPlanesForTriangleBrushFloat` (without its developer_extra validation): the 5 planes and 3 edge
/// directions of a triangle's brush; returns the plane count (0 for a degenerate triangle, which keeps `edges`).
fn triangle_planes(p: &[[f32; 3]; 3], planes: &mut [[f32; 4]; 5], edges: &mut [[f32; 3]; 3], sides: TriangleSides) -> i32 {
    let (a, b, c) = (&p[0], &p[1], &p[2]);
    let mut n0 = [
        (a[1] - b[1]) * (c[2] - b[2]) - (a[2] - b[2]) * (c[1] - b[1]),
        (a[2] - b[2]) * (c[0] - b[0]) - (a[0] - b[0]) * (c[2] - b[2]),
        (a[0] - b[0]) * (c[1] - b[1]) - (a[1] - b[1]) * (c[0] - b[0]),
    ];
    if dot(&n0, &n0) < 0.0001f32 {
        planes[0][..3].copy_from_slice(&n0);
        return 0;
    }
    normalize(&mut n0);
    let d0 = dot(a, &n0);
    planes[0] = [n0[0], n0[1], n0[2], d0];
    planes[1] = [-n0[0], -n0[1], -n0[2], -d0];
    let edge0 = sub(c, a);
    let edge1 = sub(a, b);
    let edge2 = sub(b, c);
    *edges = [edge0, edge1, edge2];
    let mut s = [[0f32; 3]; 3];
    match sides {
        TriangleSides::Bevel => {
            for (k, e) in [edge0, edge1, edge2].iter().enumerate() {
                s[k] = cross(e, &n0);
                normalize(&mut s[k]);
            }
            for k in 0..3 {
                s[k] = add(&s[k], &n0);
                normalize(&mut s[k]);
            }
        }
        TriangleSides::Axial => {
            let best = main_axis(&n0);
            let mut pn = [0f32; 3];
            pn[best] = if n0[best] < 0.0 { -1.0 } else { 1.0 };
            for (k, e) in [edge0, edge1, edge2].iter().enumerate() {
                let mut pe = *e;
                pe[best] = 0.0;
                s[k] = cross(&pe, &pn);
                normalize(&mut s[k]);
            }
        }
        TriangleSides::Perpendicular => {
            for (k, e) in [edge0, edge1, edge2].iter().enumerate() {
                s[k] = cross(e, &n0);
                normalize(&mut s[k]);
            }
        }
    }
    planes[2] = [s[0][0], s[0][1], s[0][2], dot(c, &s[0])];
    planes[3] = [s[1][0], s[1][1], s[1][2], dot(a, &s[1])];
    planes[4] = [s[2][0], s[2][1], s[2][2], dot(b, &s[2])];
    5
}

/// what a triangle's brush is made of besides its shape
pub(crate) struct Surface {
    pub supercontents: i32,
    pub q3surfaceflags: i32,
    pub texture: *const texture_t,
}

impl TriangleSides {
    /// from the integer values of collision_triangle_bevelsides and collision_triangle_axialsides
    pub(crate) fn new(bevelsides: i32, axialsides: i32) -> TriangleSides {
        if bevelsides != 0 {
            TriangleSides::Bevel
        } else if axialsides != 0 {
            TriangleSides::Axial
        } else {
            TriangleSides::Perpendicular
        }
    }
}

/// `Collision_TraceBrushTriangleFloat`: sweeps a brush against one triangle (as a thin 5-plane brush).
///
/// # Safety
/// Valid trace, brushes, 3-float vertices.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_tracebrush_triangle(
    trace: *mut trace_t,
    thisbrush_start: *const colbrushf_t,
    thisbrush_end: *const colbrushf_t,
    v0: *const f32,
    v1: *const f32,
    v2: *const f32,
    supercontents: i32,
    q3surfaceflags: i32,
    texture: *const texture_t,
    impactnudge: f32,
    bevelsides: i32,
    axialsides: i32,
) {
    let surface = Surface { supercontents, q3surfaceflags, texture };
    Mover::new(thisbrush_start, thisbrush_end).triangle(trace, [v0, v1, v2], &surface, TriangleSides::new(bevelsides, axialsides), impactnudge);
}

/// `Collision_TraceBrushTriangleMeshFloat`: sweeps a brush against a mesh. `stride` > 0: `bbox6f` has bounds for
/// each `stride` triangles; 0: each triangle's own bounds are tested; < 0: no test.
///
/// # Safety
/// Valid trace, brushes and mesh arrays, 3-float segment bounds (which are not read when `stride` < 0).
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_tracebrush_trianglemesh(
    trace: *mut trace_t,
    thisbrush_start: *const colbrushf_t,
    thisbrush_end: *const colbrushf_t,
    numtriangles: i32,
    element3i: *const i32,
    vertex3f: *const f32,
    stride: i32,
    bbox6f: *const f32,
    supercontents: i32,
    q3surfaceflags: i32,
    texture: *const texture_t,
    segmentmins: *const f32,
    segmentmaxs: *const f32,
    impactnudge: f32,
    bevelsides: i32,
    axialsides: i32,
) {
    let surface = Surface { supercontents, q3surfaceflags, texture };
    let sides = TriangleSides::new(bevelsides, axialsides);
    let mover = Mover::new(thisbrush_start, thisbrush_end);
    let triangles = slice(element3i as *const [i32; 3], numtriangles);
    let corners = |t: &[i32; 3]| t.map(|i| vertex3f.offset(i as isize * 3));
    if stride > 0 {
        for (i, group) in triangles.chunks(stride as usize).enumerate() {
            let (b, lo, hi) = (&*(bbox6f.add(i * 6) as *const [f32; 6]), &*(segmentmins as *const [f32; 3]), &*(segmentmaxs as *const [f32; 3]));
            // BoxesOverlap
            if (0..3).all(|k| b[k] <= hi[k] && b[k + 3] >= lo[k]) {
                for t in group {
                    mover.triangle(trace, corners(t), &surface, sides, impactnudge);
                }
            }
        }
    } else {
        let bounds = (stride == 0).then(|| (V4::load3(segmentmins), V4::load3(segmentmaxs)));
        for t in triangles {
            let v = corners(t);
            if let Some((lo, hi)) = &bounds {
                if !triangle_overlaps(v, *lo, *hi) {
                    continue;
                }
            }
            mover.triangle(trace, v, &surface, sides, impactnudge);
        }
    }
}

/// `TriangleBBoxOverlapsBox` (touching is not overlapping)
#[inline(always)]
unsafe fn triangle_overlaps(v: [*const f32; 3], lo: V4, hi: V4) -> bool {
    let v = v.map(|p| V4::load3(p));
    v[0].min(v[1].min(v[2])).lt3(hi) && lo.lt3(v[0].max(v[1].max(v[2])))
}

/// A brush against a triangle through the triangle's brush, as the C does it.
unsafe fn brush_triangle_scalar(
    trace: *mut trace_t,
    thisbrush_start: *const colbrushf_t,
    thisbrush_end: *const colbrushf_t,
    v: [*const f32; 3],
    surface: &Surface,
    sides: TriangleSides,
    impactnudge: f32,
) {
    let &Surface { supercontents, q3surfaceflags, texture } = surface;
    let v = v.map(|p| &*(p as *const [f32; 3]));
    let p: [[f32; 3]; 3] = std::array::from_fn(|i| [snap(v[i][0]), snap(v[i][1]), snap(v[i][2])]);
    // Collision_CalcEdgeDirsForPolygonBrushFloat first: what a degenerate triangle keeps
    let mut edges = [sub(&p[1], &p[0]), sub(&p[2], &p[1]), sub(&p[0], &p[2])];
    let mut pl = [[0f32; 4]; 5];
    let numplanes = triangle_planes(&p, &mut pl, &mut edges, sides);

    let mut points: [colpointf_t; 3] = std::array::from_fn(|i| colpointf_t { v: p[i] });
    let mut edgedirs: [colpointf_t; 3] = std::array::from_fn(|i| colpointf_t { v: edges[i] });
    let mut planes: [colplanef_t; 5] = std::array::from_fn(|i| {
        let mut x: colplanef_t = std::mem::zeroed();
        x.__bindgen_anon_1.normal_and_dist = pl[i];
        x.q3surfaceflags = q3surfaceflags;
        x.texture = texture;
        x
    });
    let mut brush: colbrushf_t = std::mem::zeroed();
    brush.numpoints = 3;
    brush.numedgedirs = 3;
    brush.numplanes = numplanes;
    brush.points = points.as_mut_ptr();
    brush.edgedirs = edgedirs.as_mut_ptr();
    brush.planes = planes.as_mut_ptr();
    brush.supercontents = supercontents;
    brush.q3surfaceflags = q3surfaceflags;
    brush.texture = texture;
    brush_brush_scalar(trace, thisbrush_start, thisbrush_end, &brush, &brush, impactnudge);
}

/// `Collision_BrushForBox`: a box (or, when mins == maxs, a point) as a brush with its own storage; the brush's
/// bounds are the box grown by 1.
///
/// # Safety
/// Valid output box brush and 3-float mins/maxs.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_brushforbox(
    boxbrush: *mut crate::sys::colboxbrushf_s,
    mins: *const f32,
    maxs: *const f32,
    supercontents: i32,
    q3surfaceflags: i32,
    texture: *const texture_t,
) {
    std::ptr::write_bytes(boxbrush, 0, 1);
    let bb = &mut *boxbrush;
    let mins = *(mins as *const [f32; 3]);
    let maxs = *(maxs as *const [f32; 3]);
    let b = &mut bb.brush;
    b.isaabb = 1;
    b.hasaabbplanes = 1;
    b.points = bb.points.as_mut_ptr();
    b.edgedirs = bb.edgedirs.as_mut_ptr();
    b.planes = bb.planes.as_mut_ptr();
    if mins == maxs {
        // point brush (== on floats, as VectorCompare)
        b.numpoints = 1;
        bb.points[0].v = mins;
    } else {
        b.isaabb = STANDARD_BOX;
        b.numpoints = 8;
        b.numedgedirs = 3;
        b.numplanes = 6;
        for i in 0..8 {
            bb.points[i].v = [
                if i & 1 != 0 { maxs[0] } else { mins[0] },
                if i & 2 != 0 { maxs[1] } else { mins[1] },
                if i & 4 != 0 { maxs[2] } else { mins[2] },
            ];
        }
        bb.edgedirs[0].v = [1.0, 0.0, 0.0];
        bb.edgedirs[1].v = [0.0, 1.0, 0.0];
        bb.edgedirs[2].v = [0.0, 0.0, 1.0];
        for a in 0..3 {
            let mut n = [0f32; 3];
            n[a] = -1.0;
            bb.planes[a * 2].__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], -mins[a]];
            n[a] = 1.0;
            bb.planes[a * 2 + 1].__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], maxs[a]];
        }
        for p in bb.planes.iter_mut() {
            p.q3surfaceflags = q3surfaceflags;
            p.texture = texture;
        }
    }
    let b = &mut bb.brush;
    b.supercontents = supercontents;
    b.q3surfaceflags = q3surfaceflags;
    b.texture = texture;
    b.mins = [mins[0] - 1.0, mins[1] - 1.0, mins[2] - 1.0];
    b.maxs = [maxs[0] + 1.0, maxs[1] + 1.0, maxs[2] + 1.0];
}

/// `Collision_ClipTrace_Box` (model_brush.c): a line from start to end against the box cmins..cmaxs grown by the
/// moving box mins..maxs (as a 6-plane brush).
///
/// # Safety
/// Valid trace, 3-float vectors.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_cliptrace_box(
    trace: *mut trace_t,
    cmins: *const f32,
    cmaxs: *const f32,
    start: *const f32,
    mins: *const f32,
    maxs: *const f32,
    end: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
    boxsupercontents: i32,
    boxq3surfaceflags: i32,
    boxtexture: *const texture_t,
    impactnudge: f32,
) {
    let (cmins, cmaxs) = (&*(cmins as *const [f32; 3]), &*(cmaxs as *const [f32; 3]));
    let (mins, maxs) = (&*(mins as *const [f32; 3]), &*(maxs as *const [f32; 3]));
    let mut planes: [colplanef_t; 6] = std::array::from_fn(|i| {
        let a = i / 2;
        let mut n = [0f32; 3];
        let d = if i % 2 == 0 {
            n[a] = 1.0;
            cmaxs[a] - mins[a]
        } else {
            n[a] = -1.0;
            maxs[a] - cmins[a]
        };
        let mut p: colplanef_t = std::mem::zeroed();
        p.__bindgen_anon_1.normal_and_dist = [n[0], n[1], n[2], d];
        p.q3surfaceflags = boxq3surfaceflags;
        p.texture = boxtexture;
        p
    });
    let mut cbox: colbrushf_t = std::mem::zeroed();
    cbox.isaabb = 1;
    cbox.hasaabbplanes = 1;
    cbox.supercontents = boxsupercontents;
    cbox.numplanes = 6;
    cbox.planes = planes.as_mut_ptr();
    std::ptr::write_bytes(trace, 0, 1);
    let t = &mut *trace;
    t.hitsupercontentsmask = hitsupercontentsmask;
    t.skipsupercontentsmask = skipsupercontentsmask;
    t.skipmaterialflagsmask = skipmaterialflagsmask;
    t.fraction = 1.0;
    xrs_collision_traceline_brush(trace, start, end, &cbox, &cbox, impactnudge);
}

/// `Collision_ClipTrace_Point` (model_brush.c): is the point in the box.
///
/// # Safety
/// Valid trace, 3-float vectors.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_cliptrace_point(
    trace: *mut trace_t,
    cmins: *const f32,
    cmaxs: *const f32,
    start: *const f32,
    hitsupercontentsmask: i32,
    skipsupercontentsmask: i32,
    skipmaterialflagsmask: i32,
    boxsupercontents: i32,
) {
    let (mn, mx, p) = (&*(cmins as *const [f32; 3]), &*(cmaxs as *const [f32; 3]), &*(start as *const [f32; 3]));
    std::ptr::write_bytes(trace, 0, 1);
    let t = &mut *trace;
    t.fraction = 1.0;
    t.hitsupercontentsmask = hitsupercontentsmask;
    t.skipsupercontentsmask = skipsupercontentsmask;
    t.skipmaterialflagsmask = skipmaterialflagsmask;
    if p[0] <= mx[0] && p[0] >= mn[0] && p[1] <= mx[1] && p[1] >= mn[1] && p[2] <= mx[2] && p[2] >= mn[2] {
        t.startsupercontents |= boxsupercontents;
        if (hitsupercontentsmask & boxsupercontents) != 0 && (skipsupercontentsmask & boxsupercontents) == 0 {
            t.startsolid = true;
            t.allsolid = true;
        }
    }
}

/// `extendtraceinfo_t` (collision.c): a trace made longer by `extend`, and how to undo that afterwards.
#[repr(C)]
pub struct ExtendTraceInfo {
    pub trace: *mut trace_t,
    pub realstart: [f32; 3],
    pub realend: [f32; 3],
    pub realdelta: [f32; 3],
    pub extendstart: [f32; 3],
    pub extendend: [f32; 3],
    pub extenddelta: [f32; 3],
    pub reallength: f32,
    pub extendlength: f32,
    pub scaletoextend: f32,
    pub extend: f32,
}
const _: () = assert!(std::mem::size_of::<ExtendTraceInfo>() == 96);

/// `Collision_ClipExtendPrepare`
///
/// # Safety
/// Valid info and trace, 3-float start/end.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_clipextend_prepare(info: *mut ExtendTraceInfo, trace: *mut trace_t, tstart: *const f32, tend: *const f32, textend: f32) {
    std::ptr::write_bytes(trace, 0, 1);
    (*trace).fraction = 1.0;
    let x = &mut *info;
    x.trace = trace;
    x.realstart = *(tstart as *const [f32; 3]);
    x.realend = *(tend as *const [f32; 3]);
    x.realdelta = sub(&x.realend, &x.realstart);
    x.extendstart = x.realstart;
    x.extendend = x.realend;
    x.extenddelta = x.realdelta;
    // VectorLength: sqrt in double of the float dot product, stored as float
    x.reallength = (dot(&x.realdelta, &x.realdelta) as f64).sqrt() as f32;
    x.extendlength = x.reallength;
    x.scaletoextend = 1.0;
    x.extend = textend;
    if x.reallength != 0.0 && x.extend != 0.0 {
        x.extendlength = x.reallength + x.extend;
        x.scaletoextend = x.extendlength / x.reallength;
        let s = x.scaletoextend;
        x.extendend = [x.realstart[0] + s * x.realdelta[0], x.realstart[1] + s * x.realdelta[1], x.realstart[2] + s * x.realdelta[2]];
        x.extenddelta = sub(&x.extendend, &x.extendstart);
    }
}

/// `Collision_ClipExtendFinish`
///
/// # Safety
/// An info prepared by xrs_collision_clipextend_prepare whose trace is still valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_clipextend_finish(info: *const ExtendTraceInfo) {
    let x = &*info;
    let t = &mut *x.trace;
    if t.fraction != 1.0 {
        // undo the extended length
        t.fraction *= x.scaletoextend as f64;
        // hit beyond the real end: that hit is not the trace's
        if t.fraction > 1.0 {
            t.ent = std::ptr::null_mut();
            t.hitq3surfaceflags = 0;
            t.hitsupercontents = 0;
            t.hittexture = std::ptr::null();
            t.plane.normal_and_dist = [0.0; 4];
        }
    }
    // bound(0, fraction, 1)
    t.fraction = if t.fraction >= 0.0 { if t.fraction < 1.0 { t.fraction } else { 1.0 } } else { 0.0 };
    let f = t.fraction;
    t.endpos = [
        x.realstart[0] as f64 + f * x.realdelta[0] as f64,
        x.realstart[1] as f64 + f * x.realdelta[1] as f64,
        x.realstart[2] as f64 + f * x.realdelta[2] as f64,
    ];
}

/// `Collision_TranslateBrush` (static in collision.c)
///
/// # Safety
/// A valid brush with its plane and point arrays; 3-float shift.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_translatebrush(shift: *const f32, brush: *mut colbrushf_t) {
    let s = &*(shift as *const [f32; 3]);
    let b = &mut *brush;
    for i in 0..b.numplanes.max(0) as usize {
        let p = &mut (*b.planes.add(i)).__bindgen_anon_1.normal_and_dist;
        p[3] += dot(s, &[p[0], p[1], p[2]]);
    }
    for i in 0..b.numpoints.max(0) as usize {
        let v = &mut (*b.points.add(i)).v;
        *v = add(v, s);
    }
    b.mins = add(&b.mins, s);
    b.maxs = add(&b.maxs, s);
}

/// `Collision_TransformBrush` (static in collision.c). Edge directions get the full transform, translation
/// included, as in the C.
///
/// # Safety
/// A valid brush with its plane, edge and point arrays (at least one point); a valid matrix.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_transformbrush(matrix: *const crate::matrix::Matrix4x4, brush: *mut colbrushf_t) {
    let m = &*matrix;
    let b = &mut *brush;
    b.isaabb = 0;
    b.hasaabbplanes = 0;
    for i in 0..b.numplanes.max(0) as usize {
        let p = &mut (*b.planes.add(i)).__bindgen_anon_1.normal_and_dist;
        *p = m.transform_positive_plane(p[0], p[1], p[2], p[3]);
    }
    for i in 0..b.numedgedirs.max(0) as usize {
        let v = &mut (*b.edgedirs.add(i)).v;
        *v = m.transform(v);
    }
    for i in 0..b.numpoints.max(0) as usize {
        let v = &mut (*b.points.add(i)).v;
        *v = m.transform(v);
    }
    b.mins = (*b.points).v;
    b.maxs = (*b.points).v;
    for i in 1..b.numpoints.max(0) as usize {
        let v = (*b.points.add(i)).v;
        for k in 0..3 {
            if v[k] < b.mins[k] {
                b.mins[k] = v[k];
            }
        }
        for k in 0..3 {
            if v[k] > b.maxs[k] {
                b.maxs[k] = v[k];
            }
        }
    }
}
