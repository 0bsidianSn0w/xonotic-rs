// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The surfaces of an edict's model (DP_QC_GETSURFACE): points, normals, triangles, the point nearest to another. For
//! edicts of the server or client; other programs have no models.

use super::vm::*;
use crate::matrix::Matrix4x4;
use crate::sys::{frameblend_t, model_t, msurface_t, prvm_edict_t, skeleton_t};
use crate::v4::{self, V4};
use core::ffi::c_int;
use core::ptr::{null, null_mut};

/// struct animatemodel_cache of prvm_cmds.c: the vertices of the model asked about last, if they had to be animated
#[repr(C)]
struct Cache {
    model: *const model_t,
    frameblend: [frameblend_t; 8],
    skeleton_p: *const skeleton_t,
    skeleton: skeleton_t,
    /// what to read: vertices, s and t vectors, normals. Those of the model, or the buffers
    data: [*mut f32; 4],
    max_vertices: c_int,
    /// (padding in the C) how many vertices `data` has if it is that of a model
    model_vertices: c_int,
    buffers: [*mut f32; 4],
}
const POSITION: usize = 0;
const SVECTOR: usize = 1;
const TVECTOR: usize = 2;
const NORMAL: usize = 3;

/// (padding between a frame's number and its part there is none, so equal bytes are equal values)
#[inline(always)]
fn same_blend(a: &[frameblend_t; 8], b: &[frameblend_t; 8]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.subframe == b.subframe && a.lerp.to_bits() == b.lerp.to_bits())
}

/// animatemodel: where the vertices of an edict's model are, as it is animated now
#[inline(always)]
unsafe fn animate(vm: Vm, model: *mut model_t, ed: *mut prvm_edict_t) -> [*mut f32; 4] {
    let slot = &raw mut (*vm.0).animatemodel_cache;
    if (*slot).is_null() {
        *slot = alloc(vm, size_of::<Cache>()).cast();
    }
    let cache = &mut *(*slot).cast::<Cache>();
    let mesh = &(*model).surfmesh;
    if !mesh.isanimated || (*model).AnimateVertices.is_none() {
        cache.data = [mesh.data_vertex3f, mesh.data_svector3f, mesh.data_tvector3f, mesh.data_normal3f];
        cache.model_vertices = mesh.num_vertices;
        return cache.data;
    }
    animated(vm, cache, model, ed)
}

/// the skeleton that the game has given an edict, if it has as many bones as the edict's model when it was last animated
#[inline(always)]
unsafe fn custom_skeleton(vm: Vm, ed: *mut prvm_edict_t) -> *mut skeleton_t {
    let index = float_to_int(*field!(vm, ed, skeletonindex)).wrapping_sub(1);
    if !(0..MAX_EDICTS as c_int).contains(&index) {
        return null_mut();
    }
    let skeleton = (*vm.0).skeletons[index as usize];
    let own = (*(*ed).priv_.server).skeleton.model;
    // (the C needs the edict to have been animated before)
    if !skeleton.is_null() && (own.is_null() || (*(*skeleton).model).num_bones != (*own).num_bones) {
        return null_mut();
    }
    skeleton
}

/// The C animates the model a second time before it looks at a triangle. That changes something only if the first time
/// has given the edict its bones: then the vertices are the same, but known as those of the custom skeleton, and used
/// again even if the game moves its bones. (And developer_extra has its messages again.)
#[inline(always)]
unsafe fn animate_again(vm: Vm, model: *mut model_t, ed: *mut prvm_edict_t) {
    if (*model).surfmesh.isanimated && (*model).AnimateVertices.is_some() {
        let cache = (*vm.0).animatemodel_cache.cast::<Cache>();
        let skeleton = custom_skeleton(vm, ed);
        if (*cache).skeleton_p != skeleton as *const _ || on(env().developer_extra) {
            animated(vm, &mut *cache, model, ed);
        }
    }
}

