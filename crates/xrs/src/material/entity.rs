// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_rmain.c and engine/matrixlib.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What is about to be drawn: `RSurf_ActiveModelEntity`, `RSurf_ActiveCustomEntity`, and the cache of animated
//! vertices or bones of an entity.

use super::env::{render, stat, Env, RSurface, PROTOCOL_QUAKEWORLD};
use crate::matrix::Matrix4x4;
use crate::rsurf::state::{Arrays, Buf};
use crate::sys::{entity_render_t, frameblend_t, matrix4x4_t, model_t, msurface_t, surfmesh_t};
use core::cell::UnsafeCell;
use core::ffi::{c_int, c_void};
use core::mem::{size_of, zeroed, MaybeUninit};
use core::ptr::{addr_of, addr_of_mut, null, null_mut};

const NONE: Buf<f32> = Buf { data: null_mut(), buffer: null(), offset: 0 };

fn unbuffered<T>(data: *const T) -> Buf<T> {
    Buf { data: data as *mut T, buffer: null(), offset: 0 }
}

/// `Matrix4x4_ScaleFromMatrix`, the length of the first row. The C takes the root in double and rounds it to float,
/// which always gives the same as a float root.
#[inline(always)]
fn row_length(m: &[[f32; 4]; 4]) -> f32 {
    (m[0][0] * m[0][0] + m[0][1] * m[0][1] + m[0][2] * m[0][2]).sqrt()
}

/// `Matrix4x4_TransformStandardPlane`, for a normal and distance (the wrong way around: see the sign of the distance)
fn transform_standard_plane(m: &Matrix4x4, p: &[f32; 4]) -> [f32; 4] {
    let m = &m.m;
    let scale = row_length(m);
    let iscale = 1.0 / scale;
    let turned = |r: &[f32; 4]| (p[0] * r[0] + p[1] * r[1] + p[2] * r[2]) * iscale;
    let o = [turned(&m[0]), turned(&m[1]), turned(&m[2])];
    [o[0], o[1], o[2], p[3] * scale - (o[0] * m[0][3] + o[1] * m[1][3] + o[2] * m[2][3])]
}

unsafe fn alloc3f(env: &Env, vertices: c_int) -> *mut f32 {
    (env.framedata_alloc)(vertices as usize * size_of::<[f32; 3]>()) as *mut f32
}

/// adds to a group of four statistics: count, surfaces, vertices, triangles
unsafe fn count(env: &Env, group: usize, surfaces: c_int, vertices: c_int, triangles: c_int) {
    let stats = &mut *(env.stats.add(group) as *mut [c_int; 4]);
    for (s, n) in stats.iter_mut().zip([1, surfaces, vertices, triangles]) {
        *s = s.wrapping_add(n);
    }
}

/// count, vertices and largest number of vertices (or bones) of the cache
unsafe fn count_cached(env: &Env, group: usize, vertices: c_int) {
    let stats = &mut *(env.stats.add(group) as *mut [c_int; 3]);
    stats[0] = stats[0].wrapping_add(1);
    stats[1] = stats[1].wrapping_add(vertices);
    stats[2] = stats[2].max(vertices);
}

/// where the entity is, and the view and the fog as seen from it (not `fogplaneviewdist`)
unsafe fn place(env: &Env, rs: *mut RSurface, matrix: *const matrix4x4_t, inversematrix: *const matrix4x4_t) {
    let s = addr_of_mut!((*rs).s);
    (*s).matrix = *(matrix as *const Matrix4x4);
    (*s).inversematrix = *(inversematrix as *const Matrix4x4);
    let m = &(*s).matrix.m;
    let scale = row_length(m);
    (*s).matrixscale = scale;
    (*s).inversematrixscale = 1.0 / scale;
    (env.entitymatrix)(addr_of!((*s).matrix));
    let fog = env.fog;
    (*s).localvieworigin = (*s).inversematrix.transform(&*env.view_origin);
    (*s).fogplane = transform_standard_plane(&(*s).inversematrix, &(*fog).plane);
    (*s).fograngerecip = (*fog).rangerecip * scale;
    (*s).fogheightfade = (*fog).heightfade * scale;
    (*s).fogmasktabledistmultiplier = 1024.0 * (*s).fograngerecip;
}

