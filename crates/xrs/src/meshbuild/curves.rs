// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/curves.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
// curves.c was written by Ashley Rose Hale (LadyHavoc) on 2004-10-17 and placed into the public domain; later
// changes to it are by the DarkPlaces contributors.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Quake 3 curved surfaces (replaces engine/curves.c). A patch is a grid of control points, each 3x3 block of
//! them (sharing its border with the next) a quadratic spline surface. The same code makes the visible mesh and the
//! collision mesh, so the vertices must match the C to the last bit or movement prediction breaks.

use super::simd::{dot, fill_counting, sub, F4};
use core::array::from_fn;
use core::ffi::c_int;
use core::slice::{from_raw_parts, from_raw_parts_mut};

/// PATCH_LODS_NUM: level 0 is for collision, 1 for drawing
const PATCH_LODS: usize = 2;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PatchLod {
    pub xtess: c_int,
    pub ytess: c_int,
}

/// patchinfo_t of engine/curves.h (curves.c checks the layout)
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PatchInfo {
    pub xsize: c_int,
    pub ysize: c_int,
    pub lods: [PatchLod; PATCH_LODS],
}
const _: () = assert!(core::mem::size_of::<PatchInfo>() == 24 && core::mem::offset_of!(PatchInfo, lods) == 8);

/// `Q3PatchDimForTess`: vertices along a side of `size` control points at this tesselation factor. 0 stands for a
/// half: it drops the middle row or column of each 3x3 block.
#[no_mangle]
pub extern "C" fn xrs_q3patch_dimfortess(size: c_int, tess: c_int) -> c_int {
    let steps = size.wrapping_sub(1);
    match tess {
        1.. => steps.wrapping_mul(tess).wrapping_add(1),
        0 => steps / 2 + 1,
        _ => 0,
    }
}

/// quadratic spline weights of the three control points at step `i` of `max`
#[inline(always)]
fn weights(i: c_int, max: c_int) -> [f32; 3] {
    let p = i as f32 / max as f32;
    [(1.0 - p) * (1.0 - p), (1.0 - p) * (2.0 * p), p * p]
}

#[inline(always)]
fn blend<const N: usize>(p: [[f32; N]; 3], w: [f32; 3]) -> [f32; N] {
    from_fn(|c| p[0][c] * w[0] + p[1][c] * w[1] + p[2][c] * w[2])
}

/// what Q3PatchTesselateFloat gets, with the derived sizes
struct Grid {
    outputstride: isize,
    output: *mut f32,
    /// control points
    width: usize,
    height: usize,
    inputstride: isize,
    input: *const f32,
    /// steps per 3x3 block
    xmax: c_int,
    ymax: c_int,
    /// output vertices
    outputwidth: usize,
    outputheight: usize,
}

impl Grid {
    #[inline(always)]
    unsafe fn control(&self, index: usize) -> *const f32 {
        self.input.byte_offset(index as isize * self.inputstride)
    }
    #[inline(always)]
    unsafe fn vertex(&self, index: usize) -> *mut f32 {
        self.output.byte_offset(index as isize * self.outputstride)
    }

