// Copyright (C) 2002-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Mathieu Olivier (Elric)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/collision.c and polygon.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Building collision brushes from planes at map load (replaces Collision_NewBrushFromPlanes in engine/collision.c
//! and the PolygonD_ helpers of engine/polygon.c it uses). Exact, including its quirks: `elements` shares its memory
//! with `edgedirs` (the triangle indices overwrite the edge directions), as upstream does, and the same console
//! diagnostics through the engine's own Con_DPrint/Con_DPrintf.

use crate::sys::{colbrushf_t, colplanef_t, colpointf_t, texture_t};
use std::ffi::c_void;
use std::os::raw::c_char;

extern "C" {
    fn Con_DPrint(msg: *const c_char);
    fn Con_DPrintf(fmt: *const c_char, ...);
    /// Mem_Alloc(pool, size) of the engine (zero-filled)
    fn xrs_mem_alloc(pool: *mut c_void, size: usize) -> *mut c_void;
}

const PLANE_DIST_EPSILON: f32 = 2.0f32 / 32.0f32;
const SNAP2: f32 = 2.0f32 / 32.0f32;
const EDGEDIR_DOT_EPSILON: f32 = 0.999f32;
const MAXPLANES: usize = 256;
const MAXPOINTS: usize = 256;
const MAXEDGEDIRS: usize = 256;
/// upstream declares elementsbuf[1024] but checks against 256
const MAXELEMENTS: usize = 256;
const PMAXPOINTS: usize = 64;

/// `PolygonD_QuadForPlane`: a square of half-size `quadsize` on the plane
pub fn quad_for_plane(out: &mut [f64], nx: f64, ny: f64, nz: f64, dist: f64, quadsize: f64) {
    let mut up = if nz.abs() > nx.abs() && nz.abs() > ny.abs() { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0f64] };
    let d = -(up[0] * nx + up[1] * ny + up[2] * nz);
    up[0] += d * nx;
    up[1] += d * ny;
    up[2] += d * nz;
    let d = 1.0 / (up[0] * up[0] + up[1] * up[1] + up[2] * up[2]).sqrt();
    up[0] *= d;
    up[1] *= d;
    up[2] *= d;
    let r = [up[1] * nz - up[2] * ny, up[2] * nx - up[0] * nz, up[0] * ny - up[1] * nx];
    let n = [nx, ny, nz];
    for k in 0..3 {
        out[k] = dist * n[k] - quadsize * r[k] + quadsize * up[k];
        out[3 + k] = dist * n[k] + quadsize * r[k] + quadsize * up[k];
        out[6 + k] = dist * n[k] + quadsize * r[k] - quadsize * up[k];
        out[9 + k] = dist * n[k] - quadsize * r[k] - quadsize * up[k];
    }
}

/// `PolygonD_Divide` keeping only the front part (as NewBrushFromPlanes uses it): returns the front point count,
/// which may exceed `frontmax` (then only `frontmax` points were written).
pub fn divide_front(inpoints: &[f64], innum: usize, nx: f64, ny: f64, nz: f64, dist: f64, epsilon: f64, frontmax: usize, out: &mut [f64]) -> usize {
    let mut front = 0usize;
    if innum == 0 {
        return 0;
    }
    let pd = |p: &[f64]| p[0] * nx + p[1] * ny + p[2] * nz - dist;
    let mut ni = 0usize;
    let mut ndist = pd(&inpoints[0..3]);
    for i in 0..innum {
        let pi = ni;
        let pdist = ndist;
        ni = if i + 1 < innum { i + 1 } else { 0 };
        let p = &inpoints[pi * 3..pi * 3 + 3];
        let n = &inpoints[ni * 3..ni * 3 + 3];
        ndist = pd(n);
        if pdist >= -epsilon {
            if front < frontmax {
                out[front * 3..front * 3 + 3].copy_from_slice(p);
            }
            front += 1;
        }
        if (pdist > epsilon && ndist < -epsilon) || (pdist < -epsilon && ndist > epsilon) {
            let frac = pdist / (pdist - ndist);
            if front < frontmax {
                out[front * 3] = p[0] + frac * (n[0] - p[0]);
                out[front * 3 + 1] = p[1] + frac * (n[1] - p[1]);
                out[front * 3 + 2] = p[2] + frac * (n[2] - p[2]);
            }
            front += 1;
        }
    }
    front
}

