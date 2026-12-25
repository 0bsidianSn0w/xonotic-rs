// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/render.h, engine/protocol.h, engine/model_brush.h and engine/gl_rmain.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Mirrors of the engine state used here, and its constants. gl_rmain.c and xrs_material.h check all layouts and
//! numbers with static asserts.

use crate::matrix::Matrix4x4;
use crate::rsurf::state as rsurf;
use crate::rsurf::state::RSurface as BatchState;
use crate::shadow::Plane;
use crate::sys::{entity_render_t, frameblend_t, model_t, msurface_t, r_meshbuffer_t, rtexture_t, skeleton_t, skinframe_s as skinframe_t};
use core::ffi::{c_int, c_uchar, c_uint, c_void};
use core::mem::size_of;

/// `rsurfacestate_t`, all of it
#[repr(C)]
pub struct RSurface {
    pub s: BatchState,
    /// what is being rendered; only for R_GetCurrentTexture and RSurf_ActiveModelEntity
    pub entity: *mut entity_render_t,
}

/// `r_rendertarget_t` up to its first texture
#[repr(C)]
pub struct RenderTarget {
    before: [u64; 9],
    pub colortexture: *mut rtexture_t,
}

/// `r_waterstate_waterplane_t`
#[repr(C)]
pub struct WaterPlane {
    pub refraction: *mut RenderTarget,
    pub reflection: *mut RenderTarget,
    pub camera: *mut RenderTarget,
    pub plane: Plane,
    /// of all surfaces on this plane
    pub materialflags: c_int,
    pub pvsbits: *mut c_uchar,
    pub pvsvalid: bool,
    pub camera_entity: c_int,
    pub mins: [f32; 3],
    pub maxs: [f32; 3],
}

/// `MAX_WATERPLANES`
pub const WATERPLANES: usize = 16;

/// `r_waterstate_t`
#[repr(C)]
pub struct WaterState {
    pub sizes: [c_int; 6],
    pub maxwaterplanes: c_int,
    pub numwaterplanes: c_int,
    pub waterplanes: [WaterPlane; WATERPLANES],
    pub screenscale: [f32; 2],
    pub screencenter: [f32; 2],
    pub enabled: bool,
    /// while a refraction or reflection is rendered
    pub renderingscene: bool,
    pub hideplayer: bool,
}

/// `r_refdef_t` from `fogplane` to `fog_fadedepth`
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Fog {
    pub plane: [f32; 4],
    pub planeviewdist: f32,
    pub planeviewabove: bool,
    pub heightfade: f32,
    pub color: [f32; 3],
    pub range: f32,
    pub rangerecip: f32,
    pub masktabledistmultiplier: f32,
    pub masktable: [f32; 1024],
    pub masktable_start: f32,
    pub masktable_alpha: f32,
    pub masktable_range: f32,
    pub masktable_density: f32,
    pub density: f32,
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
    pub start: f32,
    pub end: f32,
    pub height: f32,
    pub fadedepth: f32,
}

/// `r_refdef_t` from `fog_height_tablesize` to `fog_height_texcoordscale`
#[repr(C)]
pub struct FogHeight {
    pub tablesize: c_int,
    pub tablescale: f32,
    pub texcoordscale: f32,
}

/// `r_glsl_permutation_t`: a shader program
#[repr(C)]
pub struct Permutation {
    pub(crate) hashnext: *mut Permutation,
    pub(crate) mode: c_uint,
    pub(crate) permutation: u64,
    pub(crate) compiled: bool,
    /// 0 if the compilation failed
    pub program: c_int,
    /// the texture unit of each sampler, or -1
    pub units: [c_int; unit::COUNT],
    /// the location of each uniform, or -1
    pub locations: [c_int; slot::COUNT],
    ubibind: c_int,
    /// index of the uniform block with the bones, or -1
    pub ubiloc: c_int,
    /// what the uniforms are set to (only in the Rust build)
    pub uniforms: super::uniforms::Cache,
}