    /// A well-formed patch (odd sizes) with `N` floats per vertex. Each output vertex is written once: the C also
    /// computes the last row and column of each block, then overwrites them with the next block's first.
    unsafe fn tesselate<const N: usize>(&self) {
        // the weights of each column are the same for every block and row
        let mut small = [[0.0; 3]; 33];
        let mut large = Vec::new();
        let columns = self.xmax as usize + 1;
        let xweights = if columns <= small.len() {
            &mut small[..columns]
        } else {
            large.resize(columns, [0.0; 3]);
            &mut large[..]
        };
        for (x, w) in xweights.iter_mut().enumerate() {
            *w = weights(x as c_int, self.xmax);
        }
        let mut row = 0;
        for k in (0..self.height - 1).step_by(2) {
            let last = k + 2 >= self.height - 1;
            for y in 0..self.ymax + last as c_int {
                // collapse the three rows of control points into one
                let yw = weights(y, self.ymax);
                let column = |l: usize| -> [f32; N] {
                    blend(from_fn(|r| *(self.control((k + r) * self.width + l) as *const [f32; N])), yw)
                };
                let mut v = self.vertex(row * self.outputwidth);
                let mut left = column(0);
                for l in (0..self.width - 1).step_by(2) {
                    let p = [left, column(l + 1), column(l + 2)];
                    let last = l + 2 >= self.width - 1;
                    for &xw in &xweights[..self.xmax as usize + last as usize] {
                        *(v as *mut [f32; N]) = blend(p, xw);
                        v = v.wrapping_byte_offset(self.outputstride);
                    }
                    left = p[2];
                }
                row += 1;
            }
        }
    }

    /// Any other patch: every write of the C in its order, except those past the end of the output. Even sizes make
    /// the C read a column or row past the end of the input; here the last control point stands in for it.
    unsafe fn tesselate_unusual(&self, numcomponents: usize) {
        let inputs = self.width * self.height;
        let outputs = self.outputwidth * self.outputheight;
        for k in (0..self.height - 1).step_by(2) {
            for l in (0..self.width - 1).step_by(2) {
                let cp: [[*const f32; 3]; 3] = from_fn(|y| from_fn(|x| self.control(((k + y) * self.width + l + x).min(inputs - 1))));
                for y in 0..=self.ymax {
                    let yw = weights(y, self.ymax);
                    let start = (k * self.ymax as usize / 2 + y as usize) * self.outputwidth + l * self.xmax as usize / 2;
                    for x in 0..=self.xmax {
                        if start + x as usize >= outputs {
                            break;
                        }
                        let xw = weights(x, self.xmax);
                        let v = self.vertex(start + x as usize);
                        for c in 0..numcomponents {
                            let p: [[f32; 1]; 3] = from_fn(|x| blend(from_fn(|y| [*cp[y][x].add(c)]), yw));
                            *v.add(c) = blend(p, xw)[0];
                        }
                    }
                }
            }
        }
    }
}

/// `Q3PatchTesselateFloat`: the vertices of a patch, each of `numcomponents` floats. A negative tesselation factor
/// gives a grid without vertices, so nothing is written.
///
/// # Safety
/// `patchvertices` has `patchwidth` * `patchheight` vertices `inputstride` bytes apart, `outputvertices` room for
/// Q3PatchDimForTess of both sizes `outputstride` bytes apart; they don't overlap.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_q3patch_tesselatefloat(
    numcomponents: c_int, outputstride: c_int, outputvertices: *mut f32, patchwidth: c_int, patchheight: c_int,
    inputstride: c_int, patchvertices: *const f32, tesselationwidth: c_int, tesselationheight: c_int,
) {
    let outputwidth = xrs_q3patch_dimfortess(patchwidth, tesselationwidth);
    let outputheight = xrs_q3patch_dimfortess(patchheight, tesselationheight);
    if patchwidth < 2 || patchheight < 2 || outputwidth <= 0 || outputheight <= 0 || numcomponents <= 0 {
        return;
    }
    let grid = Grid {
        outputstride: outputstride as isize,
        output: outputvertices,
        width: patchwidth as usize,
        height: patchheight as usize,
        inputstride: inputstride as isize,
        input: patchvertices,
        xmax: tesselationwidth.wrapping_mul(2).max(1),
        ymax: tesselationheight.wrapping_mul(2).max(1),
        outputwidth: outputwidth as usize,
        outputheight: outputheight as usize,
    };
    // vertices that overlap each other would show the order of writes
    if patchwidth % 2 == 1 && patchheight % 2 == 1 && outputstride as i64 >= numcomponents as i64 * 4 {
        match numcomponents {
            2 => return grid.tesselate::<2>(),
            3 => return grid.tesselate::<3>(),
            4 => return grid.tesselate::<4>(),
            _ => {}
        }
    }
    grid.tesselate_unusual(numcomponents as usize)
}