#[inline]
fn normalize(v: &mut [f32; 3]) {
    let mut il = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if il != 0.0 {
        il = (1.0f64 / (il as f64).sqrt()) as f32;
    }
    v[0] *= il;
    v[1] *= il;
    v[2] *= il;
}

#[inline]
fn dot(a: &[f32; 3], b: &[f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// `Collision_NewBrushFromPlanes` without its final Collision_ValidateBrush (the C wrapper calls that): NULL when
/// the brush can't be built.
///
/// # Safety
/// `originalplanes` has `numoriginalplanes` planes; `mempool` is an engine memory pool.
#[no_mangle]
pub unsafe extern "C" fn xrs_collision_newbrushfromplanes(
    mempool: *mut c_void,
    numoriginalplanes: i32,
    originalplanes: *const colplanef_t,
    supercontents: i32,
    q3surfaceflags: i32,
    texture: *const texture_t,
    hasaabbplanes: i32,
) -> *mut colbrushf_t {
    let nop = numoriginalplanes.max(0) as usize;
    if nop >= MAXPLANES {
        Con_DPrint(c"Collision_NewBrushFromPlanes: failed to build collision brush: too many planes for buffer\n".as_ptr());
        return std::ptr::null_mut();
    }
    let op = std::slice::from_raw_parts(originalplanes, nop);
    let nd = |p: &colplanef_t| p.__bindgen_anon_1.normal_and_dist;

    let mut maxdist = 0f64;
    for p in op {
        let a = (nd(p)[3] as f64).abs();
        maxdist = if maxdist > a { maxdist } else { a };
    }
    maxdist = (maxdist * (4.0 / 1024.0) + 2.0).floor() * 1024.0;

    let mut planesbuf: Vec<colplanef_t> = Vec::with_capacity(nop);
    let mut pointsbuf: Vec<[f32; 3]> = Vec::new();
    let mut edgedirsbuf: Vec<[f32; 3]> = Vec::new();
    let mut elementsbuf: Vec<i32> = Vec::new();
    let mut polypointbuf = [0i32; 256];
    let mut p = [[0f64; 3 * PMAXPOINTS], [0f64; 3 * PMAXPOINTS]];
    let mut isaabb = true;

    for j in 0..nop {
        let pj = nd(&op[j]);
        let mut np: colplanef_t = std::mem::zeroed();
        np.__bindgen_anon_1.normal_and_dist = pj;
        np.q3surfaceflags = op[j].q3surfaceflags;
        np.texture = op[j].texture;
        planesbuf.push(np);

        // a large polygon on the plane, clipped by all the other planes (flipped: keep the inside)
        let mut w = 0usize;
        quad_for_plane(&mut p[w], pj[0] as f64, pj[1] as f64, pj[2] as f64, pj[3] as f64, maxdist);
        let mut pnumpoints = 4usize;
        let mut k = 0;
        while k < nop && pnumpoints >= 3 && pnumpoints <= PMAXPOINTS {
            if k != j {
                let pk = nd(&op[k]);
                let (src, dst) = if w == 0 { let (a, b) = p.split_at_mut(1); (&a[0], &mut b[0]) } else { let (a, b) = p.split_at_mut(1); (&b[0], &mut a[0]) };
                pnumpoints = divide_front(src, pnumpoints, -pk[0] as f64, -pk[1] as f64, -pk[2] as f64, -pk[3] as f64, PLANE_DIST_EPSILON as f64, PMAXPOINTS, dst);
                w ^= 1;
            }
            k += 1;
        }
        if pnumpoints < 3 {
            continue;
        }
        let poly = &p[w];

        // every point should lie on at least 3 planes
        let mut k = 0;
        while k < pnumpoints {
            let mut m = 0;
            for l in op {
                let n = nd(l);
                let d = poly[k * 3] * n[0] as f64 + poly[k * 3 + 1] * n[1] as f64 + poly[k * 3 + 2] * n[2] as f64;
                if (d - n[3] as f64).abs() < PLANE_DIST_EPSILON as f64 {
                    m += 1;
                }
            }
            if m < 3 {
                break;
            }
            k += 1;
        }
        if k < pnumpoints {
            Con_DPrintf(c"Collision_NewBrushFromPlanes: warning: polygon point does not lie on at least 3 planes\n".as_ptr());
        }
        if pnumpoints > PMAXPOINTS {
            Con_DPrint(c"Collision_NewBrushFromPlanes: failed to build collision brush: too many points for buffer\n".as_ptr());
            return std::ptr::null_mut();
        }
        if elementsbuf.len() + (pnumpoints - 2) * 3 > MAXELEMENTS {
            Con_DPrint(c"Collision_NewBrushFromPlanes: failed to build collision brush: too many triangle elements for buffer\n".as_ptr());
            return std::ptr::null_mut();
        }

        // unique points (compared at float precision)
        for k in 0..pnumpoints {
            let v = [poly[k * 3] as f32, poly[k * 3 + 1] as f32, poly[k * 3 + 2] as f32];
            let mut m = 0;
            while m < pointsbuf.len() {
                let b = &pointsbuf[m];
                let d2 = (v[0] - b[0]) * (v[0] - b[0]) + (v[1] - b[1]) * (v[1] - b[1]) + (v[2] - b[2]) * (v[2] - b[2]);
                if d2 < SNAP2 {
                    break;
                }
                m += 1;
            }
            if m == pointsbuf.len() {
                if pointsbuf.len() >= MAXPOINTS {
                    Con_DPrint(c"Collision_NewBrushFromPlanes: failed to build collision brush: too many points for buffer\n".as_ptr());
                    return std::ptr::null_mut();
                }
                pointsbuf.push(v);
            }
            polypointbuf[k] = m as i32;
        }

        // a triangle fan
        for k in 0..pnumpoints - 2 {
            elementsbuf.extend_from_slice(&[polypointbuf[0], polypointbuf[k + 1], polypointbuf[k + 2]]);
        }

        // unique edge directions (either sign)
        let mut n = pnumpoints - 1;
        for k in 0..pnumpoints {
            let mut dir = [
                (poly[k * 3] - poly[n * 3]) as f32,
                (poly[k * 3 + 1] - poly[n * 3 + 1]) as f32,
                (poly[k * 3 + 2] - poly[n * 3 + 2]) as f32,
            ];
            n = k;
            normalize(&mut dir);
            if edgedirsbuf.iter().any(|e| dot(&dir, e) >= EDGEDIR_DOT_EPSILON) {
                continue;
            }
            dir = [-dir[0], -dir[1], -dir[2]];
            if !edgedirsbuf.iter().any(|e| dot(&dir, e) >= EDGEDIR_DOT_EPSILON) {
                if edgedirsbuf.len() >= MAXEDGEDIRS {
                    Con_DPrint(c"Collision_NewBrushFromPlanes: failed to build collision brush: too many edgedirs for buffer\n".as_ptr());
                    return std::ptr::null_mut();
                }
                edgedirsbuf.push(dir);
            }
        }

        // a normal that is not purely axial: not an axis-aligned box
        if isaabb && ((pj[0] == 0.0) as i32 + (pj[1] == 0.0) as i32 + (pj[2] == 0.0) as i32) < 2 {
            isaabb = false;
        }
    }

    let (nplanes, npoints, nedges, nelems) = (planesbuf.len(), pointsbuf.len(), edgedirsbuf.len(), elementsbuf.len());
    if nplanes < 4 {
        Con_DPrintf(
            c"Collision_NewBrushFromPlanes: failed to build collision brush: %i triangles, %i planes (input was %i planes), %i vertices\n".as_ptr(),
            (nelems / 3) as i32, nplanes as i32, numoriginalplanes, npoints as i32,
        );
        return std::ptr::null_mut();
    }
    if nelems < 12 || npoints < 4 {
        Con_DPrintf(
            c"Collision_NewBrushFromPlanes: unable to rebuild triangles/points for collision brush: %i triangles, %i planes (input was %i planes), %i vertices\n".as_ptr(),
            (nelems / 3) as i32, nplanes as i32, numoriginalplanes, npoints as i32,
        );
    }
    // plane distances against the points
    for pl in &planesbuf {
        let n = pl.__bindgen_anon_1.normal_and_dist;
        let nn = [n[0], n[1], n[2]];
        let d = match pointsbuf.split_first() {
            None => 0.0,
            Some((first, rest)) => rest.iter().fold(dot(first, &nn), |best, v| {
                let x = dot(v, &nn);
                if best > x { best } else { x }
            }),
        };
        if ((n[3] - d) as f64).abs() > PLANE_DIST_EPSILON as f64 {
            Con_DPrintf(c"plane %f %f %f %f mismatches dist %f\n".as_ptr(), n[0] as f64, n[1] as f64, n[2] as f64, n[3] as f64, d as f64);
        }
    }

    // one block: brush, planes, points, edge directions; elements start where the edge directions do (upstream)
    let size = std::mem::size_of::<colbrushf_t>() + 12 * npoints + 12 * nedges + std::mem::size_of::<colplanef_t>() * nplanes + 4 * nelems;
    let brush = xrs_mem_alloc(mempool, size) as *mut colbrushf_t;
    let b = &mut *brush;
    b.isaabb = isaabb as i32;
    b.hasaabbplanes = hasaabbplanes;
    b.supercontents = supercontents;
    b.numplanes = nplanes as i32;
    b.numedgedirs = nedges as i32;
    b.numpoints = npoints as i32;
    b.numtriangles = (nelems / 3) as i32;
    b.planes = brush.add(1) as *mut colplanef_t;
    b.points = b.planes.add(nplanes) as *mut colpointf_t;
    b.edgedirs = b.points.add(npoints);
    b.elements = b.points.add(npoints) as *mut i32;
    b.q3surfaceflags = q3surfaceflags;
    b.texture = texture;
    for (j, v) in pointsbuf.iter().enumerate() {
        (*b.points.add(j)).v = *v;
    }
    for (j, v) in edgedirsbuf.iter().enumerate() {
        (*b.edgedirs.add(j)).v = *v;
    }
    for (j, pl) in planesbuf.iter().enumerate() {
        let d = &mut *b.planes.add(j);
        d.__bindgen_anon_1.normal_and_dist = pl.__bindgen_anon_1.normal_and_dist;
        d.q3surfaceflags = pl.q3surfaceflags;
        d.texture = pl.texture;
    }
    // for box traces: how far the brush reaches along each plane
    #[cfg(target_arch = "x86_64")]
    if hasaabbplanes != 0 && crate::collision::fit(&planesbuf, &pointsbuf) {
        b.hasaabbplanes = crate::collision::PLANES_WITH_FURTHEST;
        let points = std::slice::from_raw_parts(b.points, npoints);
        for j in 0..nplanes {
            let p = b.planes.add(j);
            (crate::collision::plane_furthest(p) as *mut f32).write(crate::collision::furthest(&(*p).__bindgen_anon_1.__bindgen_anon_1.normal, points));
        }
    }
    for (j, e) in elementsbuf.iter().enumerate().take(b.numtriangles as usize * 3) {
        *b.elements.add(j) = *e;
    }

    // bounds: from the 6 axial planes q3map puts first, else from the points
    let mut xyzflags = 0;
    b.mins = [0.0; 3];
    b.maxs = [0.0; 3];
    for pl in op.iter().take(6) {
        let n = nd(pl);
        if n[0] == 1.0 {
            xyzflags |= 1;
            b.maxs[0] = n[3];
        } else if n[0] == -1.0 {
            xyzflags |= 2;
            b.mins[0] = -n[3];
        } else if n[1] == 1.0 {
            xyzflags |= 4;
            b.maxs[1] = n[3];
        } else if n[1] == -1.0 {
            xyzflags |= 8;
            b.mins[1] = -n[3];
        } else if n[2] == 1.0 {
            xyzflags |= 16;
            b.maxs[2] = n[3];
        } else if n[2] == -1.0 {
            xyzflags |= 32;
            b.mins[2] = -n[3];
        }
    }
    if xyzflags != 63 {
        // (points[0] even when there are none, as the C: then it reads the edge/element memory or past it)
        b.mins = (*b.points).v;
        b.maxs = (*b.points).v;
        for j in 1..npoints {
            let v = (*b.points.add(j)).v;
            for k in 0..3 {
                b.mins[k] = if b.mins[k] < v[k] { b.mins[k] } else { v[k] };
                b.maxs[k] = if b.maxs[k] > v[k] { b.maxs[k] } else { v[k] };
            }
        }
    }
    for k in 0..3 {
        b.mins[k] -= 1.0;
        b.maxs[k] += 1.0;
    }
    brush
}