#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<Env>() == 129 * 8);
    assert!(offset_of!(RSurface, entity) == 1192 && size_of::<RSurface>() == 1200);
    assert!(offset_of!(RenderTarget, colortexture) == 72);
    assert!(size_of::<WaterPlane>() == 96 && offset_of!(WaterPlane, materialflags) == 48 && offset_of!(WaterPlane, mins) == 72);
    assert!(offset_of!(WaterState, waterplanes) == 32 && offset_of!(WaterState, enabled) == 1584);
    assert!(offset_of!(Fog, masktable) == 52 && offset_of!(Fog, density) == 4164 && size_of::<Fog>() == 4200);
    assert!(offset_of!(Permutation, units) == 32 && offset_of!(Permutation, locations) == 152 && offset_of!(Permutation, ubiloc) == 520);
    assert!(offset_of!(Permutation, uniforms) == 528);
};

/// The engine variables and functions used here. gl_rmain.c has one constant record of these addresses
/// (xrs_material_env_t), so passing it costs nothing, and the tests can put their own in.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Env {
    // the surface being rendered
    pub rsurface: *mut RSurface,
    pub rsurf_env: *const rsurf::Env,
    pub permutation: *const *mut Permutation,
    pub stats: *mut c_int,
    pub textureframe: *const c_int,
    pub ui_entity: *const entity_render_t,
    // the view and the world
    pub colorscale: *const f32,
    pub isoverlay: *const bool,
    pub showdebug: *const bool,
    pub cullface_back: *const c_int,
    pub quality: *const f32,
    pub view_origin: *const [f32; 3],
    pub view_forward: *const [f32; 3],
    pub screentodepth: *const [f32; 2],
    pub time: *const f64,
    pub worldmodel: *const *mut model_t,
    pub worldentity: *const *mut entity_render_t,
    pub polygonfactor: *const f32,
    pub polygonoffset: *const f32,
    pub drawworld: *const bool,
    pub protocol: *const c_int,
    pub allowalphatocoverage: *const bool,
    pub fog: *mut Fog,
    pub fogenabled: *mut bool,
    pub fogheight: *mut FogHeight,
    pub water: *mut WaterState,
    pub screentexturesize: *const [c_int; 2],
    pub waterscrollmatrix: *const Matrix4x4,
    // shadow maps, deferred lighting and the bounce grid
    pub usingshadowmap2d: *const bool,
    pub usingshadowmaportho: *const bool,
    pub shadowmapvsdct: *const bool,
    pub usingdeferredprepass: *const bool,
    pub shadowmapmatrix: *const Matrix4x4,
    pub modelshadowmap_texturescale: *const [f32; 4],
    pub modelshadowmap_parameters: *const [f32; 4],
    pub lightshadowmap_texturescale: *const [f32; 4],
    pub lightshadowmap_parameters: *const [f32; 4],
    pub bouncegrid_texture: *const *mut rtexture_t,
    pub bouncegrid_directional: *const bool,
    pub bouncegrid_matrix: *const Matrix4x4,
    pub bouncegrid_intensity: *const f32,
    // engine textures
    pub r_texture_white: *const *mut rtexture_t,
    pub r_texture_black: *const *mut rtexture_t,
    pub r_texture_grey128: *const *mut rtexture_t,
    pub r_texture_notexture: *const *mut rtexture_t,
    pub r_texture_blanknormalmap: *const *mut rtexture_t,
    pub r_texture_whitecube: *const *mut rtexture_t,
    pub r_texture_gammaramps: *const *mut rtexture_t,
    pub r_texture_fogattenuation: *const *mut rtexture_t,
    pub r_texture_fogheighttexture: *const *mut rtexture_t,
    pub r_shadow_attenuationgradienttexture: *const *mut rtexture_t,
    pub r_shadow_prepassgeometrynormalmaptexture: *const *mut rtexture_t,
    pub r_shadow_prepasslightingdiffusetexture: *const *mut rtexture_t,
    pub r_shadow_prepasslightingspeculartexture: *const *mut rtexture_t,
    pub r_shadow_shadowmap2ddepthbuffer: *const *mut rtexture_t,
    pub r_shadow_shadowmap2ddepthtexture: *const *mut rtexture_t,
    pub r_shadow_shadowmapvsdcttexture: *const *mut rtexture_t,
    // cvars (.integer or .value)
    pub r_trippy: *const c_int,
    pub r_water: *const c_int,
    pub r_novis: *const c_int,
    pub gl_lightmaps: *const c_int,
    pub r_showsurfaces: *const c_int,
    pub r_transparent_alphatocoverage: *const c_int,
    pub r_transparentdepthmasking: *const c_int,
    pub r_transparent_sortsurfacesbynearest: *const c_int,
    pub r_shadow_gloss: *const c_int,
    pub r_shadow_glossexact: *const c_int,
    pub r_glsl_deluxemapping: *const c_int,
    pub r_glsl_offsetmapping: *const c_int,
    pub r_glsl_offsetmapping_reliefmapping: *const c_int,
    pub r_glsl_offsetmapping_steps: *const c_int,
    pub r_glsl_offsetmapping_reliefmapping_steps: *const c_int,
    pub r_glsl_offsetmapping_reliefmapping_refinesteps: *const c_int,
    pub r_glsl_offsetmapping_lod_distance: *const c_int,
    pub r_smoothnormals_areaweighting: *const c_int,
    pub r_fullbright: *const c_int,
    pub r_fullbright_directed: *const c_int,
    pub r_drawfog: *const c_int,
    pub r_fog_exp2: *const c_int,
    pub r_wateralpha: *const f32,
    pub r_water_refractdistort: *const f32,
    pub r_water_reflectdistort: *const f32,
    pub r_hdr_glowintensity: *const f32,
    pub r_glsl_offsetmapping_scale: *const f32,
    pub r_shadow_glossexponent: *const f32,
    pub r_shadow_glossintensity: *const f32,
    pub r_shadow_gloss2intensity: *const f32,
    pub r_shadow_gloss2exponent: *const f32,
    pub r_polygonoffset_submodel_factor: *const f32,
    pub r_polygonoffset_submodel_offset: *const f32,
    pub gpuskeletal: *const bool,
    // OpenGL (addresses of the function pointers, which are looked up when the context is created)
    pub uniform1f: *const unsafe extern "C" fn(c_int, f32),
    pub uniform2f: *const unsafe extern "C" fn(c_int, f32, f32),
    pub uniform3f: *const unsafe extern "C" fn(c_int, f32, f32, f32),
    pub uniform4f: *const unsafe extern "C" fn(c_int, f32, f32, f32, f32),
    pub uniform_matrix3fv: *const unsafe extern "C" fn(c_int, c_int, u8, *const f32),
    pub uniform_matrix4fv: *const unsafe extern "C" fn(c_int, c_int, u8, *const f32),
    // the engine's GL state, which skips what is already set
    pub blendfunc: unsafe extern "C" fn(c_int, c_int),
    pub alphatocoverage: unsafe extern "C" fn(bool),
    pub depthmask: unsafe extern "C" fn(c_int),
    pub depthtest: unsafe extern "C" fn(c_int),
    pub depthrange: unsafe extern "C" fn(f32, f32),
    pub polygonoffset_set: unsafe extern "C" fn(f32, f32),
    pub cullface: unsafe extern "C" fn(c_int),
    pub texbind: unsafe extern "C" fn(c_uint, *mut rtexture_t),
    pub textureflags: unsafe extern "C" fn(*mut rtexture_t) -> c_int,
    pub bindskeleton: unsafe extern "C" fn(),
    pub setpermutation: unsafe extern "C" fn(c_uint, u64),
    pub setupdepth: unsafe extern "C" fn(bool, bool, bool),
    // batches and entities
    pub prepare: unsafe extern "C" fn(*mut BatchState, *const rsurf::Env, c_int, c_int, *const *const msurface_t),
    pub uploadbuffers: unsafe extern "C" fn(),
    pub prepare_vertex3f: unsafe extern "C" fn(c_int, *const f32, *const r_meshbuffer_t, c_int),
    pub drawbatch: unsafe extern "C" fn(),
    pub drawsky: unsafe extern "C" fn(c_int, *const *const msurface_t),
    pub drawshowsurfaces: unsafe extern "C" fn(c_int, *const *const msurface_t, bool),
    pub addtransparent: unsafe extern "C" fn(c_int, *const f32, c_int),
    pub framedata_mark: unsafe extern "C" fn(),
    pub framedata_return: unsafe extern "C" fn(),
    pub framedata_alloc: unsafe extern "C" fn(usize) -> *mut c_void,
    pub uniformdata_store: unsafe extern "C" fn(usize, *const c_void, *mut c_int) -> *mut r_meshbuffer_t,
    pub buildtransforms: unsafe extern "C" fn(*const model_t, *const frameblend_t, *const skeleton_t, *mut f32, *mut f32),
    pub entitymatrix: unsafe extern "C" fn(*const Matrix4x4),
    pub qwskin_index: unsafe extern "C" fn(*const entity_render_t) -> c_int,
    pub qwskin_frame: unsafe extern "C" fn(c_int) -> *mut skinframe_t,
    pub generatetextures: unsafe extern "C" fn(*mut skinframe_t, bool),
    pub buildnormals: unsafe extern "C" fn(c_int, c_int, c_int, *const f32, *const c_int, *mut f32, bool),
    pub buildvectors: unsafe extern "C" fn(c_int, c_int, c_int, *const f32, *const f32, *const f32, *const c_int, *mut f32, *mut f32, bool),
    pub fogheighttexture: unsafe extern "C" fn(),
    pub fogtexture: unsafe extern "C" fn(),
}