/// There is no batch yet. (The C leaves the batch's bones alone, and so does this.)
unsafe fn no_batch(rs: *mut RSurface) {
    let s = &mut (*rs).s;
    s.batchgeneratedvertex = false;
    s.batchfirstvertex = 0;
    s.batchnumvertices = 0;
    s.batchfirsttriangle = 0;
    s.batchnumtriangles = 0;
    // Arrays::EMPTY is all 0. This happens for every entity, and the compiler doesn't see through black_box and so
    // makes it a few moves, not a call to memset.
    let bones = s.batch.skeletalnumtransforms;
    let zero = core::hint::black_box(0usize);
    let words = addr_of_mut!(s.batch) as *mut usize;
    for i in 0..size_of::<Arrays>() / size_of::<usize>() {
        words.add(i).write(zero);
    }
    s.batch.skeletalnumtransforms = bones;
}

/// the arrays of the model that don't animate
#[inline(always)]
unsafe fn static_arrays(to: *mut Arrays, mesh: &surfmesh_t) {
    macro_rules! copy {
        ($($field:ident: $data:ident, $buffer:ident, $offset:ident;)*) => {
            $((*to).$field = Buf { data: mesh.$data, buffer: mesh.$buffer, offset: mesh.$offset };)*
        };
    }
    copy! {
        lightmapcolor4f: data_lightmapcolor4f, data_lightmapcolor4f_vertexbuffer, data_lightmapcolor4f_bufferoffset;
        texcoordtexture2f: data_texcoordtexture2f, data_texcoordtexture2f_vertexbuffer, data_texcoordtexture2f_bufferoffset;
        texcoordlightmap2f: data_texcoordlightmap2f, data_texcoordlightmap2f_vertexbuffer, data_texcoordlightmap2f_bufferoffset;
        skeletalindex4ub: data_skeletalindex4ub, data_skeletalindex4ub_vertexbuffer, data_skeletalindex4ub_bufferoffset;
        skeletalweight4ub: data_skeletalweight4ub, data_skeletalweight4ub_vertexbuffer, data_skeletalweight4ub_bufferoffset;
        element3i: data_element3i, data_element3i_indexbuffer, data_element3i_bufferoffset;
    }
    (*to).element3s_data = mesh.data_element3s;
    (*to).element3s_buffer = mesh.data_element3s_indexbuffer;
    (*to).element3s_offset = mesh.data_element3s_bufferoffset;
}

/// the vertices, S and T vectors and normals of an entity that is animated on the CPU
unsafe fn animated_arrays(env: &Env, rs: *mut RSurface, ent: &entity_render_t, model: &model_t, wantnormals: bool, wanttangents: bool) -> [Buf<f32>; 4] {
    let mesh = &model.surfmesh;
    if !ent.animcache_vertex3f.is_null() {
        count(env, stat::ENTITYCACHE, model.num_surfaces, mesh.num_vertices, mesh.num_triangles);
        let when = |want: bool, data, buffer, offset| if want { Buf { data, buffer, offset } } else { NONE };
        return [
            Buf { data: ent.animcache_vertex3f, buffer: ent.animcache_vertex3f_vertexbuffer, offset: ent.animcache_vertex3f_bufferoffset },
            when(wanttangents, ent.animcache_svector3f, ent.animcache_svector3f_vertexbuffer, ent.animcache_svector3f_bufferoffset),
            when(wanttangents, ent.animcache_tvector3f, ent.animcache_tvector3f_vertexbuffer, ent.animcache_tvector3f_bufferoffset),
            when(wantnormals, ent.animcache_normal3f, ent.animcache_normal3f_vertexbuffer, ent.animcache_normal3f_bufferoffset),
        ];
    }
    count(env, stat::ENTITYANIMATE, model.num_surfaces, mesh.num_vertices, mesh.num_triangles);
    let alloc = |want: bool| if want { alloc3f(env, mesh.num_vertices) } else { null_mut() };
    let vertex3f = alloc(true);
    let svector3f = alloc(wanttangents);
    let tvector3f = alloc(wanttangents);
    let normal3f = alloc(wantnormals || wanttangents);
    if let Some(animate) = model.AnimateVertices {
        let s = addr_of!((*rs).s);
        animate(model, addr_of!((*s).frameblend) as *const frameblend_t, (*s).skeleton as *const _, vertex3f, normal3f, svector3f, tvector3f);
    }
    [vertex3f, svector3f, tvector3f, normal3f].map(|p| unbuffered(p))
}

