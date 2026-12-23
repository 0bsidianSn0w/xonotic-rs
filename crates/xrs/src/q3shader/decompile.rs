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

//! The text files of the modeldecompile command: Mod_Decompile_OBJ (and its .mtl) and Mod_Decompile_SMD.
//!
//! The C formats into a buffer that it only grows where it writes vertices, triangles, materials or bones. A model
//! with half a megabyte of surfaces without triangles overruns that check, and the text is cut there; here it
//! isn't.

use super::number::{push_float, push_int, push_int3};
use super::text;
use crate::skelbuild::from_pose7s;
use crate::sys::{model_t, msurface_t, Con_Printf};
use core::ffi::{c_char, c_int, c_void, CStr};
use std::collections::HashSet;

/// FS_WriteFile
pub type WriteFile = unsafe extern "C" fn(filename: *const c_char, data: *const c_void, len: i64) -> bool;
/// AnglesFromVectors
pub type AnglesFromVectors = unsafe extern "C" fn(angles: *mut f32, forward: *const f32, up: *const f32, flippitch: bool);

/// materials written at most
const MAXTEXTURES: usize = 256;

fn put(out: &mut Vec<u8>, parts: &[&[u8]]) {
    for p in parts {
        out.extend_from_slice(p);
    }
}
fn floats(out: &mut Vec<u8>, v: &[f32]) {
    for &v in v {
        out.push(b' ');
        push_float(out, v);
    }
}

/// `count` items at `p`, none if there are none (or no array)
unsafe fn slice<'a, T>(p: *const T, count: c_int) -> &'a [T] {
    if p.is_null() || count <= 0 {
        return &[];
    }
    core::slice::from_raw_parts(p, count as usize)
}

/// Vertex `i` of an array of N floats each; zeros if the model has no such array (the C would crash).
#[inline(always)]
unsafe fn vertex<const N: usize>(p: *const f32, i: usize) -> [f32; N] {
    if p.is_null() {
        [0.0; N]
    } else {
        *(p.add(i * N) as *const [f32; N])
    }
}

unsafe fn texture_name<'a>(s: &msurface_t, default: &'a [u8]) -> &'a [u8] {
    if s.texture.is_null() || (*s.texture).name[0] == 0 {
        default
    } else {
        let name: &'a [c_char; 64] = &*core::ptr::addr_of!((*s.texture).name);
        text(name)
    }
}

/// Mod_Decompile_OBJ. `orientation` is the cvar mod_obj_orientation: whether y and z change places.
///
/// # Safety
/// `model` is a loaded model, the names are NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_decompile_obj(model: *mut model_t, filename: *const c_char, mtlfilename: *const c_char, originalfilename: *const c_char, orientation: bool, writefile: WriteFile) {
    let model = &*model;
    let surfaces = slice(model.data_surfaces, model.num_surfaces);
    let original = CStr::from_ptr(originalfilename).to_bytes();
    let (mut vertices, mut faces) = (0 as c_int, 0 as c_int);
    let mut out = Vec::with_capacity(1 << 20);

    // the mtllib file
    put(&mut out, &[b"# mtllib for ", original, b" exported by darkplaces engine\n"]);
    let mut written: HashSet<&[u8]> = HashSet::new();
    for s in surfaces {
        vertices = vertices.wrapping_add(s.num_vertices);
        faces = faces.wrapping_add(s.num_triangles);
        let name = texture_name(s, b"default");
        if written.len() < MAXTEXTURES && written.insert(name) {
            let extension: &[u8] = if name.windows(4).any(|w| w == b".tga") { b"" } else { b".tga" };
            put(&mut out, &[b"newmtl ", name, b"\nNs 96.078431\nKa 0 0 0\nKd 0.64 0.64 0.64\nKs 0.5 0.5 0.5\nNi 1\nd 1\nillum 2\nmap_Kd ", name, extension, b"\n\n"]);
        }
    }
    writefile(mtlfilename, out.as_ptr() as *const c_void, out.len() as i64);

    // the obj file
    out.clear();
    put(&mut out, &[b"# model exported from ", original, b" by darkplaces engine\n# "]);
    push_int(&mut out, vertices);
    out.extend_from_slice(b" vertices, ");
    push_int(&mut out, faces);
    out.extend_from_slice(b" faces, ");
    push_int(&mut out, model.num_surfaces.max(0));
    put(&mut out, &[b" surfaces\nmtllib ", CStr::from_ptr(mtlfilename).to_bytes(), b"\n"]);
    let mesh = &model.surfmesh;
    for i in 0..mesh.num_vertices.max(0) as usize {
        let (mut v, mut n, t): ([f32; 3], [f32; 3], [f32; 2]) = (vertex(mesh.data_vertex3f, i), vertex(mesh.data_normal3f, i), vertex(mesh.data_texcoordtexture2f, i));
        if orientation {
            v.swap(1, 2);
            n.swap(1, 2);
        }
        out.push(b'v');
        floats(&mut out, &v);
        out.extend_from_slice(b"\nvn");
        floats(&mut out, &n);
        out.extend_from_slice(b"\nvt");
        floats(&mut out, &[t[0], 1.0 - t[1]]);
        out.push(b'\n');
    }
    for i in 0..model.brush.numsubmodels.max(1) {
        out.extend_from_slice(b"o ");
        push_int(&mut out, i);
        out.push(b'\n');
        let submodel = if model.brush.numsubmodels != 0 { &**model.brush.submodels.add(i as usize) } else { model };
        for j in submodel.submodelsurfaces_start..submodel.submodelsurfaces_end {
            let s = &*model.data_surfaces.offset(j as isize);
            put(&mut out, &[b"usemtl ", texture_name(s, b"default"), b"\n"]);
            for e in slice(mesh.data_element3i.offset(s.num_firsttriangle as isize * 3) as *const [c_int; 3], s.num_triangles) {
                let e = if orientation { *e } else { [e[0], e[2], e[1]] };
                out.push(b'f');
                for v in e {
                    let start = out.len() + 1;
                    out.push(b' ');
                    push_int(&mut out, v.wrapping_add(1));
                    let end = out.len();
                    // three times the same number
                    for _ in 0..2 {
                        out.push(b'/');
                        out.extend_from_within(start..end);
                    }
                }
                out.push(b'\n');
            }
        }
    }
    writefile(filename, out.as_ptr() as *const c_void, out.len() as i64);
    Con_Printf(
        c"Wrote %s (%i bytes, %i vertices, %i faces, %i surfaces with %i distinct textures)\n".as_ptr(),
        filename,
        out.len() as c_int,
        vertices,
        faces,
        model.num_surfaces.max(0),
        written.len() as c_int,
    );
}

