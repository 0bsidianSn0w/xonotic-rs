// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Which surfaces of a model `R_DrawModelSurfaces` draws, in which order, and which lightmaps have to be rebuilt.

use crate::sys::{model_brush_lightstyleinfo_s as lightstyleinfo_t, msurface_t};
use core::ffi::{c_int, c_uchar};
use core::slice::{from_raw_parts, from_raw_parts_mut};

/// The inverse of `sorted` (`pos[sorted[i] - start] = i`), if it maps `start..` onto itself.
fn sorted_positions(sorted: &[c_int], start: c_int, pos: &mut [c_int]) -> bool {
    pos.fill(-1);
    for (i, &j) in sorted.iter().enumerate() {
        match pos.get_mut(j.wrapping_sub(start) as usize) {
            Some(p) if *p < 0 => *p = i as c_int,
            _ => return false,
        }
    }
    true
}

/// `R_MakeSortedSurfacePositions` without the allocation
///
/// # Safety
/// `sorted` and `pos` have `n` elements.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_sorted_positions(sorted: *const c_int, start: c_int, n: c_int, pos: *mut c_int) -> bool {
    sorted_positions(from_raw_parts(sorted, n as usize), start, from_raw_parts_mut(pos, n as usize))
}

/// a bit for each of 64 bytes that isn't 0
#[inline(always)]
fn nonzero64(flags: &[u8; 64]) -> u64 {
    #[cfg(target_arch = "x86_64")]
    unsafe {
        use core::arch::x86_64::*;
        let load = |i: usize| _mm_loadu_si128(flags.as_ptr().add(i * 16) as *const __m128i);
        let (v, zero) = ([load(0), load(1), load(2), load(3)], _mm_setzero_si128());
        let any = _mm_or_si128(_mm_or_si128(v[0], v[1]), _mm_or_si128(v[2], v[3]));
        if _mm_movemask_epi8(_mm_cmpeq_epi8(any, zero)) == 0xFFFF {
            return 0;
        }
        !v.iter().enumerate().fold(0, |bits, (i, &v)| bits | (_mm_movemask_epi8(_mm_cmpeq_epi8(v, zero)) as u64) << (i * 16))
    }
    #[cfg(not(target_arch = "x86_64"))]
    flags.iter().enumerate().fold(0, |bits, (i, &f)| bits | ((f != 0) as u64) << i)
}

/// calls `f` with the number of each bit that is set
#[inline(always)]
fn each_bit(mut bits: u64, base: usize, mut f: impl FnMut(usize)) {
    while bits != 0 {
        f(base + bits.trailing_zeros() as usize);
        bits &= bits - 1;
    }
}

/// `R_VisibleSurfacesSorted`: the visible world surfaces in sorted order, the same list as testing `visible` at every
/// sorted position. The mostly-zero flags are scanned in order, the visible ones set a bit at their sorted position,
/// and the bits are read back in order. Returns how many there are.
///
/// # Safety
/// `visible`, `sorted` and `sortedpos` have `n` elements, from the first surface on; `sortedpos` is from
/// `xrs_material_sorted_positions`; `bits` has room for `n` bits and `list` for `n` surfaces.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_visible_surfaces(
    surfaces: *const msurface_t, visible: *const c_uchar, sorted: *const c_int, sortedpos: *const c_int, n: c_int, bits: *mut u64, list: *mut *const msurface_t,
) -> c_int {
    let n = n as usize;
    let (visible, sorted, sortedpos) = (from_raw_parts(visible, n), from_raw_parts(sorted, n), from_raw_parts(sortedpos, n));
    let bits = from_raw_parts_mut(bits, n.div_ceil(64));
    bits.fill(0);
    let mut mark = |i: usize| {
        let p = *sortedpos.get_unchecked(i) as usize;
        *bits.get_unchecked_mut(p >> 6) |= 1 << (p & 63);
    };
    let (blocks, tail) = visible.as_chunks::<64>();
    for (i, block) in blocks.iter().enumerate() {
        each_bit(nonzero64(block), i * 64, &mut mark);
    }
    for (i, _) in tail.iter().enumerate().filter(|(_, &v)| v != 0) {
        mark(blocks.len() * 64 + i);
    }
    let mut count = 0;
    for (w, &word) in bits.iter().enumerate() {
        each_bit(word, w * 64, |p| {
            *list.add(count) = surfaces.offset(*sorted.get_unchecked(p) as isize);
            count += 1;
        });
    }
    count as c_int
}

/// The surfaces from `start` to `end`: all of them in sorted order, only the visible ones (if `visible` isn't null), or
/// all of them in their own order (if `sorted` is null). Returns how many there are.
///
/// # Safety
/// `sorted` has at least `end` elements, `visible` one per surface, `list` has room.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_surfaces(surfaces: *const msurface_t, sorted: *const c_int, visible: *const c_uchar, start: c_int, end: c_int, list: *mut *const msurface_t) -> c_int {
    let mut count = 0;
    for i in start as isize..end as isize {
        let j = if sorted.is_null() { i } else { *sorted.offset(i) as isize };
        if visible.is_null() || *visible.offset(j) != 0 {
            *list.add(count) = surfaces.offset(j);
            count += 1;
        }
    }
    count as c_int
}

/// Marks lightmaps as dirty if their lightstyle's value changed. We do this by using style chains because most styles
/// do not change on most frames, and most surfaces do not have styles on them.
///
/// # Safety
/// `styles` has `count` elements with valid lists, `values` has 256 (as many as there are styles).
#[no_mangle]
pub unsafe extern "C" fn xrs_material_dirty_lightmaps(styles: *mut lightstyleinfo_t, count: c_int, values: *const u16, update: *mut bool) {
    for i in 0..count.max(0) as usize {
        let style = &mut *styles.add(i);
        let value = *values.offset(style.style as isize) as c_int;
        if style.value != value {
            style.value = value;
            for j in 0..style.numsurfaces.max(0) as usize {
                *update.offset(*style.surfacelist.add(j) as isize) = true;
            }
        }
    }
}
