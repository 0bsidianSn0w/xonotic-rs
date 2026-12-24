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

//! `R_DrawSurface_TransparentCallback`: surfaces of one entity from the transparent queue, back to front.

use crate::material::batch::{xrs_material_depth_and_culling, xrs_material_draw_list};
use crate::material::entity::xrs_material_activate_model;
use crate::material::env::{gl, material as mf, Env};
use crate::material::texture;
use crate::rsurf::state::{NEED_ALLOWMULTIDRAW, NEED_VERTEX};
use crate::sys::{entity_render_t, msurface_t};
use core::ffi::{c_int, c_void};
use core::ptr::{addr_of_mut, null, null_mut};

/// MESHQUEUE_TRANSPARENT_BATCHSIZE, the most surfaces of one draw call
const BATCHSIZE: usize = 256;

/// What isn't in the material's record (xrs_transparent_t)
#[repr(C)]
pub struct Transparent {
    pub colormask: unsafe extern "C" fn(c_int, c_int, c_int, c_int),
    pub color: unsafe extern "C" fn(f32, f32, f32, f32),
    /// r_refdef.view.colormask
    pub viewcolormask: *const [c_int; 4],
}

type List = [*const msurface_t; BATCHSIZE];

/// The next batch: the surfaces from the first of `numbers` on that have the same texture and, if that matters, the
/// same lightmap. Returns how many.
#[inline(always)]
unsafe fn batch(surfaces: *const msurface_t, numbers: &[c_int], bylightmap: bool, list: &mut List) -> usize {
    let first = &*surfaces.offset(numbers[0] as isize);
    list[0] = first;
    let mut n = 1;
    for &i in numbers.iter().take(BATCHSIZE).skip(1) {
        let surface = &*surfaces.offset(i as isize);
        if surface.texture != first.texture || bylightmap && surface.lightmaptexture != first.lightmaptexture {
            break;
        }
        list[n] = surface;
        n += 1;
    }
    n
}

/// Writes depth for textures that want it, so that only their nearest surface is drawn.
unsafe fn draw_depth(env: &Env, t: &Transparent, numbers: &[c_int], list: &mut List) {
    let s = addr_of_mut!((*env.rsurface).s);
    let mut setup = false;
    let mut rest = numbers;
    while !rest.is_empty() {
        let n = batch((*s).modelsurfaces, rest, false, list);
        rest = &rest[n..];
        (*s).texture = texture::current(env, (*list[0]).texture);
        (*s).lightmaptexture = null_mut();
        (*s).deluxemaptexture = null_mut();
        (*s).uselightmaptexture = false;
        if (*(*s).texture).currentmaterialflags & mf::TRANSDEPTH == 0 {
            continue;
        }
        if !setup {
            setup = true;
            (t.colormask)(0, 0, 0, 0);
            (t.color)(1.0, 1.0, 1.0, 1.0);
            (env.depthtest)(1);
            (env.blendfunc)(gl::ONE, gl::ZERO);
            (env.depthmask)(1);
        }
        xrs_material_depth_and_culling(env, false);
        (env.prepare)(s, env.rsurf_env, NEED_VERTEX | NEED_ALLOWMULTIDRAW, n as c_int, list.as_ptr());
        (env.setupdepth)(false, false, !(*s).batchskeletaltransform3x4.is_null());
        let vertex3f = (*s).batch.vertex3f;
        (env.prepare_vertex3f)((*s).batchnumvertices, vertex3f.data, vertex3f.buffer, vertex3f.offset);
        (env.drawbatch)();
    }
    if setup {
        let m = *t.viewcolormask;
        (t.colormask)(m[0], m[1], m[2], 1);
    }
}

/// # Safety
/// `env` and `t` as the engine sets them up; `numbers` has the numbers of `count` surfaces of the entity's model.
#[no_mangle]
pub unsafe extern "C" fn xrs_rmain_transparent(env: *const Env, t: *const Transparent, ent: *const entity_render_t, count: c_int, numbers: *const c_int) {
    let env = &*env;
    xrs_material_activate_model(env, ent, true, true, false);
    let numbers = if count > 0 { core::slice::from_raw_parts(numbers, count as usize) } else { &[] };
    let mut list: List = [null(); BATCHSIZE];
    if *env.r_transparentdepthmasking != 0 {
        draw_depth(env, &*t, numbers, &mut list);
    }
    let s = addr_of_mut!((*env.rsurface).s);
    let mut rest = numbers;
    while !rest.is_empty() {
        let n = batch((*s).modelsurfaces, rest, true, &mut list);
        rest = &rest[n..];
        let first = &*list[0];
        (*s).texture = texture::current(env, first.texture);
        (*s).lightmaptexture = first.lightmaptexture as *mut c_void;
        (*s).deluxemaptexture = first.deluxemaptexture as *mut c_void;
        (*s).uselightmaptexture = !first.lightmaptexture.is_null();
        xrs_material_draw_list(env, n as c_int, list.as_ptr(), false, false, false);
    }
    // used only by R_GetCurrentTexture and RSurf_ActiveModelEntity
    (*env.rsurface).entity = null_mut();
}