/// the C's `(int)` of a double, INT_MIN for what doesn't fit (x86's cvttsd2si; elsewhere it saturates, as `as` does)
pub(crate) fn c_int_from(x: f64) -> c_int {
    if cfg!(target_arch = "x86_64") && !(x > -2147483649.0 && x < 2147483648.0) {
        c_int::MIN
    } else {
        x as c_int
    }
}

/// the tesselation factor for the largest curve area found
pub(crate) fn tesselation_for(largestsquared3xcurvearea: f32, tolerance: f32) -> c_int {
    // in double, with the C library's pow and log, as the C
    let f = (((largestsquared3xcurvearea / 64.0) as f64).powf(0.25) / tolerance as f64) as f32;
    if (f as f64) < 0.0001 {
        0 // totally flat
    } else if f < 2.0 {
        1
    } else {
        c_int_from(((f as f64).ln() / core::f64::consts::LN_2).floor()).wrapping_add(1)
    }
}

/// How far the curve a, control, b is from the line a, b: the squared double area of the triangle they span, which
/// is three times the area under the curve. Written without a cross product, to work for any number of components.
#[inline(always)]
fn squared_3x_curve_area(a: &[f32], control: &[f32], b: &[f32]) -> f32 {
    let (mut aa, mut bb, mut ab) = (0.0f32, 0.0f32, 0.0f32);
    for ((&a, &b), &c) in a.iter().zip(b).zip(control) {
        let (xa, xb) = (a - c, b - c);
        aa += xa * xa;
        ab += xa * xb;
        bb += xb * xb;
    }
    aa * bb - ab * ab
}

/// squared_3x_curve_area of four curves with 3 components
#[inline(always)]
unsafe fn four_areas(curves: [*const f32; 4], step: usize) -> F4 {
    let [p, q, r, s] = curves;
    let point = |k: usize| F4::gather3([p.add(k * step), q.add(k * step), r.add(k * step), s.add(k * step)]);
    let (a, control, b) = (point(0), point(1), point(2));
    let (xa, xb) = (sub(a, control), sub(b, control));
    let (aa, ab, bb) = (dot(xa, xa), dot(xa, xb), dot(xb, xb));
    aa.mul(bb).sub(ab.mul(ab))
}

/// The largest area over the curves starting at each (x, y) of the ranges, their three control points `step` floats
/// apart. Curves that would run past the end of the patch (even sizes) are left out. Only a larger value replaces
/// the 0 it starts from (NaN never does), so the order doesn't matter.
#[inline(always)]
pub(crate) fn largest_area(points: &[f32], width: usize, components: usize, ys: impl Iterator<Item = usize>, xs: impl Iterator<Item = usize> + Clone, step: usize) -> f32 {
    let mut largest = 0.0;
    let mut four = F4::splat(0.0);
    let mut waiting = [points.as_ptr(); 4];
    let mut n = 0;
    for y in ys {
        for x in xs.clone() {
            let i = (y * width + x) * components;
            let Some(curve) = points.get(i..i + 2 * step + components) else { continue };
            if components == 3 {
                waiting[n % 4] = curve.as_ptr();
                n += 1;
                if n % 4 == 0 {
                    // SAFETY: each pointer starts a slice that holds the whole curve
                    four = four.raise_to(unsafe { four_areas(waiting, step) });
                }
            } else {
                let area = squared_3x_curve_area(&curve[..components], &curve[step..step + components], &curve[2 * step..]);
                if largest < area {
                    largest = area;
                }
            }
        }
    }
    if n % 4 != 0 {
        // the places not refilled hold curves already counted, or in the first round none: repeat a good one
        let good = waiting[0];
        let last = core::array::from_fn(|i| if i < n % 4 { waiting[i] } else { good });
        // SAFETY: as above
        four = four.raise_to(unsafe { four_areas(last, step) });
    }
    largest.max(four.highest())
}