/// the texture units (`tex_*`)
pub mod unit {
    pub const FIRST: usize = 0;
    pub const SECOND: usize = 1;
    pub const GAMMA_RAMPS: usize = 2;
    pub const NORMAL: usize = 3;
    pub const COLOR: usize = 4;
    pub const GLOSS: usize = 5;
    pub const GLOW: usize = 6;
    pub const SECONDARY_NORMAL: usize = 7;
    pub const SECONDARY_COLOR: usize = 8;
    pub const SECONDARY_GLOSS: usize = 9;
    pub const SECONDARY_GLOW: usize = 10;
    pub const PANTS: usize = 11;
    pub const SHIRT: usize = 12;
    pub const FOG_HEIGHT_TEXTURE: usize = 13;
    pub const FOG_MASK: usize = 14;
    pub const LIGHT_GRID: usize = 15;
    pub const LIGHTMAP: usize = 16;
    pub const DELUXEMAP: usize = 17;
    pub const ATTENUATION: usize = 18;
    pub const CUBE: usize = 19;
    pub const REFRACTION: usize = 20;
    pub const REFLECTION: usize = 21;
    pub const SHADOW_MAP_2D: usize = 22;
    pub const CUBE_PROJECTION: usize = 23;
    pub const SCREEN_NORMAL_MAP: usize = 24;
    pub const SCREEN_DIFFUSE: usize = 25;
    pub const SCREEN_SPECULAR: usize = 26;
    pub const REFLECT_MASK: usize = 27;
    pub const REFLECT_CUBE: usize = 28;
    pub const BOUNCE_GRID: usize = 29;
    pub const COUNT: usize = 30;
}
/// the uniforms (`loc_*`; the first ones are the samplers)
pub mod slot {
    pub const ALPHA: usize = 30;
    pub const BLOOM_BLUR_PARAMETERS: usize = 31;
    pub const CLIENT_TIME: usize = 32;
    pub const COLOR_AMBIENT: usize = 33;
    pub const COLOR_DIFFUSE: usize = 34;
    pub const COLOR_SPECULAR: usize = 35;
    pub const COLOR_GLOW: usize = 36;
    pub const COLOR_PANTS: usize = 37;
    pub const COLOR_SHIRT: usize = 38;
    pub const DEFERRED_COLOR_AMBIENT: usize = 39;
    pub const DEFERRED_COLOR_DIFFUSE: usize = 40;
    pub const DEFERRED_COLOR_SPECULAR: usize = 41;
    pub const DEFERRED_MOD_DIFFUSE: usize = 42;
    pub const DEFERRED_MOD_SPECULAR: usize = 43;
    pub const DISTORT_SCALE_REFRACT_REFLECT: usize = 44;
    pub const EYE_POSITION: usize = 45;
    pub const FOG_COLOR: usize = 46;
    pub const FOG_HEIGHT_FADE: usize = 47;
    pub const FOG_PLANE: usize = 48;
    pub const FOG_PLANE_VIEW_DIST: usize = 49;
    pub const FOG_RANGE_RECIP: usize = 50;
    pub const LIGHT_COLOR: usize = 51;
    pub const LIGHT_DIR: usize = 52;
    pub const LIGHT_GRID_MATRIX: usize = 53;
    pub const LIGHT_GRID_NORMAL_MATRIX: usize = 54;
    pub const LIGHT_POSITION: usize = 55;
    pub const OFFSET_MAPPING_SCALE_STEPS: usize = 56;
    pub const OFFSET_MAPPING_LOD_DISTANCE: usize = 57;
    pub const OFFSET_MAPPING_BIAS: usize = 58;
    pub const PIXEL_SIZE: usize = 59;
    pub const REFLECT_COLOR: usize = 60;
    pub const REFLECT_FACTOR: usize = 61;
    pub const REFLECT_OFFSET: usize = 62;
    pub const REFRACT_COLOR: usize = 63;
    pub const SATURATION: usize = 64;
    pub const SCREEN_CENTER_REFRACT_REFLECT: usize = 65;
    pub const SCREEN_SCALE_REFRACT_REFLECT: usize = 66;
    pub const SCREEN_TO_DEPTH: usize = 67;
    pub const SHADOW_MAP_PARAMETERS: usize = 68;
    pub const SHADOW_MAP_TEXTURE_SCALE: usize = 69;
    pub const SPECULAR_POWER: usize = 70;
    pub const SKELETAL_TRANSFORM12: usize = 71;
    pub const USER_VEC1: usize = 72;
    pub const USER_VEC2: usize = 73;
    pub const USER_VEC3: usize = 74;
    pub const USER_VEC4: usize = 75;
    pub const COLOR_FRINGE: usize = 76;
    pub const VIEW_TINT_COLOR: usize = 77;
    pub const VIEW_TO_LIGHT: usize = 78;
    pub const MODEL_TO_LIGHT: usize = 79;
    pub const TEX_MATRIX: usize = 80;
    pub const BACKGROUND_TEX_MATRIX: usize = 81;
    pub const MODEL_VIEW_PROJECTION_MATRIX: usize = 82;
    pub const MODEL_VIEW_MATRIX: usize = 83;
    pub const PIXEL_TO_SCREEN_TEX_COORD: usize = 84;
    pub const MODEL_TO_REFLECT_CUBE: usize = 85;
    pub const SHADOW_MAP_MATRIX: usize = 86;
    pub const BLOOM_COLOR_SUBTRACT: usize = 87;
    pub const NORMALMAP_SCROLL_BLEND: usize = 88;
    pub const BOUNCE_GRID_MATRIX: usize = 89;
    pub const BOUNCE_GRID_INTENSITY: usize = 90;
    pub const COUNT: usize = 91;
}

