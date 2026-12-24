// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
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

//! The triangles of the map.

use super::env::Env;
use crate::models::load::destroy_buffers;
use crate::sys::{model_t, surfmesh_t};
use core::ffi::{c_int, c_void};
use core::mem::size_of;

/// `lightmaptriangle_t`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Triangle {
    /// the axis that is left out in the lightmap
    pub axis: usize,
    pub lightmapindex: c_int,
    /// in pixels
    pub size: [c_int; 2],
    pub offset: [c_int; 2],
    /// the corner with the lowest coordinates, on the grid of the lightmap but in units of the map
    pub base: [f32; 2],
    /// pixels per unit
    pub scale: f32,
    pub vertex: [[f32; 3]; 3],
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
}

/// `TriangleNormal`
pub fn triangle_normal([a, b, c]: &[[f32; 3]; 3]) -> [f32; 3] {
    [
        (a[1] - b[1]) * (c[2] - b[2]) - (a[2] - b[2]) * (c[1] - b[1]),
        (a[2] - b[2]) * (c[0] - b[0]) - (a[0] - b[0]) * (c[2] - b[2]),
        (a[0] - b[0]) * (c[1] - b[1]) - (a[1] - b[1]) * (c[0] - b[0]),
    ]
}

/// N floats per vertex copied from one mesh to the other, if the mesh has them
unsafe fn copy<const N: usize>(from: *const f32, to: *mut f32, source: isize, target: usize) {
    if !from.is_null() {
        *(to as *mut [f32; N]).add(target) = *(from as *const [f32; N]).offset(source);
    }
}

/// `Mod_GenerateLightmaps_UnweldTriangles`: gives all triangles vertices of their own, as each has another place in the
/// lightmap
pub unsafe fn unweld(env: &Env, model: &mut model_t) {
    let old: surfmesh_t = core::ptr::read(&model.surfmesh);
    let mesh = &mut model.surfmesh;
    mesh.num_vertices = old.num_triangles.wrapping_mul(3);
    let count = mesh.num_vertices as usize;
    // vertex, normal, svector, tvector, texcoord, lightmap texcoord, color
    let mut data = (env.alloc)(model.mempool, count * (4 * 12 + 2 * 8 + 16)) as *mut f32;
    let mut part = |floats: usize| {
        let p = data;
        data = data.wrapping_add(count * floats);
        p
    };
    mesh.data_vertex3f = part(3);
    mesh.data_normal3f = part(3);
    mesh.data_svector3f = part(3);
    mesh.data_tvector3f = part(3);
    mesh.data_texcoordtexture2f = part(2);
    mesh.data_texcoordlightmap2f = part(2);
    mesh.data_lightmapcolor4f = part(4);
    if mesh.num_vertices > 65536 {
        mesh.data_element3s = core::ptr::null_mut();
    }
    destroy_buffers(mesh, env.destroybuffer);

    // convert all triangles to unique vertex data
    let mut out = 0;
    for i in 0..model.num_surfaces.max(0) as usize {
        let surface = &mut *model.data_surfaces.add(i);
        surface.num_firstvertex = out as c_int;
        surface.num_vertices = surface.num_triangles.wrapping_mul(3);
        let elements = mesh.data_element3i.wrapping_offset(surface.num_firsttriangle as isize * 3);
        for j in 0..surface.num_vertices.max(0) as usize {
            // surfaces may share triangles, or have more than the map: no more vertices than there is room for
            if out >= count {
                break;
            }
            let v = *old.data_element3i.wrapping_offset(surface.num_firsttriangle as isize * 3).add(j) as isize;
            copy::<3>(old.data_vertex3f, mesh.data_vertex3f, v, out);
            copy::<3>(old.data_normal3f, mesh.data_normal3f, v, out);
            copy::<3>(old.data_svector3f, mesh.data_svector3f, v, out);
            copy::<3>(old.data_tvector3f, mesh.data_tvector3f, v, out);
            copy::<2>(old.data_texcoordtexture2f, mesh.data_texcoordtexture2f, v, out);
            copy::<2>(old.data_texcoordlightmap2f, mesh.data_texcoordlightmap2f, v, out);
            if old.data_lightmapcolor4f.is_null() {
                *(mesh.data_lightmapcolor4f as *mut [f32; 4]).add(out) = [1.0; 4];
            }
            copy::<4>(old.data_lightmapcolor4f, mesh.data_lightmapcolor4f, v, out);
            *elements.add(j) = out as c_int;
            out += 1;
        }
    }
    if !mesh.data_element3s.is_null() {
        for i in 0..count {
            *mesh.data_element3s.add(i) = *mesh.data_element3i.add(i) as u16;
        }
    }
    // find and update all submodels to use this new surfmesh data
    for i in 0..model.brush.numsubmodels.max(0) as usize {
        let submodel = *model.brush.submodels.add(i);
        // the first one can be the map itself
        core::ptr::copy(&raw const model.surfmesh, &raw mut (*submodel).surfmesh, 1);
    }
}

/// `Mod_GenerateLightmaps_CreateTriangleInformation`
pub unsafe fn triangles(env: &Env, model: &model_t) -> *mut Triangle {
    let memory = (env.alloc)(model.mempool, model.surfmesh.num_triangles.max(0) as usize * size_of::<Triangle>()) as *mut c_void as *mut Triangle;
    let vertices = model.surfmesh.data_vertex3f as *const [f32; 3];
    for i in 0..model.num_surfaces.max(0) as usize {
        let surface = &*model.data_surfaces.add(i);
        for t in surface.num_firsttriangle as isize..surface.num_firsttriangle as isize + surface.num_triangles as isize {
            let e = *(model.surfmesh.data_element3i as *const [c_int; 3]).offset(t);
            let v = e.map(|e| *vertices.offset(e as isize));
            let min = |a: f32, b: f32| if a < b { a } else { b };
            let max = |a: f32, b: f32| if a > b { a } else { b };
            let normal = triangle_normal(&v).map(f32::abs);
            // pick an axial projection based on the triangle normal
            let mut axis = 0;
            for k in 1..3 {
                if normal[k] > normal[axis] {
                    axis = k;
                }
            }
            *memory.offset(t) = Triangle {
                axis,
                lightmapindex: 0,
                size: [0; 2],
                offset: [0; 2],
                base: [0.0; 2],
                scale: 0.0,
                vertex: v,
                mins: [0, 1, 2].map(|k| min(v[0][k], min(v[1][k], v[2][k]))),
                maxs: [0, 1, 2].map(|k| max(v[0][k], max(v[1][k], v[2][k]))),
            };
        }
    }
    memory
}
