// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_shared.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Vertex normals and tangents from triangles (replaces Mod_BuildNormals and Mod_BuildTextureVectorsFromNormals in
//! engine/model_shared.c). They run every frame on animated and dynamic meshes.
//!
//! A triangle's vectors depend only on the inputs, so they are computed for four triangles at once and then added
//! to the vertices in the C's order. The final normalizing goes four vertices at a time.

use super::simd::{any_negative, cross, dot, normalize, scale, sub, F4, V3};
use core::ffi::c_int;

/// calls `f(elements, n)` for groups of up to four triangles: `elements` always has 12 valid indices, of which the
/// first `n` triangles count. Triangles with a negative index (always out of bounds) are left out.
#[inline(always)]
unsafe fn for_triangles(numtriangles: c_int, elements: *const c_int, mut f: impl FnMut(*const c_int, usize)) {
    let total = numtriangles.max(0) as usize;
    let mut t = 0;
    while t < total {
        let e = elements.add(t * 3);
        if total - t >= 4 && !any_negative(e) {
            f(e, 4);
        } else {
            let mut group = [0; 12];
            let mut n = 0;
            for i in 0..(total - t).min(4) {
                let tri = [*e.add(i * 3), *e.add(i * 3 + 1), *e.add(i * 3 + 2)];
                if tri.iter().all(|&v| v >= 0) {
                    // the unused rest repeats a valid triangle
                    for g in group[n * 3..].chunks_exact_mut(3) {
                        g.copy_from_slice(&tri);
                    }
                    n += 1;
                }
            }
            if n > 0 {
                f(group.as_ptr(), n);
            }
        }
        t += 4;
    }
}

/// corner `c` of the four triangles at `e`, `size` floats per vertex
#[inline(always)]
unsafe fn corner(array: *const f32, e: *const c_int, c: usize, size: isize) -> [*const f32; 4] {
    let at = |i: usize| array.offset(*e.add(i * 3 + c) as isize * size);
    [at(0), at(1), at(2), at(3)]
}

/// `Mod_BuildNormals`: the normal of each vertex, averaged over its triangles
///
/// # Safety
/// As the C: `elements` has `numtriangles` * 3 indices, `vertex3f` and `normal3f` reach past the largest of them and
/// past `firstvertex` + `numvertices`, and `normal3f` overlaps nothing.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_buildnormals(
    firstvertex: c_int, numvertices: c_int, numtriangles: c_int, vertex3f: *const f32, elements: *const c_int,
    normal3f: *mut f32, areaweighting: bool,
) {
    let count = numvertices.max(0) as usize;
    let first = normal3f.wrapping_offset(firstvertex as isize * 3);
    if count > 0 {
        core::ptr::write_bytes(first, 0, count * 3);
    }
    for_triangles(numtriangles, elements, |e, n| {
        let position = |k: usize| F4::gather3(corner(vertex3f, e, k, 3));
        let (a, b, c) = (position(0), position(1), position(2));
        // TriangleNormal: its length is the triangle's area, which weights the average
        let mut normal = cross(sub(a, b), sub(c, b));
        if !areaweighting {
            normal = normalize(normal);
        }
        F4::accumulate(normal, n, e, normal3f);
    });
    let mut i = 0;
    while i + 4 <= count {
        let p = first.add(i * 3);
        F4::store3(normalize(F4::load3(p)), p);
        i += 4;
    }
    if i < count {
        let mut v = [0.0; 12];
        let rest = (count - i) * 3;
        core::ptr::copy_nonoverlapping(first.add(i * 3), v.as_mut_ptr(), rest);
        F4::store3(normalize(F4::load3(v.as_ptr())), v.as_mut_ptr());
        core::ptr::copy_nonoverlapping(v.as_ptr(), first.add(i * 3), rest);
    }
}

/// makes `v` perpendicular to `n`, then normalizes it
#[inline(always)]
fn finish_tangent(v: V3, n: V3) -> V3 {
    // v + -d * n is v - d * n in every bit
    normalize(sub(v, scale(n, dot(v, n))))
}

/// `Mod_BuildTextureVectorsFromNormals`: the directions in which the texture coordinates grow at each vertex,
/// averaged over its triangles
///
/// # Safety
/// As the C: `elements` has `numtriangles` * 3 indices, the vertex arrays reach past the largest of them and past
/// `firstvertex` + `numvertices`, and the two output arrays overlap nothing.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_mod_buildtexturevectorsfromnormals(
    firstvertex: c_int, numvertices: c_int, numtriangles: c_int, vertex3f: *const f32, texcoord2f: *const f32,
    normal3f: *const f32, elements: *const c_int, svector3f: *mut f32, tvector3f: *mut f32, areaweighting: bool,
) {
    let count = numvertices.max(0) as usize;
    let offset = firstvertex as isize * 3;
    let (sfirst, tfirst, nfirst) = (svector3f.wrapping_offset(offset), tvector3f.wrapping_offset(offset), normal3f.wrapping_offset(offset));
    if count > 0 {
        core::ptr::write_bytes(sfirst, 0, count * 3);
        core::ptr::write_bytes(tfirst, 0, count * 3);
    }
    for_triangles(numtriangles, elements, |e, n| {
        let position = |k: usize| F4::gather3(corner(vertex3f, e, k, 3));
        let texcoord = |k: usize| F4::gather2(corner(texcoord2f, e, k, 2));
        let (v0, v1, v2) = (position(0), position(1), position(2));
        let (tc0, tc1, tc2) = (texcoord(0), texcoord(1), texcoord(2));
        let (v10, v20) = (sub(v1, v0), sub(v2, v0));
        let normal = cross(v20, v10);
        let tangent = |k: usize| {
            let (tc10, tc20) = (tc1[k].sub(tc0[k]), tc2[k].sub(tc0[k]));
            sub(scale(v20, tc10), scale(v10, tc20))
        };
        let (mut sdir, mut tdir) = (tangent(1), tangent(0));
        // a texture mapped the wrong way round (mirrored) needs its tangents flipped: then the normal made from them
        // points against the surface normal
        let side = dot(cross(tdir, sdir), normal);
        for k in 0..3 {
            sdir[k] = sdir[k].negate_where_negative(side);
            tdir[k] = tdir[k].negate_where_negative(side);
        }
        if !areaweighting {
            sdir = normalize(sdir);
            tdir = normalize(tdir);
        }
        F4::accumulate2(sdir, tdir, n, e, svector3f, tvector3f);
    });
    let mut i = 0;
    while i + 4 <= count {
        let (s, t, n) = (sfirst.add(i * 3), tfirst.add(i * 3), F4::load3(nfirst.add(i * 3)));
        F4::store3(finish_tangent(F4::load3(s), n), s);
        F4::store3(finish_tangent(F4::load3(t), n), t);
        i += 4;
    }
    if i < count {
        let rest = (count - i) * 3;
        let mut n = [0.0; 12];
        core::ptr::copy_nonoverlapping(nfirst.add(i * 3), n.as_mut_ptr(), rest);
        for p in [sfirst.add(i * 3), tfirst.add(i * 3)] {
            let mut v = [0.0; 12];
            core::ptr::copy_nonoverlapping(p, v.as_mut_ptr(), rest);
            F4::store3(finish_tangent(F4::load3(v.as_ptr()), F4::load3(n.as_ptr())), v.as_mut_ptr());
            core::ptr::copy_nonoverlapping(v.as_ptr(), p, rest);
        }
    }
}