/// `MATERIALFLAG_*`
pub mod material {
    use core::ffi::c_int;
    pub const ALPHA: c_int = 0x2;
    pub const ADD: c_int = 0x4;
    pub const NODEPTHTEST: c_int = 0x8;
    pub const WATERALPHA: c_int = 0x10;
    pub const FULLBRIGHT: c_int = 0x20;
    pub const WALL: c_int = 0x40;
    pub const SKY: c_int = 0x80;
    pub const WATERSCROLL: c_int = 0x100;
    pub const NODRAW: c_int = 0x200;
    pub const ALPHATEST: c_int = 0x800;
    pub const BLENDED: c_int = 0x1000;
    pub const CUSTOMBLEND: c_int = 0x2000;
    pub const NOSHADOW: c_int = 0x4000;
    pub const VERTEXTEXTUREBLEND: c_int = 0x8000;
    pub const NOCULLFACE: c_int = 0x10000;
    pub const SHORTDEPTHRANGE: c_int = 0x20000;
    pub const WATERSHADER: c_int = 0x40000;
    pub const REFRACTION: c_int = 0x80000;
    pub const REFLECTION: c_int = 0x100000;
    pub const MODELLIGHT: c_int = 0x200000;
    pub const CUSTOMSURFACE: c_int = 0x800000;
    pub const TRANSDEPTH: c_int = 0x1000000;
    pub const CAMERA: c_int = 0x2000000;
    pub const NORTLIGHT: c_int = 0x4000000;
    pub const ALPHAGEN_VERTEX: c_int = 0x8000000;
    pub const OCCLUDE: c_int = 0x10000000;
    pub const VERTEXCOLOR: c_int = 0x20000000;
    pub const LIGHTGRID: c_int = 0x40000000;
    /// `MATERIALFLAGMASK_DEPTHSORTED`: these go through the transparent queue
    pub const DEPTHSORTED: c_int = BLENDED | NODEPTHTEST;
}