#[inline(never)]
unsafe fn animated(vm: Vm, cache: &mut Cache, model: *mut model_t, ed: *mut prvm_edict_t) -> [*mut f32; 4] {
    let p = (*ed).priv_.server;
    let groups = (&raw mut (*p).framegroupblend).cast();
    let blend = &raw mut (*p).frameblend;
    (*p).framegroupblend = framegroupblend(vm, ed);
    // (the time of the server's program, if there is one with that global)
    (env().frameblend)(blend.cast(), groups, model, *global!(vm, time) as f64);
    let skeleton = custom_skeleton(vm, ed);
    let vertices = (*model).surfmesh.num_vertices;
    let same = cache.model == model as *const _
        && same_blend(&cache.frameblend, &*blend)
        && cache.skeleton_p == skeleton as *const _
        && (skeleton.is_null() || (cache.skeleton.model == (*skeleton).model && cache.skeleton.relativetransforms == (*skeleton).relativetransforms));
    if same {
        // If there was a model in between that isn't animated, the C answers with that one's vertices, and so does this.
        // But not where they end.
        if cache.model_vertices < vertices {
            cache.data = cache.buffers;
        }
        return cache.data;
    }
    if vertices > cache.max_vertices {
        cache.max_vertices = vertices * 2;
        for b in &mut cache.buffers {
            if !b.is_null() {
                free(*b);
            }
            *b = alloc(vm, cache.max_vertices as usize * 12).cast();
        }
    }
    cache.data = cache.buffers;
    cache.model_vertices = c_int::MAX;
    (env().update_skeleton)(vm.0, ed, model, blend.cast());
    if let Some(f) = (*model).AnimateVertices {
        let d = cache.data;
        f(model, blend.cast(), &raw const (*p).skeleton, d[POSITION], d[NORMAL], d[SVECTOR], d[TVECTOR]);
    }
    cache.model = model;
    cache.frameblend = *blend;
    cache.skeleton_p = skeleton;
    if !skeleton.is_null() {
        cache.skeleton = *skeleton;
    }
    cache.data
}

/// getmodel
#[inline(always)]
unsafe fn model_of(vm: Vm, ed: *mut prvm_edict_t) -> *mut model_t {
    if vm.0 == env().server {
        crate::svvm::model_of(vm, ed)
    } else if vm.0 == env().client {
        (env().client_model)(ed)
    } else {
        null_mut()
    }
}

/// getmatrix: from the model to the world. (Only for programs that have models.)
#[inline(always)]
unsafe fn matrix_of(vm: Vm, ed: *mut prvm_edict_t) -> Matrix4x4 {
    if vm.0 == env().server {
        return crate::svvm::entity_matrix(vm, ed, false);
    }
    let mut m = Matrix4x4::IDENTITY;
    (env().client_matrix)(vm.0, ed, &mut m, false);
    m
}

/// Matrix4x4_Transform3x3
#[inline(always)]
fn turn(m: &Matrix4x4, v: Vec3) -> Vec3 {
    let m = &m.m;
    core::array::from_fn(|i| v[0] * m[i][0] + v[1] * m[i][1] + v[2] * m[i][2])
}

/// The edict, model and surface that the first two parameters name. None if there isn't one.
#[inline(always)]
unsafe fn surface(vm: Vm) -> Option<(*mut prvm_edict_t, *mut model_t, *const msurface_t)> {
    let ed = edict!(vm, vm.int(PARM0));
    let model = model_of(vm, ed);
    if model.is_null() {
        return None;
    }
    let num = vm.float_int(PARM1);
    let start = (*model).submodelsurfaces_start;
    if num < 0 || num >= (*model).submodelsurfaces_end - start {
        return None;
    }
    Some((ed, model, (*model).data_surfaces.add((num + start) as usize)))
}

/// a vertex of `n` floats, or null if the model doesn't have them
#[inline(always)]
unsafe fn vertex(data: *const f32, index: c_int, n: usize) -> *const f32 {
    if data.is_null() {
        null()
    } else {
        data.add(index as usize * n)
    }
}

/// #435 vector(entity e, float s, float n) getsurfacepoint
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_getsurfacepoint(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_getsurfacepoint", 3);
    vm.return_vector([0.0; 3]);
    let Some((ed, model, s)) = surface(vm) else { return };
    let point = vm.float_int(PARM2);
    if point < 0 || point >= (*s).num_vertices {
        return;
    }
    let v = vertex(animate(vm, model, ed)[POSITION], (*s).num_firstvertex + point, 3);
    if !v.is_null() {
        vm.return_vector(matrix_of(vm, ed).transform(&get3(v)));
    }
}