/// Q3PatchTesselationOnX or OnY
unsafe fn tesselation_on(on_y: bool, patchwidth: c_int, patchheight: c_int, components: c_int, points: *const f32, tolerance: f32) -> c_int {
    let largest = if patchwidth <= 0 || patchheight <= 0 || components <= 0 {
        0.0
    } else {
        let (w, h, n) = (patchwidth as usize, patchheight as usize, components as usize);
        let points = from_raw_parts(points, w * h * n);
        let area = |n: usize| {
            if on_y {
                largest_area(points, w, n, (0..h - 1).step_by(2), 0..w, w * n)
            } else {
                largest_area(points, w, n, 0..h, (0..w - 1).step_by(2), n)
            }
        };
        // the engine always asks for 3: a constant here unrolls the loops
        if n == 3 { area(3) } else { area(n) }
    };
    tesselation_for(largest, tolerance)
}

/// `Q3PatchTesselationOnX`: the factor needed along x to stay within the tolerance
///
/// # Safety
/// `points` has `patchwidth` * `patchheight` * `components` floats.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3patch_tesselationonx(patchwidth: c_int, patchheight: c_int, components: c_int, points: *const f32, tolerance: f32) -> c_int {
    tesselation_on(false, patchwidth, patchheight, components, points, tolerance)
}

/// `Q3PatchTesselationOnY`: the factor needed along y
///
/// # Safety
/// As xrs_q3patch_tesselationonx.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3patch_tesselationony(patchwidth: c_int, patchheight: c_int, components: c_int, points: *const f32, tolerance: f32) -> c_int {
    tesselation_on(true, patchwidth, patchheight, components, points, tolerance)
}

/// For each of the four corners, the first vertex of the grid (among those the curve passes through: every second
/// row and column) at the same place, or -1. All four in one pass over the grid.
#[inline(always)]
unsafe fn find_equal_vertices(components: usize, corners: [*const f32; 4], vertices: *const f32, width: c_int, height: c_int) -> [c_int; 4] {
    let mut found = [-1; 4];
    let mut offset = 0;
    for y in (0..height).step_by(2) {
        for x in (0..width).step_by(2) {
            let mut differs = [false; 4];
            for c in 0..components {
                let v = *vertices.add(offset + c);
                let corner = corners.map(|p| *p.add(c));
                // 0.05f is the smallest float above the C's double 0.05; NaN doesn't differ
                differs = from_fn(|i| differs[i] | ((corner[i] - v).abs() >= 0.05));
                if differs == [true; 4] {
                    break;
                }
            }
            if differs != [true; 4] {
                for i in 0..4 {
                    if !differs[i] && found[i] < 0 {
                        found[i] = y * width + x;
                    }
                }
            }
            offset += components * 2;
        }
        // as the C: with an even width this drifts from the start of the row, but stays within the grid
        offset += components * (width as usize - 1);
    }
    found
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    X,
    Y,
}

/// column and row of a vertex number; None for -1
fn place(p: c_int, width: c_int) -> Option<(c_int, c_int)> {
    (p >= 0).then(|| (p % width, p / width))
}

/// the side of the grid along which two vertices lie, and their distance
fn side(p1: (c_int, c_int), p2: (c_int, c_int)) -> Option<(Side, c_int)> {
    match (p1.0 == p2.0, p1.1 == p2.1) {
        (true, false) => Some((Side::Y, (p2.1 - p1.1).abs())),
        (false, true) => Some((Side::X, (p2.0 - p1.0).abs())),
        _ => None,
    }
}

