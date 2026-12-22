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

//! The last step of a dynamic mesh (HUD, text, CSQC polygons, decals) before it is drawn, several times per frame
//! (replaces Mod_Mesh_MakeSortedSurfaces, Mod_Mesh_ComputeBounds and Mod_Mesh_Validate in engine/model_shared.c).

use super::simd::F4;
use crate::sys::{model_t, msurface_t, texture_t};
use core::ffi::c_int;
use core::slice::{from_raw_parts, from_raw_parts_mut};
use std::cell::RefCell;

/// a slice that may come as NULL or with a negative count when empty
unsafe fn list_mut<'a, T>(p: *mut T, n: c_int) -> &'a mut [T] {
    if n <= 0 { &mut [] } else { from_raw_parts_mut(p, n as usize) }
}

/// Groups surfaces by texture in linear time (the C goes over all surfaces once per texture). Kept between frames:
/// after the first few there is nothing left to allocate.
struct TextureGroups {
    /// open addressing hash table: group + 1, or 0. Its size is a power of two, at least twice the groups.
    table: Vec<u32>,
    groups: Vec<Group>,
    /// the group of each surface
    of_surface: Vec<u32>,
}

struct Group {
    texture: *const texture_t,
    /// its place in the table
    slot: u32,
    /// number of surfaces, then where its next one goes in the sorted list
    count: u32,
}

impl TextureGroups {
    const fn new() -> Self {
        TextureGroups { table: Vec::new(), groups: Vec::new(), of_surface: Vec::new() }
    }

    /// the table slot with this texture, or the empty one where it belongs
    #[inline]
    fn slot(&self, texture: *const texture_t) -> usize {
        let mask = self.table.len() - 1;
        // the high bits of the product depend on all bits of the address
        let mut h = ((texture as usize as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 40) as usize & mask;
        while self.table[h] != 0 && self.groups[self.table[h] as usize - 1].texture != texture {
            h = (h + 1) & mask;
        }
        h
    }

    fn grow(&mut self) {
        let size = (self.table.len() * 2).max(64);
        self.table.clear();
        self.table.resize(size, 0);
        for i in 0..self.groups.len() {
            let slot = self.slot(self.groups[i].texture);
            self.table[slot] = i as u32 + 1;
            self.groups[i].slot = slot as u32;
        }
    }

    /// fills `sorted` with the surface numbers, textures in order of first appearance, and marks all as included
    fn sort(&mut self, surfaces: &mut [msurface_t], sorted: &mut [c_int]) {
        self.of_surface.clear();
        let mut last: (*const texture_t, u32) = (core::ptr::null(), u32::MAX);
        for s in surfaces.iter_mut() {
            s.included = true;
            let texture = s.texture as *const texture_t;
            // runs of the same texture are common
            if texture != last.0 || last.1 == u32::MAX {
                if self.groups.len() * 2 >= self.table.len() {
                    self.grow();
                }
                let slot = self.slot(texture);
                if self.table[slot] == 0 {
                    self.groups.push(Group { texture, slot: slot as u32, count: 0 });
                    self.table[slot] = self.groups.len() as u32;
                }
                last = (texture, self.table[slot] - 1);
            }
            self.groups[last.1 as usize].count += 1;
            self.of_surface.push(last.1);
        }
        let mut start = 0;
        for g in &mut self.groups {
            start += core::mem::replace(&mut g.count, start);
            self.table[g.slot as usize] = 0;
        }
        for (i, &g) in self.of_surface.iter().enumerate() {
            let next = &mut self.groups[g as usize].count;
            sorted[*next as usize] = i as c_int;
            *next += 1;
        }
        self.groups.clear();
    }
}

/// the same for up to 16 surfaces, where comparing them all is faster than hashing
fn sort_few(surfaces: &mut [msurface_t], sorted: &mut [c_int]) {
    let mut textures = [core::ptr::null_mut(); 16];
    for (t, s) in textures.iter_mut().zip(surfaces.iter_mut()) {
        s.included = true;
        *t = s.texture;
    }
    // bit i: surface i is not in the list yet
    let mut left = (1u32 << surfaces.len()) - 1;
    let mut sorted = sorted.iter_mut();
    while left != 0 {
        let texture = textures[left.trailing_zeros() as usize];
        let mut rest = left;
        while rest != 0 {
            let i = rest.trailing_zeros();
            rest &= rest - 1;
            if textures[i as usize & 15] == texture {
                left &= !(1 << i);
                if let Some(s) = sorted.next() {
                    *s = i as c_int;
                }
            }
        }
    }
}

thread_local! {
    static GROUPS: RefCell<TextureGroups> = const { RefCell::new(TextureGroups::new()) };
}

/// `Mod_Mesh_MakeSortedSurfaces`: the surface list in an order that changes textures as rarely as possible
///
/// # Safety
/// `mod_` is a mesh model with `num_surfaces` surfaces and as much room in `modelsurfaces_sorted`.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_mesh_makesortedsurfaces(mod_: *mut model_t) {
    let m = &mut *mod_;
    let surfaces = list_mut(m.data_surfaces, m.num_surfaces);
    m.submodelsurfaces_start = 0;
    m.submodelsurfaces_end = surfaces.len() as c_int;
    if !surfaces.is_empty() {
        let sorted = list_mut(m.modelsurfaces_sorted, m.num_surfaces);
        if surfaces.len() == 1 {
            surfaces[0].included = true;
            sorted[0] = 0;
        } else if surfaces.len() <= 16 {
            sort_few(surfaces, sorted);
        } else {
            GROUPS.with_borrow_mut(|g| g.sort(surfaces, sorted));
        }
    }
}

