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

//! Triangle index lists (replaces Mod_BuildVertexRemapTableFromElements, Mod_ValidateElements and
//! Mod_RemoveDegenerateTriangles in engine/model_shared.c). Run when models load.

use super::simd::{any_negative, cross, dot, sub, F4};
use core::ffi::c_int;
use core::slice::{from_raw_parts, from_raw_parts_mut};

/// a slice that may come as NULL or with a negative count when empty
unsafe fn list<'a, T>(p: *const T, n: c_int) -> &'a [T] {
    if n <= 0 { &[] } else { from_raw_parts(p, n as usize) }
}

/// numbers the used vertices 0, 1, 2... in `remap` (-1: unused) and returns how many there are. Indices outside
/// the table are ignored (the C writes out of bounds there).
pub fn build_vertex_remap_table(elements: &[c_int], remap: &mut [c_int]) -> c_int {
    // the table itself holds the used marks, no second array needed
    remap.fill(0);
    let len = remap.len();
    if !elements.iter().fold(false, |bad, &e| bad | (e as u32 as usize >= len)) {
        for &e in elements {
            // SAFETY: just checked, all at once because that vectorises
            unsafe { *remap.get_unchecked_mut(e as u32 as usize) = 1 };
        }
    } else {
        for &e in elements.iter().filter(|&&e| (e as u32 as usize) < len) {
            remap[e as usize] = 1;
        }
    }
    let mut count = 0;
    for r in remap {
        let used = *r;
        // used: count, unused: -1
        *r = (count & -used) | (used - 1);
        count += used;
    }
    count
}

/// `Mod_BuildVertexRemapTableFromElements`
///
/// # Safety
/// `elements` has `numelements` indices, `remapvertices` room for `numvertices`; they don't overlap.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_buildvertexremaptable(numelements: c_int, elements: *const c_int, numvertices: c_int, remapvertices: *mut c_int) -> c_int {
    if numvertices <= 0 {
        return 0;
    }
    build_vertex_remap_table(list(elements, numelements), from_raw_parts_mut(remapvertices, numvertices as usize))
}

/// what Mod_ValidateElements prints about bad elements (`xrs_elementreport_t` in engine/model_shared.c)
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElementReport {
    /// elements out of range, in both lists (the C counts the 16-bit list here too)
    pub invalid_count: c_int,
    pub invalid_example: c_int,
    /// element3i[invalid_example]
    pub invalid_value: c_int,
    /// element3s[0], the example the C prints for its never used 16-bit counter
    pub short_value: c_int,
    pub mismatch_count: c_int,
    pub mismatch_example: c_int,
    /// element3s and element3i at mismatch_example
    pub mismatch_short: c_int,
    pub mismatch_int: c_int,
}
const _: () = assert!(core::mem::size_of::<ElementReport>() == 32);

/// true if every element is in first..=last and the lists agree
fn all_valid(e3i: Option<&[c_int]>, e3s: Option<&[u16]>, first: c_int, last: c_int) -> bool {
    // no early exit within a block, so that the compiler can vectorise it
    const BLOCK: usize = 1024;
    let bad = |v: c_int| (v < first) | (v > last);
    match (e3i, e3s) {
        (Some(i), Some(s)) => i.chunks(BLOCK).zip(s.chunks(BLOCK)).all(|(i, s)| {
            // equal to a valid one is valid, so the 16-bit list needs only the comparison
            !i.iter().zip(s).fold(false, |b, (&i, &s)| b | bad(i) | (i != s as c_int))
        }),
        (Some(i), None) => i.chunks(BLOCK).all(|i| !i.iter().fold(false, |b, &i| b | bad(i))),
        (None, Some(s)) => s.chunks(BLOCK).all(|s| !s.iter().fold(false, |b, &s| b | bad(s as c_int))),
        (None, None) => true,
    }
}

