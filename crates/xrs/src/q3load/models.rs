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

//! What is computed for each submodel (the world is the first): its bounds, and the list of everything in it that can
//! be hit, from which the BIH tree for collisions is built.

use super::faces::{c_max, c_min, extend};
use super::lump::slice;
use crate::sys::{bih_leaf_t, bih_leaftype_t, model_t};
use core::ffi::c_int;

const MATERIALFLAG_MESHCOLLISIONS: c_int = 1;

/// The bounds of a submodel in Mod_Q3BSP_Load: normalmins and normalmaxs (set from the file before) grow to enclose
/// all geometry of the model, because q3map2 sometimes lies (mostly to affect the lightgrid), which can in turn mess
/// up the farclip (as well as culling when outside the level - an unimportant concern). The others follow from them.
///
/// # Safety
/// `model` valid, with its surfaces and mesh.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_modelbounds(model: *mut model_t) {
    let (mut mins, mut maxs) = ((*model).normalmins, (*model).normalmaxs);
    let vertices = slice((*model).surfmesh.data_vertex3f as *const [f32; 3], (*model).surfmesh.num_vertices);
    for i in (*model).submodelsurfaces_start..(*model).submodelsurfaces_end {
        let s = &*(*model).data_surfaces.add(i as usize);
        for v in &vertices[s.num_firstvertex as usize..][..s.num_vertices as usize] {
            extend(&mut mins, &mut maxs, v);
        }
    }
    let m = &mut *model;
    (m.normalmins, m.normalmaxs) = (mins, maxs);
    let corner: [f32; 3] = core::array::from_fn(|k| c_max(mins[k].abs(), maxs[k].abs()));
    // (the C's square root is a double, of a float: that rounds to the same float)
    let radius = (corner[0] * corner[0] + corner[1] * corner[1] + corner[2] * corner[2]).sqrt();
    let yawradius = (corner[0] * corner[0] + corner[1] * corner[1]).sqrt();
    m.rotatedmins = [-radius; 3];
    m.rotatedmaxs = [radius; 3];
    m.yawmins = [-yawradius, -yawradius, mins[2]];
    m.yawmaxs = [yawradius, yawradius, maxs[2]];
    m.radius = radius;
    m.radius2 = radius * radius;
}

/// the box around a triangle, one unit larger each way
#[inline(always)]
unsafe fn triangle_leaf(type_: bih_leaftype_t, vertex3f: *const f32, e: *const c_int, textureindex: c_int, surfaceindex: c_int, itemindex: c_int) -> bih_leaf_t {
    let v = [0, 1, 2].map(|i| *(vertex3f.offset(*e.add(i) as isize * 3) as *const [f32; 3]));
    bih_leaf_t {
        type_,
        mins: core::array::from_fn(|k| c_min(v[0][k], c_min(v[1][k], v[2][k])) - 1.0),
        maxs: core::array::from_fn(|k| c_max(v[0][k], c_max(v[1][k], v[2][k])) + 1.0),
        textureindex,
        surfaceindex,
        itemindex,
    }
}

/// The part of Mod_MakeCollisionBIH before the tree is built: lists the triangles of the visible surfaces (if
/// `userendersurfaces`; else only those of materials that collide that way), the brushes and the triangles of the
/// collision surfaces, with their boxes. With `leafs` NULL, only counts them.
///
/// # Safety
/// `model` valid with its surfaces, meshes and brushes, the indices of its triangles valid; `leafs` NULL or with room
/// for as many as this function returned for it.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_bihleafs(model: *const model_t, userendersurfaces: bool, leafs: *mut bih_leaf_t) -> c_int {
    let m = &*model;
    let (start, end) = (m.submodelsurfaces_start as isize, m.submodelsurfaces_end as isize);
    let brushes = m.firstmodelbrush as isize..m.firstmodelbrush as isize + m.nummodelbrushes as isize;
    let visible = |s: &crate::sys::msurface_t| userendersurfaces || (*s.texture).basematerialflags & MATERIALFLAG_MESHCOLLISIONS != 0;
    let mut n = 0;
    if leafs.is_null() {
        for i in start..end {
            let s = &*m.data_surfaces.offset(i);
            if visible(s) {
                n += s.num_triangles;
            }
            if !userendersurfaces {
                n += s.num_collisiontriangles;
            }
        }
        if !userendersurfaces {
            n += brushes.filter(|&i| !(*m.brush.data_brushes.offset(i)).colbrushf.is_null()).count() as c_int;
        }
        return n;
    }

    let mut out = leafs;
    let mut put = |leaf: bih_leaf_t| {
        out.write(leaf);
        out = out.add(1);
        n += 1;
    };
    for i in start..end {
        let s = &*m.data_surfaces.offset(i);
        if s.num_triangles > 0 && visible(s) {
            let texture = s.texture.offset_from(m.data_textures) as c_int;
            for t in s.num_firsttriangle..s.num_firsttriangle + s.num_triangles {
                put(triangle_leaf(bih_leaftype_t::BIH_RENDERTRIANGLE, m.surfmesh.data_vertex3f, m.surfmesh.data_element3i.offset(t as isize * 3), texture, i as c_int, t));
            }
        }
    }
    if !userendersurfaces {
        for i in brushes {
            let b = &*m.brush.data_brushes.offset(i);
            if let Some(c) = b.colbrushf.as_ref() {
                put(bih_leaf_t {
                    type_: bih_leaftype_t::BIH_BRUSH,
                    mins: c.mins,
                    maxs: c.maxs,
                    textureindex: b.texture.offset_from(m.data_textures) as c_int,
                    surfaceindex: -1,
                    itemindex: i as c_int,
                });
            }
        }
        for i in start..end {
            let s = &*m.data_surfaces.offset(i);
            if s.num_collisiontriangles > 0 {
                let texture = s.texture.offset_from(m.data_textures) as c_int;
                for t in s.num_firstcollisiontriangle..s.num_firstcollisiontriangle + s.num_collisiontriangles {
                    put(triangle_leaf(bih_leaftype_t::BIH_COLLISIONTRIANGLE, m.brush.data_collisionvertex3f, m.brush.data_collisionelement3i.offset(t as isize * 3), texture, i as c_int, t));
                }
            }
        }
    }
    n
}
