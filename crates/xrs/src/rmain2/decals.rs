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
//! The decals of entities: spreading new ones over the models they touch, fading old ones and drawing them. What is
//! done per triangle is in rsurf/decals.rs.

use super::env::{bound, count, int, stat, value, Env, FullView};
use super::program::xrs_program_generic;
use crate::material::env::{material as mf, RSurface};
use crate::matrix::Matrix4x4;
use crate::rsurf::decals::{xrs_decals_age, xrs_decals_splat_surfaces, xrs_decals_splat_triangles, xrs_decals_vertices, Splat, View};
use crate::svphys::math::{angle_vectors, dot, neg, normalize, overlap};
use crate::sys::{decalsystem_t, entity_render_t};
use crate::v4::prefetch;
use core::ffi::{c_int, c_uint};
use core::ptr::{addr_of, null};

/// `r_decalsystem_splatqueue_t`: a decal that waits until the frame is rendered
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Queued {
    pub origin: [f32; 3],
    pub normal: [f32; 3],
    pub color: [f32; 4],
    /// s1 t1 s2 t2
    pub tcrange: [f32; 4],
    /// half the edge of the cube it fills
    pub size: f32,
    pub sequence: c_uint,
}

const RENDER_NODEPTHTEST: c_int = 1048576;
const RENDER_ADDITIVE: c_int = 2097152;
const Q3SURFACEFLAG_NOMARKS: c_int = 32;
/// textures with one of these get no decals
const NO_DECALS: c_int = mf::BLENDED | mf::NODEPTHTEST | mf::SKY | mf::SHORTDEPTHRANGE | mf::WATERSHADER | mf::REFRACTION;
/// a decal that hits more triangles than this is left out
const MAX_TRIANGLES: usize = 256;

/// `AnglesFromVectors` without an up vector: pitch and yaw in degrees, 0 to 360
fn angles(forward: [f32; 3]) -> [f32; 3] {
    use core::f64::consts::PI;
    let [x, y, z] = forward;
    let [pitch, yaw] = if x == 0.0 && y == 0.0 {
        [if z > 0.0 { -PI * 0.5 } else { PI * 0.5 } as f32, 0.0]
    } else {
        [(-(z as f64).atan2(((x * x + y * y) as f64).sqrt())) as f32, (y as f64).atan2(x as f64) as f32]
    };
    let degrees = |a: f32| {
        let a = (a as f64 * (180.0 / PI)) as f32;
        if a < 0.0 { a + 360.0 } else { a }
    };
    [degrees(pitch), degrees(yaw), 0.0]
}

/// the box around a decal in the space of a model: its planes, normals pointing in, and the way from the model to the
/// box, where it reaches from -1 to 1
fn cube(origin: [f32; 3], normal: [f32; 3], size: f32) -> ([[f32; 4]; 6], Matrix4x4) {
    let angles = angles(normal);
    let axes = angle_vectors(angles);
    let plane = |n: [f32; 3]| [n[0], n[1], n[2], dot(n, origin) - size];
    let planes = [axes.forward, neg(axes.forward), axes.right, neg(axes.right), axes.up, neg(axes.up)].map(plane);
    (planes, Matrix4x4::from_quake_entity(origin, angles, size).invert_simple())
}

/// `R_DecalSystem_SplatEntity`
unsafe fn splat_entity(env: &Env, ent: *mut entity_render_t, decal: &Queued) {
    let decalsystem = addr_of!((*ent).decalsystem) as *mut decalsystem_t;
    let model = (*ent).model;
    if model.is_null() || (*ent).allowdecals == 0 || (*ent).alpha < 1.0 || (*ent).flags & (RENDER_ADDITIVE | RENDER_NODEPTHTEST) != 0 {
        (env.resetdecals)(decalsystem);
        return;
    }
    if (*model).brush.data_leafs.is_null() && int(env.cl_decals_models) == 0 {
        if !(*decalsystem).model.is_null() {
            (env.resetdecals)(decalsystem);
        }
        return;
    }
    if (*decalsystem).model != model {
        (env.resetdecals)(decalsystem);
    }
    (*decalsystem).model = model;

    // also makes the vertices of animated models
    (env.activate)(ent, true, false, false);
    let rs = (*env.material).rsurface as *const RSurface;
    let inverse = addr_of!((*rs).s.inversematrix).read();
    let origin = inverse.transform(&decal.origin);
    let size = decal.size * (*rs).s.inversematrixscale;
    let (mins, maxs) = (origin.map(|v| v - size), origin.map(|v| v + size));

    // the triangles it can touch, if the model has a tree of them
    let animated = (*model).surfmesh.isanimated;
    let bih = if animated {
        null()
    } else if (*model).render_bih.numleafs != 0 {
        addr_of!((*model).render_bih)
    } else if (*model).collision_bih.numleafs != 0 {
        addr_of!((*model).collision_bih)
    } else {
        null()
    };
    let mut triangles = [[0 as c_int; MAX_TRIANGLES]; 2];
    let [indices, surfaces] = &mut triangles;
    let mut n = -1;
    if !bih.is_null() {
        n = (env.trianglesforbox)(bih, MAX_TRIANGLES as c_int, indices.as_mut_ptr(), surfaces.as_mut_ptr(), mins.as_ptr(), maxs.as_ptr());
        if n == 0 || n > MAX_TRIANGLES as c_int {
            return;
        }
    }

    let m = &inverse.m;
    let v = &decal.normal;
    let normal = [0, 1, 2].map(|i| v[0] * m[i][0] + v[1] * m[i][1] + v[2] * m[i][2]);
    let (planes, projection) = cube(origin, normalize(normal), size);
    let splat = Splat {
        expand: env.expanddecals,
        planes,
        projection,
        color: decal.color,
        tcrange: decal.tcrange,
        bias: value(env.cl_decals_bias),
        intensity: value(env.cl_decals_newsystem_intensitymultiplier),
        decalsequence: decal.sequence,
        skipmaterialflags: NO_DECALS,
        skipsurfaceflags: Q3SURFACEFLAG_NOMARKS,
        dynamic: animated,
    };
    let all = (*model).data_surfaces;
    if n > 0 {
        xrs_decals_splat_triangles(decalsystem, addr_of!((*rs).s), &splat, all, n, indices.as_ptr(), surfaces.as_ptr());
    } else {
        xrs_decals_splat_surfaces(decalsystem, addr_of!((*rs).s), &splat, all, (*model).submodelsurfaces_start, (*model).submodelsurfaces_end, mins.as_ptr(), maxs.as_ptr());
    }
}

