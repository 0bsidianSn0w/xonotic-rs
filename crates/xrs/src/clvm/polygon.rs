// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Polygons drawn by the program: R_BeginPolygon, R_PolygonVertex, R_EndPolygon. The vertices are kept until the end, as
//! which material it is depends on whether they have colors.

use super::vm::*;
use crate::mesh::{xrs_mesh_add_triangle, xrs_mesh_index_for_vertex};
use crate::meshbuild::normals::xrs_mod_buildnormals;
use core::ffi::{c_char, c_int};
use core::ptr::null_mut;

const MATERIALFLAG_ALPHA: c_int = 0x2;
const MATERIALFLAG_FULLBRIGHT: c_int = 0x20;
const MATERIALFLAG_WALL: c_int = 0x40;
const MATERIALFLAG_BLENDED: c_int = 0x1000;
const MATERIALFLAG_NOSHADOW: c_int = 0x4000;
const MATERIALFLAG_NOCULLFACE: c_int = 0x10000;
const MATERIALFLAG_ALPHAGEN_VERTEX: c_int = 0x8000000;
const MATERIALFLAG_VERTEXCOLOR: c_int = 0x20000000;

/// position, texture coordinates (the third is ignored), color, alpha
type Vertex = [f32; 10];

/// #306 void(string texturename, float flag[, float is2d]) R_BeginPolygon
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_polygonbegin(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_R_PolygonBegin", 2, 3);
    let mut name = vm.string(PARM0);
    let drawflags = vm.float_int(PARM1);
    // programs for old versions don't say if it's for the HUD: it is if the last thing done was to draw a pic or the
    // like, or the scene
    let draw2d = if vm.argc() >= 3 { vm.float(PARM2) != 0.0 } else { (*prog).polygonbegin_guess2d };
    (*prog).polygonbegin_model = if draw2d { (env().mesh_ui)() } else { (env().mesh_scene)() };
    if name.is_null() || *name == 0 {
        name = c"$whiteimage".as_ptr();
    }
    let to = &raw mut (*prog).polygonbegin_texname;
    (env().strlcpy)(to as *mut c_char, name, size_of_val(&*to), c"VM_CL_R_PolygonBegin".as_ptr(), line!());
    (*prog).polygonbegin_drawflags = drawflags;
    (*prog).polygonbegin_numvertices = 0;
}

/// #307 void(vector org, vector texcoords, vector rgb, float alpha) R_PolygonVertex
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_polygonvertex(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_R_PolygonVertex", 4);
    if (*prog).polygonbegin_model.is_null() {
        warning!(vm, c"VM_CL_R_PolygonVertex: VM_CL_R_PolygonBegin wasn't called\n");
        return;
    }
    let n = (*prog).polygonbegin_numvertices;
    if (*prog).polygonbegin_maxvertices <= n {
        let max = ((*prog).polygonbegin_maxvertices * 2).max(16);
        (*prog).polygonbegin_maxvertices = max;
        (*prog).polygonbegin_vertexdata = (env().realloc)((*prog).progs_mempool.cast(), (*prog).polygonbegin_vertexdata.cast(), max as usize * size_of::<Vertex>()).cast();
    }
    (*prog).polygonbegin_numvertices = n + 1;
    // the four parameters are next to each other
    *(*prog).polygonbegin_vertexdata.cast::<Vertex>().add(n as usize) = *(*prog).globals.fp.add(PARM0).cast::<Vertex>();
}

/// #308 void() R_EndPolygon
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_polygonend(prog: *mut Prog) {
    let vm = Vm(prog);
    let model = (*prog).polygonbegin_model;
    parms!(vm, "VM_CL_R_PolygonEnd", 0);
    if model.is_null() {
        warning!(vm, c"VM_CL_R_PolygonEnd: VM_CL_R_PolygonBegin wasn't called\n");
        return;
    }
    let n = (*prog).polygonbegin_numvertices as usize;
    let vertices = if n == 0 { &[] } else { core::slice::from_raw_parts((*prog).polygonbegin_vertexdata.cast::<Vertex>(), n) };
    let (mut hascolor, mut hasalpha) = (false, false);
    for v in vertices {
        hascolor |= (v[6] != 1.0) | (v[7] != 1.0) | (v[8] != 1.0);
        hasalpha |= v[9] != 1.0;
    }
    let mut flags = MATERIALFLAG_WALL | MATERIALFLAG_FULLBRIGHT;
    if on(env().nocullface) {
        flags |= MATERIALFLAG_NOCULLFACE;
    }
    if hascolor {
        flags |= MATERIALFLAG_VERTEXCOLOR;
    }
    if hasalpha {
        flags |= MATERIALFLAG_ALPHAGEN_VERTEX | MATERIALFLAG_ALPHA | MATERIALFLAG_BLENDED | MATERIALFLAG_NOSHADOW;
    }
    let surf = (env().mesh_surface)(model, (&raw const (*prog).polygonbegin_texname).cast(), (*prog).polygonbegin_drawflags, flags);
    // a fan
    let (mut first, mut previous) = (0, 0);
    for (i, v) in vertices.iter().enumerate() {
        let e = xrs_mesh_index_for_vertex(model, surf, v[0], v[1], v[2], 0.0, 0.0, 0.0, v[3], v[4], 0.0, 0.0, v[6], v[7], v[8], v[9]);
        if i >= 2 {
            xrs_mesh_add_triangle(model, surf, first, previous, e);
        } else if i == 0 {
            first = e;
        }
        previous = e;
    }
    // the vertices come without normals
    let (s, m) = (&*surf, &(*model).surfmesh);
    if s.num_vertices > 0 {
        let elements = m.data_element3i.wrapping_offset(3 * s.num_firsttriangle as isize);
        xrs_mod_buildnormals(s.num_firstvertex, s.num_vertices, s.num_triangles, m.data_vertex3f, elements, m.data_normal3f, true);
    }

    (*prog).polygonbegin_model = null_mut();
    (*prog).polygonbegin_texname[0] = 0;
    (*prog).polygonbegin_drawflags = 0;
    (*prog).polygonbegin_numvertices = 0;
}