/// `RSurf_ActiveModelEntity`
///
/// # Safety
/// `env` as the engine sets it up, `ent` has a model.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_activate_model(env: *const Env, ent: *const entity_render_t, wantnormals: bool, wanttangents: bool, prepass: bool) {
    let env = &*env;
    let rs = env.rsurface;
    let s = addr_of_mut!((*rs).s);
    (*rs).entity = ent as *mut entity_render_t;
    let ent = &*ent;
    let model = &*ent.model;
    (*s).skeleton = ent.skeleton as *mut c_void;
    (*s).userwavefunc_param = ent.userwavefunc_param;
    (*s).ent_skinnum = ent.skinnum;
    (*s).ent_qwskin = if *env.protocol == PROTOCOL_QUAKEWORLD { (env.qwskin_index)(ent) } else { -1 };
    (*s).ent_flags = ent.flags;
    if *env.r_fullbright_directed != 0 && (*env.r_fullbright != 0 || !model.lit) {
        (*s).ent_flags |= render::LIGHT | render::DYNAMICMODELLIGHT;
    }
    (*s).shadertime = *env.time - ent.shadertime;
    place(env, rs, &ent.matrix, &ent.inversematrix);
    (*s).fogplaneviewdist = (*env.fog).planeviewdist * (*s).inversematrixscale;
    (*s).frameblend = ent.frameblend;
    (*s).ent_alttextures = (ent.framegroupblend[0].frame != 0) as c_int;
    (*s).basepolygonfactor = *env.polygonfactor;
    (*s).basepolygonoffset = *env.polygonoffset;
    if model.brush.submodel != 0 && !prepass {
        (*s).basepolygonfactor += *env.r_polygonoffset_submodel_factor;
        (*s).basepolygonoffset += *env.r_polygonoffset_submodel_offset;
    }
    // if the animcache code decided it should use the shader path, skip the deform step
    let bones = ent.animcache_skeletaltransform3x4;
    (*s).entityskeletaltransform3x4 = bones;
    (*s).entityskeletaltransform3x4buffer = ent.animcache_skeletaltransform3x4buffer;
    (*s).entityskeletaltransform3x4offset = ent.animcache_skeletaltransform3x4offset;
    (*s).entityskeletaltransform3x4size = ent.animcache_skeletaltransform3x4size;
    (*s).entityskeletalnumtransforms = if bones.is_null() { 0 } else { model.num_bones };
    let mesh = &model.surfmesh;
    let generated = mesh.isanimated && model.AnimateVertices.is_some() && bones.is_null();
    let [vertex3f, svector3f, tvector3f, normal3f] = if generated {
        animated_arrays(env, rs, ent, model, wantnormals, wanttangents)
    } else {
        count(env, if bones.is_null() { stat::ENTITYSTATIC } else { stat::ENTITYSKELETAL }, model.num_surfaces, mesh.num_vertices, mesh.num_triangles);
        [
            Buf { data: mesh.data_vertex3f, buffer: mesh.data_vertex3f_vertexbuffer, offset: mesh.data_vertex3f_bufferoffset },
            Buf { data: mesh.data_svector3f, buffer: mesh.data_svector3f_vertexbuffer, offset: mesh.data_svector3f_bufferoffset },
            Buf { data: mesh.data_tvector3f, buffer: mesh.data_tvector3f_vertexbuffer, offset: mesh.data_tvector3f_bufferoffset },
            Buf { data: mesh.data_normal3f, buffer: mesh.data_normal3f_vertexbuffer, offset: mesh.data_normal3f_bufferoffset },
        ]
    };
    (*s).modelgeneratedvertex = generated;
    // (field by field: a whole Arrays would be built on the stack first)
    let arrays = addr_of_mut!((*s).model);
    (*arrays).vertex3f = vertex3f;
    (*arrays).svector3f = svector3f;
    (*arrays).tvector3f = tvector3f;
    (*arrays).normal3f = normal3f;
    static_arrays(arrays, mesh);
    (*s).modellightmapoffsets = mesh.data_lightmapoffsets;
    (*s).modelnumvertices = mesh.num_vertices;
    (*s).modelnumtriangles = mesh.num_triangles;
    (*s).modelsurfaces = model.data_surfaces;
    no_batch(rs);
    (*s).forcecurrenttextureupdate = false;
}

/// The world entity with other colours, for R_GetCurrentTexture. Only the renderer's thread uses it.
struct Recolored(UnsafeCell<MaybeUninit<entity_render_t>>);
unsafe impl Sync for Recolored {}
static RECOLORED: Recolored = Recolored(UnsafeCell::new(MaybeUninit::uninit()));