/// `R_DecalSystem_ApplySplatEntitiesQueue`: all decals that wait, each on the world and the entities it touches
///
/// # Safety
/// `env` as the engine sets it up, this goes for all functions here.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_decals_splat(env: *const Env) {
    /// entities to load ahead
    const AHEAD: usize = 4;
    let env = &*env;
    for i in 0..(*env.numqueueddecals).max(0) as usize {
        let decal = &*env.decalqueue.add(i);
        splat_entity(env, *(*env.material).worldentity, decal);
        let (mins, maxs) = (decal.origin.map(|v| v - decal.size), decal.origin.map(|v| v + decal.size));
        let (entities, n) = (*env.entities, (*env.numentities).max(0) as usize);
        for e in 0..n {
            if e + AHEAD < n {
                prefetch(addr_of!((**entities.add(e + AHEAD)).mins));
            }
            let ent = *entities.add(e);
            if overlap((*ent).mins, (*ent).maxs, mins, maxs) {
                splat_entity(env, ent, decal);
            }
        }
    }
    *env.numqueueddecals = 0;
}

/// Whether the entity has decals to show; removes them if it can't have any now.
unsafe fn has_decals(env: &Env, ent: *mut entity_render_t) -> bool {
    let decalsystem = addr_of!((*ent).decalsystem) as *mut decalsystem_t;
    if (*decalsystem).numdecals == 0 || int(env.r_showsurfaces) != 0 {
        return false;
    }
    if (*ent).model != (*decalsystem).model || (*ent).alpha < 1.0 || (*ent).flags & RENDER_ADDITIVE != 0 {
        (env.resetdecals)(decalsystem);
        return false;
    }
    true
}

/// `R_DrawModelDecals_FadeEntity`: ages the decals and removes the old ones
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_decals_fade(env: *const Env, ent: *mut entity_render_t) {
    let env = &*env;
    if !has_decals(env, ent) {
        return;
    }
    let decalsystem = addr_of!((*ent).decalsystem) as *mut decalsystem_t;
    let next = *env.decalsequence;
    let oldest = next.wrapping_sub(bound(1, int(env.cl_decals_max) as c_uint, next));
    let lifetime = value(env.cl_decals_time) + value(env.cl_decals_fadetime);
    let last = (*decalsystem).lastupdatetime;
    let frametime = if last != 0.0 { (*env.scenetime - last) as f32 } else { 0.0 };
    (*decalsystem).lastupdatetime = *env.scenetime;
    xrs_decals_age(decalsystem, frametime, oldest, lifetime);
    if (*decalsystem).numdecals <= 0 {
        (env.resetdecals)(decalsystem);
    }
}

/// `R_DrawModelDecals_Entity`: draws the decals of an entity in one go (all are parts of one texture)
///
/// # Safety
/// As above.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_decals_draw(env: *const Env, ent: *mut entity_render_t) {
    let env = &*env;
    if !has_decals(env, ent) {
        return;
    }
    let decalsystem = addr_of!((*ent).decalsystem) as *mut decalsystem_t;
    let material = &*env.material;
    (env.activate)(ent, false, false, false);
    (*decalsystem).lastupdatetime = *env.scenetime;

    let fadetime = value(env.cl_decals_fadetime);
    let view = View {
        surfacevisible: if ent == *material.worldentity { (*env.viewcache).world_surfacevisible } else { null() },
        origin: (*(env.view as *const FullView)).view.origin,
        time: value(env.cl_decals_time),
        // C's max
        faderate: 1.0 / if 0.001 > fadetime { 0.001 } else { fadetime },
        fog: *material.fogenabled,
    };
    let rs = material.rsurface;
    let n = xrs_decals_vertices(decalsystem, addr_of!((*rs).s), material.rsurf_env, &view);
    if n <= 0 {
        return;
    }
    count(env, stat::DRAWNDECALS, n);
    let ds = &*decalsystem;
    (env.decalentity)(ent, ds.numdecals, n);
    (env.arrays_generic)(n * 3, ds.vertex3f, ds.color4f, ds.texcoord2f);
    (material.depthmask)(0);
    (material.depthrange)(0.0, 1.0);
    (material.polygonoffset_set)((*rs).s.basepolygonfactor + value(env.r_polygonoffset_decals_factor), (*rs).s.basepolygonoffset + value(env.r_polygonoffset_decals_offset));
    (material.depthtest)(1);
    (material.cullface)(0);
    // GL_ZERO, GL_ONE_MINUS_SRC_COLOR
    (material.blendfunc)(0, 0x301);
    xrs_program_generic(env.program, (**env.decalskinframe).base, false, false, false);
    (env.drawelements)(0, n * 3, 0, n, ds.element3i, null(), 0, ds.element3s, null(), 0);
}