/// `RENDER_*`
pub mod render {
    use core::ffi::c_int;
    pub const VIEWMODEL: c_int = 4;
    pub const WORLDOBJECT: c_int = 64;
    pub const CUSTOMIZEDMODELLIGHT: c_int = 4096;
    pub const LIGHT: c_int = 131072;
    pub const NOSELFSHADOW: c_int = 262144;
    pub const NODEPTHTEST: c_int = 1048576;
    pub const ADDITIVE: c_int = 2097152;
    pub const DOUBLESIDED: c_int = 4194304;
    pub const DYNAMICMODELLIGHT: c_int = 8388608;
}

/// OpenGL's numbers
pub mod gl {
    use core::ffi::c_int;
    pub const NONE: c_int = 0;
    pub const ZERO: c_int = 0;
    pub const ONE: c_int = 1;
    pub const SRC_COLOR: c_int = 0x300;
    pub const ONE_MINUS_SRC_COLOR: c_int = 0x301;
    pub const SRC_ALPHA: c_int = 0x302;
    pub const ONE_MINUS_SRC_ALPHA: c_int = 0x303;
    pub const DST_ALPHA: c_int = 0x304;
    pub const ONE_MINUS_DST_ALPHA: c_int = 0x305;
    pub const DST_COLOR: c_int = 0x306;
    pub const ONE_MINUS_DST_COLOR: c_int = 0x307;
}

/// `PROTOCOL_QUAKEWORLD`
pub const PROTOCOL_QUAKEWORLD: c_int = 12;

/// indices into `r_refdef.stats`
pub mod stat {
    pub const SKELETAL_COUNT: usize = 52;
    /// count, vertices, maximum of vertices
    pub const SHADE: usize = SKELETAL_COUNT + 3;
    pub const SHAPE: usize = SKELETAL_COUNT + 6;
    /// four each: count, surfaces, vertices, triangles
    pub const ENTITYCACHE: usize = 138;
    pub const ENTITYANIMATE: usize = 142;
    pub const ENTITYSKELETAL: usize = 146;
    pub const ENTITYSTATIC: usize = 150;
    pub const ENTITYCUSTOM: usize = 154;
}

/// C's `min` and `max` (which side wins matters for NaN and -0)
#[inline(always)]
pub fn min(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}
#[inline(always)]
pub fn max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}
/// C's `bound`
#[inline(always)]
pub fn bound(min: f32, x: f32, max: f32) -> f32 {
    if x >= min {
        if x < max {
            x
        } else {
            max
        }
    } else {
        min
    }
}