unsafe fn recolored(world: *const entity_render_t, [r, g, b, a]: [f32; 4]) -> *mut entity_render_t {
    let ent = RECOLORED.0.get() as *mut entity_render_t;
    core::ptr::copy(world, ent, 1);
    let e = &mut *ent;
    for c in [
        &mut e.render_fullbright,
        &mut e.render_modellight_ambient,
        &mut e.render_modellight_diffuse,
        &mut e.render_lightmap_ambient,
        &mut e.render_lightmap_diffuse,
        &mut e.render_rtlight_diffuse,
    ] {
        *c = [c[0] * r, c[1] * g, c[2] * b];
    }
    e.alpha *= a;
    ent
}

/// the geometry and place given to `RSurf_ActiveCustomEntity` (xrs_customentity_t)
#[repr(C)]
pub struct CustomEntity {
    pub matrix: *const matrix4x4_t,
    pub inversematrix: *const matrix4x4_t,
    pub shadertime: f64,
    pub color: [f32; 4],
    pub vertex3f: *const f32,
    pub texcoord2f: *const f32,
    pub normal3f: *const f32,
    pub svector3f: *const f32,
    pub tvector3f: *const f32,
    pub color4f: *const f32,
    pub element3i: *const c_int,
    pub element3s: *const u16,
    pub entflags: c_int,
    pub numvertices: c_int,
    pub numtriangles: c_int,
    pub wantnormals: bool,
    pub wanttangents: bool,
}

const _: () = assert!(core::mem::size_of::<CustomEntity>() == 120);

/// `RSurf_ActiveCustomEntity`
///
/// # Safety
/// `env` as the engine sets it up, with a world entity; `c`'s arrays have as many vertices and triangles as it says.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_activate_custom(env: *const Env, c: *const CustomEntity) {
    let (env, c) = (&*env, &*c);
    let rs = env.rsurface;
    let s = addr_of_mut!((*rs).s);
    let world = *env.worldentity;
    (*rs).entity = if c.color != [1.0; 4] { recolored(world, c.color) } else { world };
    (*s).skeleton = null_mut();
    (*s).ent_skinnum = 0;
    (*s).ent_qwskin = -1;
    (*s).ent_flags = c.entflags;
    (*s).shadertime = *env.time - c.shadertime;
    (*s).modelnumvertices = c.numvertices;
    (*s).modelnumtriangles = c.numtriangles;
    place(env, rs, c.matrix, c.inversematrix);
    // (the C scales what the last entity left here)
    (*s).fogplaneviewdist *= (*s).inversematrixscale;
    (*s).frameblend = zeroed();
    (*s).frameblend[0].lerp = 1.0;
    (*s).ent_alttextures = 0;
    (*s).basepolygonfactor = *env.polygonfactor;
    (*s).basepolygonoffset = *env.polygonoffset;
    (*s).entityskeletaltransform3x4 = null_mut();
    (*s).entityskeletaltransform3x4buffer = null();
    (*s).entityskeletaltransform3x4offset = 0;
    (*s).entityskeletaltransform3x4size = 0;
    (*s).entityskeletalnumtransforms = 0;
    count(env, stat::ENTITYCUSTOM, 1, c.numvertices, c.numtriangles);
    let given = |want: bool, p: *const f32| {
        if !want {
            NONE
        } else if p.is_null() {
            unbuffered(alloc3f(env, c.numvertices))
        } else {
            unbuffered(p)
        }
    };
    let mut arrays = Arrays {
        vertex3f: unbuffered(c.vertex3f),
        svector3f: given(c.wanttangents, c.svector3f),
        tvector3f: given(c.wanttangents, c.tvector3f),
        normal3f: given(c.wantnormals || c.wanttangents, c.normal3f),
        lightmapcolor4f: unbuffered(c.color4f),
        texcoordtexture2f: unbuffered(c.texcoord2f),
        element3i: unbuffered(c.element3i),
        element3s_data: c.element3s as *mut u16,
        ..Arrays::EMPTY
    };
    if c.numvertices != 0 && !c.element3i.is_null() {
        let areaweighting = *env.r_smoothnormals_areaweighting != 0;
        if (c.wantnormals || c.wanttangents) && c.normal3f.is_null() {
            arrays.normal3f.data = alloc3f(env, c.numvertices);
            (env.buildnormals)(0, c.numvertices, c.numtriangles, c.vertex3f, c.element3i, arrays.normal3f.data, areaweighting);
        }
        if c.wanttangents && c.svector3f.is_null() {
            arrays.svector3f.data = alloc3f(env, c.numvertices);
            arrays.tvector3f.data = alloc3f(env, c.numvertices);
            (env.buildvectors)(
                0, c.numvertices, c.numtriangles, c.vertex3f, c.texcoord2f, arrays.normal3f.data, c.element3i, arrays.svector3f.data, arrays.tvector3f.data, areaweighting,
            );
        }
    }
    (*s).modelgeneratedvertex = true;
    (*s).model = arrays;
    (*s).modellightmapoffsets = null();
    (*s).modelsurfaces = null::<msurface_t>();
    no_batch(rs);
    (*s).forcecurrenttextureupdate = true;
}