/// #486 vector(entity e, float s, float n, float a) getsurfacepointattribute: 0 position, 1 to 3 the s, t and r axis,
/// 4 texture coordinates, 5 lightmap coordinates, 6 colour
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_getsurfacepointattribute(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_getsurfacepointattribute", 4);
    vm.return_vector([0.0; 3]);
    let Some((ed, model, s)) = surface(vm) else { return };
    let point = vm.float_int(PARM2);
    if point < 0 || point >= (*s).num_vertices {
        return;
    }
    let what = vm.float_int(PARM3);
    let point = (*s).num_firstvertex + point;
    let data = animate(vm, model, ed);
    let mesh = &(*model).surfmesh;
    // (the C crashes for what a model doesn't have)
    let get = |data, n| {
        let v = vertex(data, point, n);
        (!v.is_null()).then_some(v)
    };
    let v = match what {
        0 => get(data[POSITION], 3).map(|v| matrix_of(vm, ed).transform(&get3(v))),
        1 => get(data[SVECTOR], 3).map(|v| turn(&matrix_of(vm, ed), get3(v))),
        2 => get(data[TVECTOR], 3).map(|v| turn(&matrix_of(vm, ed), get3(v))),
        3 => get(data[NORMAL], 3).map(|v| turn(&matrix_of(vm, ed), get3(v))),
        4 => get(mesh.data_texcoordtexture2f, 2).map(|v| [*v, *v.add(1), 0.0]),
        5 => get(mesh.data_texcoordlightmap2f, 2).map(|v| [*v, *v.add(1), 0.0]),
        6 => get(mesh.data_lightmapcolor4f, 4).map(|v| get3(v)),
        _ => None,
    };
    if let Some(v) = v {
        vm.return_vector(v);
    }
}

#[inline(always)]
fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
#[inline(always)]
fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
/// VectorNormalize: the root and the division are done in double
#[inline(always)]
fn normalize(v: Vec3) -> Vec3 {
    let mut scale = dot(v, v);
    // (true for NaN, too)
    if scale != 0.0 {
        scale = (1.0 / (scale as f64).sqrt()) as f32;
    }
    v.map(|x| x * scale)
}
/// TriangleNormal
#[inline(always)]
fn triangle_normal(a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    let (a, c) = (sub(a, b), sub(c, b));
    [a[1] * c[2] - a[2] * c[1], a[2] * c[0] - a[0] * c[2], a[0] * c[1] - a[1] * c[0]]
}

/// #436 vector(entity e, float s) getsurfacenormal: of the first three points
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_getsurfacenormal(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_getsurfacenormal", 2);
    vm.return_vector([0.0; 3]);
    let Some((ed, model, s)) = surface(vm) else { return };
    let v = vertex(animate(vm, model, ed)[POSITION], (*s).num_firstvertex, 3);
    // (the C reads three even if the model doesn't have so many)
    if v.is_null() || (*s).num_firstvertex + 3 > (*model).surfmesh.num_vertices {
        return;
    }
    let n = triangle_normal(get3(v), get3(v.add(3)), get3(v.add(6)));
    let [x, y, z, _] = matrix_of(vm, ed).transform_positive_plane(n[0], n[1], n[2], 0.0);
    vm.return_vector(normalize([x, y, z]));
}

/// clippointtosurface: the point of a surface's triangles that is nearest to `p`, roughly
#[inline(always)]
unsafe fn clip_to_surface(model: *const model_t, s: &msurface_t, vertices: *const f32, p: Vec3) -> Vec3 {
    if vertices.is_null() {
        return p;
    }
    let p = V4::new([p[0], p[1], p[2], 0.0]);
    let mut best = 1000000000.0f32;
    let mut out = p;
    let elements = (*model).surfmesh.data_element3i.wrapping_offset(3 * s.num_firsttriangle as isize).cast::<[c_int; 3]>();
    for i in 0..s.num_triangles.max(0) as usize {
        let [a, b, c] = *elements.add(i);
        let [a, b, c] = [a, b, c].map(|e| V4::load3(vertices.offset(e as isize * 3)));
        // onto its plane
        let ba = a - b;
        let mut normal = ba.cross(c - b);
        let length2 = normal.dot(normal);
        normal = if length2 != 0.0 { v4::normalize(normal) } else { normal.scale(length2) };
        let mut at = p + normal.scale(a.dot(normal) - p.dot(normal));
        // then inside of each edge. (A triangle without area has no normal and moves nothing: no need for the roots)
        if length2 != 0.0 {
            let sides = [(c - a).cross(normal), ba.cross(normal), (b - c).cross(normal)];
            let (ca, ab) = v4::ilength2(sides[0].dot(sides[0]), sides[1].dot(sides[1]));
            for (from, side) in [(c, sides[0].scale(ca)), (a, sides[1].scale(ab)), (b, v4::normalize(sides[2]))] {
                let distance = from.dot(side) - at.dot(side);
                if distance < 0.0 {
                    at = at + side.scale(distance);
                }
            }
        }
        let d = at - p;
        let distance = d.dot(d);
        if best > distance {
            best = distance;
            out = at;
        }
    }
    out.xyz()
}