/// Mod_Decompile_SMD. As in the C, the poses written are always the model's first `numposes`.
///
/// # Safety
/// `model` is a loaded skeletal model with at least `numposes` poses, `filename` is NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_mod_decompile_smd(model: *mut model_t, filename: *const c_char, numposes: c_int, writetriangles: bool, anglesfromvectors: AnglesFromVectors, writefile: WriteFile) {
    const DEG2RAD: f32 = core::f64::consts::PI as f32 / 180.0;
    let model = &*model;
    let bones = slice(model.data_bones, model.num_bones);
    let mut out = Vec::with_capacity(1 << 20);
    out.extend_from_slice(b"version 1\nnodes\n");
    for (i, b) in bones.iter().enumerate() {
        push_int3(&mut out, i as c_int);
        put(&mut out, &[b" \"", text(&b.name), b"\" "]);
        push_int3(&mut out, b.parent);
        out.push(b'\n');
    }
    out.extend_from_slice(b"end\nskeleton\n");
    let mut pose = model.data_poses7s as *const [i16; 7];
    for frame in 0..numposes.max(0) {
        out.extend_from_slice(b"time ");
        push_int(&mut out, frame);
        out.push(b'\n');
        for i in 0..bones.len() {
            // strangely the smd angles are for a transposed matrix, so we have to generate a transposed matrix, then
            // convert that...
            let m = from_pose7s(model.num_posescale, &*pose);
            pose = pose.add(1);
            let column = |c: usize| [m[0][c], m[1][c], m[2][c]];
            let mut angles = [0.0f32; 3];
            anglesfromvectors(angles.as_mut_ptr(), column(0).as_ptr(), column(2).as_ptr(), false);
            for a in &mut angles {
                if *a >= 180.0 {
                    *a -= 360.0;
                }
            }
            push_int3(&mut out, i as c_int);
            floats(&mut out, &column(3));
            floats(&mut out, &[angles[2] * DEG2RAD, angles[0] * DEG2RAD, angles[1] * DEG2RAD]);
            out.push(b'\n');
        }
    }
    out.extend_from_slice(b"end\n");
    let mut triangles: c_int = 0;
    if writetriangles {
        let mesh = &model.surfmesh;
        out.extend_from_slice(b"triangles\n");
        for s in slice(model.data_surfaces, model.num_surfaces) {
            let name = texture_name(s, b"default.bmp");
            for e in slice(mesh.data_element3i.offset(s.num_firsttriangle as isize * 3) as *const [c_int; 3], s.num_triangles) {
                triangles += 1;
                put(&mut out, &[name, b"\n"]);
                for &index in e.iter().rev() {
                    let index = index as usize;
                    let blend = *mesh.blends.add(index) as c_int;
                    let weights = if blend < model.num_bones { None } else { Some(&*mesh.data_blendweights.add((blend - model.num_bones) as usize)) };
                    push_int3(&mut out, weights.map_or(blend, |w| w.index[0] as c_int));
                    floats(&mut out, &vertex::<3>(mesh.data_vertex3f, index));
                    floats(&mut out, &vertex::<3>(mesh.data_normal3f, index));
                    let t: [f32; 2] = vertex(mesh.data_texcoordtexture2f, index);
                    floats(&mut out, &[t[0], 1.0 - t[1]]);
                    if let Some(w) = weights {
                        // up to the last influence that isn't 0; a single one isn't written
                        let n = w.influence.iter().rposition(|&f| f != 0).unwrap_or(0) + 1;
                        if n > 1 {
                            out.push(b' ');
                            push_int(&mut out, n as c_int);
                            for (&i, &f) in w.index.iter().zip(&w.influence).take(n) {
                                out.push(b' ');
                                push_int(&mut out, i as c_int);
                                floats(&mut out, &[f as f32 / 255.0]);
                            }
                        }
                    }
                    out.push(b'\n');
                }
            }
        }
        out.extend_from_slice(b"end\n");
    }
    writefile(filename, out.as_ptr() as *const c_void, out.len() as i64);
    Con_Printf(c"Wrote %s (%i bytes, %i nodes, %i frames, %i triangles)\n".as_ptr(), filename, out.len() as c_int, bones.len() as c_int, numposes.max(0), triangles);
}