/// `Mod_ValidateElements` without the printing: true if all elements are valid, else fills in `report` and repairs
/// the lists as the C does
pub fn validate_elements(mut e3i: Option<&mut [c_int]>, mut e3s: Option<&mut [u16]>, first: c_int, last: c_int, report: &mut ElementReport) -> bool {
    if all_valid(e3i.as_deref(), e3s.as_deref(), first, last) {
        return true;
    }
    let mut r = ElementReport::default();
    let bad = |v: c_int| v < first || v > last;
    let mut invalid = |i: usize| {
        r.invalid_count = r.invalid_count.wrapping_add(1);
        r.invalid_example = i as c_int;
    };
    if let Some(e) = &e3i {
        (0..e.len()).filter(|&i| bad(e[i])).for_each(&mut invalid);
    }
    if let Some(e) = &e3s {
        (0..e.len()).filter(|&i| bad(e[i] as c_int)).for_each(&mut invalid);
    }
    if let (Some(e), Some(s)) = (&e3i, &e3s) {
        for i in (0..e.len()).filter(|&i| s[i] as c_int != e[i]) {
            r.mismatch_count += 1;
            r.mismatch_example = i as c_int;
        }
    }
    if let Some(e) = &e3i {
        r.invalid_value = e[r.invalid_example as usize];
        r.mismatch_int = e[r.mismatch_example as usize];
    }
    if let Some(s) = &e3s {
        r.short_value = s[0] as c_int;
        r.mismatch_short = s[r.mismatch_example as usize] as c_int;
    }
    *report = r;
    // make the elements safe to draw
    if let Some(e) = &mut e3i {
        e.iter_mut().filter(|e| bad(**e)).for_each(|e| *e = first);
    }
    match (&e3i, &mut e3s) {
        // the C first clamps the 16-bit list and then copies every difference from the other: the result is a copy
        (Some(e), Some(s)) => s.iter_mut().zip(e.iter()).for_each(|(s, &e)| *s = e as u16),
        (None, Some(s)) => s.iter_mut().filter(|s| bad(**s as c_int)).for_each(|s| *s = first as u16),
        _ => {}
    }
    false
}

/// `Mod_ValidateElements`; the engine prints the report
///
/// # Safety
/// `element3i` and `element3s` are NULL or have `numtriangles` * 3 indices; `report` is valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_validateelements(
    element3i: *mut c_int, element3s: *mut u16, numtriangles: c_int, firstvertex: c_int, numvertices: c_int, report: *mut ElementReport,
) -> bool {
    // int overflow wraps, as in the engine
    let last = firstvertex.wrapping_add(numvertices).wrapping_sub(1);
    let n = numtriangles.wrapping_mul(3);
    if n <= 0 {
        return true;
    }
    let e3i = (!element3i.is_null()).then(|| from_raw_parts_mut(element3i, n as usize));
    let e3s = (!element3s.is_null()).then(|| from_raw_parts_mut(element3s, n as usize));
    validate_elements(e3i, e3s, firstvertex, last, &mut *report)
}

/// bit i set if triangle i has (almost) no area; NaN counts as an area
#[inline(always)]
unsafe fn degenerate(e: [*const [c_int; 3]; 4], vertex3f: *const f32) -> u32 {
    let vertex = |i: usize, k: usize| vertex3f.add((*e[i])[k] as usize * 3);
    let corner = |k: usize| F4::gather3([vertex(0, k), vertex(1, k), vertex(2, k), vertex(3, k)]);
    let (a, b, c) = (corner(0), corner(1), corner(2));
    let normal = cross(sub(b, a), sub(c, a));
    // squared length of twice the area
    dot(normal, normal).less_mask(0.001)
}

/// `Mod_RemoveDegenerateTriangles`: copies the triangles that have an area and returns their number. Triangles with
/// a negative index are dropped (the C reads out of bounds there).
///
/// # Safety
/// `inelement3i` has `numtriangles` * 3 indices, `vertex3f` reaches past the largest of them, `outelement3i` has room
/// for as many indices and is either the input list itself or doesn't overlap it.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_removedegeneratetriangles(numtriangles: c_int, inelement3i: *const c_int, outelement3i: *mut c_int, vertex3f: *const f32) -> c_int {
    let total = numtriangles.max(0) as usize;
    let mut out = 0;
    for t in (0..total).step_by(4) {
        // Four triangles at once. In place, writing one only overwrites it or earlier ones, so the later ones can
        // still be read from the list.
        let mut e = inelement3i.add(t * 3) as *const [c_int; 3];
        let mut last = [[-1; 3]; 4];
        if total - t < 4 {
            core::ptr::copy_nonoverlapping(e, last.as_mut_ptr(), total - t);
            e = last.as_ptr();
        }
        let mut keep = 0;
        if !any_negative(e as *const c_int) {
            keep = !degenerate([e, e.add(1), e.add(2), e.add(3)], vertex3f);
        } else {
            for i in 0..4 {
                let tri = *e.add(i);
                if tri[0] | tri[1] | tri[2] >= 0 {
                    keep |= !degenerate([e.add(i); 4], vertex3f) & 1 << i;
                }
            }
        }
        for i in 0..4 {
            if keep >> i & 1 != 0 {
                *(outelement3i.add(out * 3) as *mut [c_int; 3]) = *e.add(i);
                out += 1;
            }
        }
    }
    out as c_int
}