/// applytransform_inverted: only turns the point, it doesn't move it. Of Matrix4x4_Invert_Full just what that needs.
#[inline(always)]
unsafe fn into_model(vm: Vm, ed: *mut prvm_edict_t, v: Vec3) -> Vec3 {
    let m = matrix_of(vm, ed).m.map(V4::new);
    // the adjoint's column from three rows, of which these are the parts to combine
    let parts = m.map(|r| (r.shuffle::<0b11_00_00_01>(), r.shuffle::<0b11_01_10_10>(), r.shuffle::<0b11_11_11_11>()));
    let column = |[p, q, r]: [usize; 3], signs: V4| {
        let (p, q, r) = (parts[p], parts[q], parts[r]);
        (p.0 * (q.1 * r.2 - q.2 * r.1) - q.0 * (p.1 * r.2 - p.2 * r.1) + r.0 * (p.1 * q.2 - p.2 * q.1)).neg_where_negative(signs)
    };
    let (even, odd) = (V4::new([1.0, -1.0, 1.0, 1.0]), V4::new([-1.0, 1.0, -1.0, 1.0]));
    let mut o = [column([1, 2, 3], even), column([0, 2, 3], odd), column([0, 1, 3], even)];
    let last = column([0, 1, 2], odd);
    let det = m[0].x() * o[0].x() + m[1].x() * o[1].x() + m[2].x() * o[2].x() + m[3].x() * last.x();
    if det != 0.0 {
        o = o.map(|c| c.scale(1.0 / det));
    }
    (o[0].scale(v[0]) + o[1].scale(v[1]) + o[2].scale(v[2])).xyz()
}

/// #438 float(entity e, vector p) getsurfacenearpoint
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_getsurfacenearpoint(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_getsurfacenearpoint", 2);
    vm.return_float(-1.0);
    let ed = edict!(vm, vm.int(PARM0));
    let point = vm.vector(PARM1);
    if (*ed).free {
        return;
    }
    let model = model_of(vm, ed);
    if model.is_null() || (*model).num_surfaces == 0 {
        return;
    }
    let vertices = animate(vm, model, ed)[POSITION];
    let p = into_model(vm, ed, point);
    let mut best = -1;
    let mut best_distance = 1000000000.0f32;
    let start = (*model).submodelsurfaces_start;
    for num in start..(*model).submodelsurfaces_end {
        let s = &*(*model).data_surfaces.add(num as usize);
        // is the nearest point of its box nearer than the best?
        let d: Vec3 = core::array::from_fn(|i| {
            let (min, max) = (s.mins[i], s.maxs[i]);
            (if p[i] >= min { if p[i] < max { p[i] } else { max } } else { min }) - p[i]
        });
        let mut distance = dot(d, d);
        if distance < best_distance {
            animate_again(vm, model, ed);
            let d = sub(clip_to_surface(model, s, vertices, p), p);
            distance += dot(d, d);
            if distance < best_distance {
                best = num - start;
                best_distance = distance;
            }
        }
    }
    vm.return_float(best as f32);
}

/// #439 vector(entity e, float s, vector p) getsurfaceclippedpoint
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_getsurfaceclippedpoint(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_getsurfaceclippedpoint", 3);
    vm.return_vector([0.0; 3]);
    let Some((ed, model, s)) = surface(vm) else { return };
    let vertices = animate(vm, model, ed)[POSITION];
    let p = into_model(vm, ed, vm.vector(PARM2));
    animate_again(vm, model, ed);
    let out = clip_to_surface(model, &*s, vertices, p);
    let origin = get3(field!(vm, ed, origin));
    vm.return_vector([out[0] + origin[0], out[1] + origin[1], out[2] + origin[2]]);
}

/// #629 vector(entity e, float s, float n) getsurfacetriangle: the numbers of its points
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_getsurfacetriangle(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_getsurfacetriangle", 3);
    vm.return_vector([0.0; 3]);
    let Some((_, model, s)) = surface(vm) else { return };
    let num = vm.float_int(PARM2);
    if num < 0 || num >= (*s).num_triangles {
        return;
    }
    let e = *(*model).surfmesh.data_element3i.offset(3 * ((*s).num_firsttriangle + num) as isize).cast::<[c_int; 3]>();
    let first = (*s).num_firstvertex as f32;
    vm.return_vector(e.map(|e| e as f32 + first * -1.0));
}