/// `Q3PatchAdjustTesselation`: where two patches touch, raises the lower tesselation factor to the higher, so that no
/// gap shows. Returns 1 if it changed anything.
///
/// # Safety
/// The vertex arrays have xsize * ysize * `numcomponents` floats of their patch; the patches are different.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3patch_adjusttesselation(
    numcomponents: c_int, patch1: *mut PatchInfo, patchvertices1: *const f32, patch2: *mut PatchInfo, patchvertices2: *const f32,
) -> c_int {
    let (p1, p2) = (&mut *patch1, &mut *patch2);
    if p1.xsize <= 0 || p1.ysize <= 0 || p2.xsize <= 0 || p2.ysize <= 0 {
        return 0;
    }
    let n = numcomponents.max(0) as usize;
    // look for each corner of one patch in the other
    let corners = |p: &PatchInfo| [0, p.xsize - 1, p.xsize * (p.ysize - 1), p.xsize * p.ysize - 1];
    let find = |ids: [c_int; 4], from: *const f32, grid: *const f32, p: &PatchInfo| {
        let at = ids.map(|i| from.add(i as usize * n));
        // the engine always has 3 components: a constant here unrolls the loops
        if n == 3 {
            find_equal_vertices(3, at, grid, p.xsize, p.ysize)
        } else {
            find_equal_vertices(n, at, grid, p.xsize, p.ysize)
        }
    };
    let (c1, c2) = (corners(p1), corners(p2));
    let in2 = find(c1, patchvertices1, patchvertices2, p2);
    let in1 = find(c2, patchvertices2, patchvertices1, p1);
    if in1.iter().chain(&in2).filter(|&&i| i >= 0).count() < 2 {
        return 0; // most pairs of patches
    }
    // where each common vertex is in both patches
    let common: [_; 8] = from_fn(|i| {
        let (id1, id2) = if i < 4 { (c1[i], in2[i]) } else { (in1[i - 4], c2[i - 4]) };
        Some((place(id1, p1.xsize)?, place(id2, p2.xsize)?))
    });

    let mut modified = 0;
    for i in 0..8 {
        let Some(a) = common[i] else { continue };
        for b in common[i + 1..].iter().flatten() {
            // two common vertices on a side of both patches, equally far apart
            let (Some((side1, dist1)), Some((side2, dist2))) = (side(a.0, b.0), side(a.1, b.1)) else {
                continue;
            };
            if dist1 != dist2 {
                continue;
            }
            for (l1, l2) in p1.lods.iter_mut().zip(&mut p2.lods) {
                let t1 = if side1 == Side::X { &mut l1.xtess } else { &mut l1.ytess };
                let t2 = if side2 == Side::X { &mut l2.xtess } else { &mut l2.ytess };
                if *t1 != *t2 {
                    let t = (*t1).max(*t2);
                    *t1 = t;
                    *t2 = t;
                    modified = 1;
                }
            }
        }
    }
    modified
}

/// `Q3PatchTriangleElements`: the triangles of a grid of `width` * `height` vertices, two per cell. Every second row
/// runs backwards, so that consecutive triangles stay close together (good for collision).
///
/// # Safety
/// `elements` has room for (`width` - 1) * (`height` - 1) * 6 indices.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3patch_triangleelements(elements: *mut c_int, width: c_int, height: c_int, firstvertex: c_int) {
    if width < 2 || height < 2 {
        return;
    }
    let cells = width as usize - 1;
    let rows = from_raw_parts_mut(elements as *mut [c_int; 6], cells * (height as usize - 1)).chunks_exact_mut(cells);
    let mut start = firstvertex;
    for (y, row) in rows.enumerate() {
        if y % 2 == 0 {
            let (a, b) = (start, start.wrapping_add(width));
            fill_counting(row, [a, b, a.wrapping_add(1), b, b.wrapping_add(1), a.wrapping_add(1)], 1);
        } else {
            let a = start.wrapping_add(width - 2);
            let b = a.wrapping_add(width);
            fill_counting(row, [b, b.wrapping_add(1), a.wrapping_add(1), a, b, a.wrapping_add(1)], -1);
        }
        start = start.wrapping_add(width);
    }
}