/// `R_AnimCache_GetEntity`: animates an entity once for all the times it is drawn in this frame, or only its bones if
/// the vertex shader does the rest. Returns whether there was something to do.
///
/// # Safety
/// `env` as the engine sets it up, `ent` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_material_animcache(env: *const Env, ent: *mut entity_render_t, mut wantnormals: bool, mut wanttangents: bool) -> bool {
    let (env, ent) = (&*env, &mut *ent);
    if ent.model.is_null() {
        return false;
    }
    let model = &*ent.model;
    // see if this ent is worth caching
    let (Some(_), Some(animate)) = (model.Draw, model.AnimateVertices) else { return false };
    let mesh = &model.surfmesh;
    // nothing to cache if it contains no animations and has no skeleton
    if !mesh.isanimated && !(model.num_bones != 0 && !ent.skeleton.is_null() && !(*ent.skeleton).relativetransforms.is_null()) {
        return false;
    }
    // see if it is already cached for gpuskeletal
    if !ent.animcache_skeletaltransform3x4.is_null() {
        return false;
    }
    // see if it is already cached as a mesh
    let have = !ent.animcache_vertex3f.is_null();
    if have {
        // check if we need to add normals or tangents
        wantnormals &= ent.animcache_normal3f.is_null();
        wanttangents &= ent.animcache_svector3f.is_null();
        if !wantnormals && !wanttangents {
            return false;
        }
    }
    // check which kind of cache we need to generate
    if *env.gpuskeletal && model.num_bones > 0 && !mesh.data_skeletalindex4ub.is_null() {
        // cache the skeleton so the vertex shader can use it
        count_cached(env, stat::SKELETAL_COUNT, model.num_bones);
        let size = size_of::<[[f32; 4]; 3]>() * model.num_bones as usize;
        let bones = (env.framedata_alloc)(size) as *mut f32;
        ent.animcache_skeletaltransform3x4 = bones;
        (env.buildtransforms)(model, ent.frameblend.as_ptr(), ent.skeleton, null_mut(), bones);
        // note: this can fail if the buffer is at the grow limit
        ent.animcache_skeletaltransform3x4size = size as c_int;
        ent.animcache_skeletaltransform3x4buffer = (env.uniformdata_store)(size, bones as *const c_void, &mut ent.animcache_skeletaltransform3x4offset);
        return true;
    }
    // the mesh; if it was already cached only the normals or tangents are missing
    // (this only happens with multiple views, reflections, cameras, etc)
    let vertices = mesh.num_vertices;
    let alloc = |want: bool| if want { alloc3f(env, vertices) } else { null_mut() };
    let vertex3f = alloc(!have);
    let normal3f = alloc(wantnormals);
    let svector3f = alloc(wanttangents);
    let tvector3f = alloc(wanttangents);
    if !have {
        ent.animcache_vertex3f = vertex3f;
    }
    if wantnormals {
        ent.animcache_normal3f = normal3f;
    }
    if wanttangents {
        ent.animcache_svector3f = svector3f;
        ent.animcache_tvector3f = tvector3f;
    }
    if have {
        animate(model, ent.frameblend.as_ptr(), ent.skeleton, null_mut(), normal3f, svector3f, tvector3f);
    } else {
        // whatever normals and tangents it has, wanted or not, as in the C
        animate(model, ent.frameblend.as_ptr(), ent.skeleton, vertex3f, ent.animcache_normal3f, ent.animcache_svector3f, ent.animcache_tvector3f);
        count_cached(env, stat::SHAPE, vertices);
    }
    if wantnormals || wanttangents {
        count_cached(env, stat::SHADE, vertices);
    }
    true
}
