// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c and engine/collision.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Lines traced against alias models that are not in their first frame: Mod_MDLMD2MD3_TraceLine, with the mesh loop of
//! collision.c it uses. The other cases go to the collision tree and stay in the C, as does Mod_MDLMD2MD3_TraceBox.

use crate::collision::xrs_collision_traceline_triangle;
use crate::sys::{frameblend_s, model_s, msurface_s, skeleton_s, trace_s};
use core::cell::Cell;
use core::ffi::c_int;
use core::mem::zeroed;
use core::ptr::null_mut;

type V3 = [f32; 3];

const SUPERCONTENTS_SOLID: c_int = 0x0000_0001;
const SUPERCONTENTS_OPAQUE: c_int = 0x0000_1000;
/// checked in model_alias.c
const MATERIALFLAGMASK_TRANSLUCENT: c_int = 0x000c_1a90;

thread_local! {
    /// Vertices in the traced frame. Kept, as traces come in bursts.
    static VERTICES: Cell<Vec<V3>> = const { Cell::new(Vec::new()) };
}

/// the animated vertices
unsafe fn animate(m: *mut model_s, frameblend: *const frameblend_s, skeleton: *const skeleton_s) -> Vec<V3> {
    let mut vertices = VERTICES.take();
    let n = (*m).surfmesh.num_vertices.max(0) as usize;
    if vertices.len() < n {
        vertices.resize(n, [0.0; 3]);
    }
    if let Some(animate) = (*m).AnimateVertices {
        animate(m, frameblend, skeleton, vertices.as_mut_ptr() as *mut f32, null_mut(), null_mut(), null_mut());
    }
    vertices
}

unsafe fn reset(trace: *mut trace_s, [hit, skip, skipmaterial]: [c_int; 3]) {
    *trace = zeroed();
    (*trace).fraction = 1.0;
    (*trace).hitsupercontentsmask = hit;
    (*trace).skipsupercontentsmask = skip;
    (*trace).skipmaterialflagsmask = skipmaterial;
}

/// a surface's triangles and contents
unsafe fn triangles<'a>(m: *const model_s, surface: &msurface_s) -> (&'a [[i32; 3]], c_int) {
    let elements = ((*m).surfmesh.data_element3i as *const [i32; 3]).wrapping_add(surface.num_firsttriangle.max(0) as usize);
    let elements = if surface.num_triangles > 0 { core::slice::from_raw_parts(elements, surface.num_triangles as usize) } else { &[] };
    // a quake model without skins has no textures (the C crashes)
    let flags = if surface.texture.is_null() { 0 } else { (*surface.texture).basematerialflags };
    let opaque = if flags & MATERIALFLAGMASK_TRANSLUCENT != 0 { 0 } else { SUPERCONTENTS_OPAQUE };
    (elements, SUPERCONTENTS_SOLID | opaque)
}

unsafe fn surfaces<'a>(m: *const model_s) -> &'a [msurface_s] {
    super::slice_mut((*m).data_surfaces, (*m).num_surfaces)
}

/// Mod_MDLMD2MD3_TraceLine for an animated model
///
/// # Safety
/// A loaded alias model, blends and skeleton as its AnimateVertices takes them, a trace to write, 3 floats at
/// `start` and `end`.
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_traceline(
    m: *mut model_s,
    frameblend: *const frameblend_s,
    skeleton: *const skeleton_s,
    trace: *mut trace_s,
    start: *const f32,
    end: *const f32,
    hitsupercontentsmask: c_int,
    skipsupercontentsmask: c_int,
    skipmaterialflagsmask: c_int,
    impactnudge: f32,
) {
    reset(trace, [hitsupercontentsmask, skipsupercontentsmask, skipmaterialflagsmask]);
    // frame 0 without weight means the mesh as it is
    let still = !frameblend.is_null() && (*frameblend).subframe == 0 && (*frameblend).lerp == 0.0 && skeleton.is_null();
    let buffer = if still { Vec::new() } else { animate(m, frameblend, skeleton) };
    let vertices = if still { (*m).surfmesh.data_vertex3f as *const V3 } else { buffer.as_ptr() };
    for surface in surfaces(m) {
        let (elements, contents) = triangles(m, surface);
        for e in elements {
            let [a, b, c] = e.map(|i| vertices.offset(i as isize) as *const f32);
            xrs_collision_traceline_triangle(trace, start, end, a, b, c, contents, 0, surface.texture, impactnudge);
        }
    }
    if !still {
        VERTICES.set(buffer);
    }
}
