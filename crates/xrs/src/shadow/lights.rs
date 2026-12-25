// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/r_shadow.c (R_RTLight_Update, R_RTLight_Compile) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Filling in one realtime light: every dynamic light each frame, a map's lights when they load, change or are compiled.

use super::Vec3;
use crate::matrix::Matrix4x4;
use crate::sys::{entity_render_t, model_t, rtlight_t};
use core::ffi::{c_int, c_void};
use core::ptr::{copy_nonoverlapping, null_mut};

/// the box of the light's radius
fn set_box(l: &mut rtlight_t) {
    for i in 0..3 {
        l.cullmins[i] = l.shadoworigin[i] - l.radius;
        l.cullmaxs[i] = l.shadoworigin[i] + l.radius;
    }
}

/// R_RTLight_Update, but for R_RTLight_Uncompile before it and the name of the cubemap after it.
///
/// # Safety
/// `light` is valid and not compiled, `matrix` and `color` are not in it.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_shadow_updatelight(light: *mut rtlight_t, isstatic: c_int, matrix: *const Matrix4x4, color: *const Vec3, style: c_int, shadow: c_int, corona: f32, coronasizescale: f32, ambientscale: f32, diffusescale: f32, specularscale: f32, flags: c_int, radiusscale: f32) {
    let mut m = *matrix;
    m.scale_rotation(radiusscale as f64);

    // clear it completely to avoid any lingering data
    core::ptr::write_bytes(light, 0, 1);
    *(&raw mut (*light).matrix_lighttoworld).cast() = m;
    *(&raw mut (*light).matrix_worldtolight).cast() = m.invert_simple();
    let l = &mut *light;
    l.shadoworigin = m.origin();
    l.radius = m.scale() as f32;
    l.color = *color;
    l.shadow = shadow;
    l.corona = corona;
    l.style = style;
    l.isstatic = isstatic;
    l.coronasizescale = coronasizescale;
    l.ambientscale = ambientscale;
    l.diffusescale = diffusescale;
    l.specularscale = specularscale;
    l.flags = flags;
    set_box(l);
}

/// What compiling a light needs to know; `xrs_lightcompile_t` in engine/xrs_shadow.h.
#[repr(C)]
pub struct LightCompile {
    pub worldentity: *mut entity_render_t,
    /// can be null
    pub world: *mut model_t,
    /// where GetLightInfo writes: r_shadow_buffer_*
    pub leaflist: *mut c_int,
    pub leafpvs: *mut u8,
    pub surfacelist: *mut c_int,
    pub surfacepvs: *mut u8,
    pub shadowtrispvs: *mut u8,
    pub lighttrispvs: *mut u8,
    pub visitingleafpvs: *mut u8,
    /// r_shadow_compilingrtlight, which CompileShadowMap reads
    pub compiling: *mut *mut rtlight_t,
    /// R_FrameData_SetMark, R_FrameData_ReturnToMark
    pub mark: unsafe extern "C" fn(),
    pub release: unsafe extern "C" fn(),
    /// Mem_Alloc from r_main_mempool
    pub alloc: unsafe extern "C" fn(usize) -> *mut c_void,
}

const _: () = assert!(size_of::<LightCompile>() == 104);

/// copies `n` elements to the front of `data` and returns them there
unsafe fn store<T>(data: &mut *mut u8, from: *const T, n: c_int) -> *mut T {
    let to = data.cast::<T>();
    copy_nonoverlapping(from, to, n.max(0) as usize);
    *data = to.offset(n as isize).cast();
    to
}

/// the bits set in `n` bytes
unsafe fn count_bits(p: *const u8, n: c_int) -> c_int {
    if p.is_null() || n <= 0 {
        return 0;
    }
    core::slice::from_raw_parts(p, n as usize).iter().map(|b| b.count_ones()).sum::<u32>() as c_int
}

/// R_RTLight_Compile: what a light that doesn't move touches in the world, kept with it. `counts` is null or gets the
/// number of triangles lit and of those that cast shadows (only the message of developer_extra shows them).
///
/// # Safety
/// `f` is filled for the current map, `light` valid and not compiled.
#[no_mangle]
pub unsafe extern "C" fn xrs_shadow_compilelight(f: &LightCompile, light: *mut rtlight_t, counts: *mut [c_int; 2]) {
    let l = &mut *light;
    l.compiled = 1;
    l.static_numleafs = 0;
    l.static_numleafpvsbytes = 0;
    l.static_leaflist = null_mut();
    l.static_leafpvs = null_mut();
    l.static_numsurfaces = 0;
    l.static_surfacelist = null_mut();
    l.static_shadowmap_receivers = 0x3F;
    l.static_shadowmap_casters = 0x3F;
    set_box(l);

    if let Some(info) = if f.world.is_null() { None } else { (*f.world).GetLightInfo } {
        *f.compiling = light;
        (f.mark)();
        let (radius, noocclusion) = ((*light).radius, (*light).shadow == 0);
        let origin = (&raw mut (*light).shadoworigin).cast();
        let (mut numleafs, mut numsurfaces) = (0, 0);
        info(
            f.worldentity,
            origin,
            radius,
            (&raw mut (*light).cullmins).cast(),
            (&raw mut (*light).cullmaxs).cast(),
            f.leaflist,
            f.leafpvs,
            &mut numleafs,
            f.surfacelist,
            f.surfacepvs,
            &mut numsurfaces,
            f.shadowtrispvs,
            f.lighttrispvs,
            f.visitingleafpvs,
            0,
            null_mut(),
            noocclusion,
        );
        (f.release)();

        // one allocation, the lists of ints first
        let leafbytes = ((*f.world).brush.num_leafs + 7) >> 3;
        let tribytes = ((*f.world).surfmesh.num_triangles + 7) >> 3;
        let mut data = (f.alloc)(4 * numsurfaces as usize + 4 * numleafs as usize + leafbytes as usize + 2 * tribytes as usize).cast::<u8>();
        let l = &mut *light;
        l.static_numsurfaces = numsurfaces;
        l.static_surfacelist = store(&mut data, f.surfacelist, numsurfaces);
        l.static_numleafs = numleafs;
        l.static_leaflist = store(&mut data, f.leaflist, numleafs);
        l.static_numleafpvsbytes = leafbytes;
        l.static_leafpvs = store(&mut data, f.leafpvs, leafbytes);
        l.static_numshadowtrispvsbytes = tribytes;
        l.static_shadowtrispvs = store(&mut data, f.shadowtrispvs, tribytes);
        l.static_numlighttrispvsbytes = tribytes;
        l.static_lighttrispvs = store(&mut data, f.lighttrispvs, tribytes);
        let shadow = l.shadow != 0;

        (f.mark)();
        if let (Some(compile), true) = ((*f.world).CompileShadowMap, shadow) {
            compile(f.worldentity, origin, null_mut(), radius, numsurfaces, f.surfacelist);
        }
        (f.release)();
        *f.compiling = null_mut();
    }

    if !counts.is_null() {
        let l = &*light;
        *counts = [count_bits(l.static_lighttrispvs, l.static_numlighttrispvsbytes), count_bits(l.static_shadowtrispvs, l.static_numshadowtrispvsbytes)];
    }
}