/// the smallest and largest x, y and z of a non-empty vertex list, as the C's loop finds them: starting with the
/// first vertex and replaced only by something smaller (larger). So a NaN in the first vertex stays, any other is
/// ignored, and of equal values (0 and -0) the first one stays.
#[inline(always)]
pub fn bounds(vertex3f: &[[f32; 3]]) -> ([f32; 3], [f32; 3]) {
    let first = vertex3f[0];
    let (mut lo, mut hi) = (first, first);
    // four vertices at a time, each lane as the C's loop
    let blocks = vertex3f.len() / 4;
    if blocks > 0 {
        let start = [F4::splat(first[0]), F4::splat(first[1]), F4::splat(first[2])];
        let (mut mins, mut maxs) = (start, start);
        for b in 0..blocks {
            // SAFETY: vertices b * 4 to b * 4 + 3 are within the slice
            let v = unsafe { F4::load3(vertex3f.as_ptr().add(b * 4) as *const f32) };
            for c in 0..3 {
                mins[c] = mins[c].lower_to(v[c]);
                maxs[c] = maxs[c].raise_to(v[c]);
            }
        }
        for c in 0..3 {
            lo[c] = mins[c].lowest();
            hi[c] = maxs[c].highest();
        }
    }
    for v in &vertex3f[blocks * 4..] {
        for c in 0..3 {
            if lo[c] > v[c] {
                lo[c] = v[c];
            }
            if hi[c] < v[c] {
                hi[c] = v[c];
            }
        }
    }
    for c in 0..3 {
        // the lanes lose which zero came first
        if lo[c] == 0.0 || hi[c] == 0.0 {
            let zero = vertex3f.iter().map(|v| v[c]).find(|&x| x == 0.0).unwrap_or(0.0);
            if lo[c] == 0.0 {
                lo[c] = zero;
            }
            if hi[c] == 0.0 {
                hi[c] = zero;
            }
        }
    }
    (lo, hi)
}

/// `Mod_Mesh_ComputeBounds`: the model's boxes and radius, for any rotation, from its vertices
///
/// # Safety
/// `mod_` is a mesh model with `surfmesh.num_vertices` vertices.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_mesh_computebounds(mod_: *mut model_t) {
    let m = &mut *mod_;
    if m.surfmesh.num_vertices <= 0 {
        for v in [&mut m.normalmins, &mut m.normalmaxs, &mut m.yawmins, &mut m.yawmaxs, &mut m.rotatedmins, &mut m.rotatedmaxs] {
            *v = [0.0; 3];
        }
        m.radius = 0.0;
        m.radius2 = 0.0;
        return;
    }
    let (mins, maxs) = bounds(from_raw_parts(m.surfmesh.data_vertex3f as *const [f32; 3], m.surfmesh.num_vertices as usize));
    let [x2, y2, z2] = [0, 1, 2].map(|c| {
        let (a, b) = (mins[c] * mins[c], maxs[c] * maxs[c]);
        // the max macro: b if either is NaN
        if a > b { a } else { b }
    });
    // a double square root rounded to float is the float square root
    let yawradius = (x2 + y2).sqrt();
    let rotatedradius = (x2 + y2 + z2).sqrt();
    m.normalmins = mins;
    m.normalmaxs = maxs;
    m.yawmins = [-yawradius, -yawradius, mins[2]];
    m.yawmaxs = [yawradius, yawradius, maxs[2]];
    m.rotatedmins = [-rotatedradius; 3];
    m.rotatedmaxs = [rotatedradius; 3];
    m.radius = rotatedradius;
    m.radius2 = x2 + y2 + z2;
}

/// `Mod_Mesh_Validate`: points elements outside their surface's vertices at its first one. True if there were any
/// (the engine prints the warning).
///
/// # Safety
/// `mod_` is a mesh model; its surfaces' triangles lie within `surfmesh.data_element3i`.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_mesh_validate(mod_: *mut model_t) -> bool {
    let m = &*mod_;
    let mut corrupt = false;
    for s in list_mut(m.data_surfaces, m.num_surfaces) {
        let first = s.num_firstvertex;
        let end = first.wrapping_add(s.num_vertices);
        let start = m.surfmesh.data_element3i.wrapping_offset(s.num_firsttriangle as isize * 3);
        for e in list_mut(start, s.num_triangles.wrapping_mul(3)) {
            let bad = *e < first || *e >= end;
            corrupt |= bad;
            *e = if bad { first } else { *e };
        }
    }
    corrupt
}
