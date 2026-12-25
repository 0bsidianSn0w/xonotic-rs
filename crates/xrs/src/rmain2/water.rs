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

//! Water, mirrors, portals and cameras: rendering what their surfaces show into textures, before the scene itself.
//! [`crate::material`] finds the planes and draws the surfaces.

use super::env::{bound, int, textype, value, Env, FullView, Target, GL_BACK, GL_FRONT};
use super::view::{target, xrs_frame_setupview, xrs_frame_viewvectors, Kind};
use super::visit::xrs_frame_animcache;
use crate::material::env::{material as mf, WaterPlane, WATERPLANES};
use crate::matrix::Matrix4x4;
use crate::sys::{cvar_t, model_t};
use crate::v4::c_int as c_int_f32;
use core::ffi::{c_int, c_uchar};
use core::ptr::{null, null_mut};

/// `MAX_EDICTS`: camera entities are numbered from here on
const MAX_EDICTS: c_int = 32768;

/// `R_Water_StartFrame`: the size of the textures
///
/// # Safety
/// `env` as the engine sets it up, this goes for all functions here.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_startwater(env: *const Env, viewwidth: c_int, viewheight: c_int) {
    let env = &*env;
    let max = *env.maxtexturesize as c_int;
    if viewwidth > max || viewheight > max {
        return;
    }
    let off = int(env.r_water) == 0 || int(env.r_showsurfaces) != 0 || int(env.r_lockvisibility) != 0 || int(env.r_lockpvs) != 0;
    // often less than the resolution of the screen, which is faster
    let size = |n: c_int| if off { 0 } else { c_int_f32(bound(16.0, n as f32 * value(env.r_water_resolutionmultiplier), n as f32)) };
    let (w, h) = (size(viewwidth), size(viewheight));
    let water = &mut (*env.fb).water;
    water.sizes = [w, h, w, h, w, h];
    water.screenscale = [0.5; 2];
    water.screencenter = [0.5; 2];
    water.enabled = w != 0;
    water.maxwaterplanes = WATERPLANES as c_int;
    water.numwaterplanes = 0;
}

/// The rest of `R_Water_AddWaterPlane`: adds what can be seen from a surface to what can be seen from its plane.
///
/// # Safety
/// As above, `plane` and `center` valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_frame_waterplanepvs(env: *const Env, plane: *mut WaterPlane, center: *const f32) {
    let (env, plane) = (&*env, &mut *plane);
    if plane.materialflags & mf::CAMERA != 0 || plane.materialflags & (mf::WATERSHADER | mf::REFRACTION | mf::REFLECTION) == 0 {
        return;
    }
    let world = *(*env.material).worldmodel;
    if world.is_null() || (*world).brush.FatPVS.is_none() {
        return;
    }
    let Some(pointinleaf) = (*world).brush.PointInLeaf else { return };
    if (*pointinleaf(world, center)).clusterindex >= 0 {
        (env.fatpvs)(center, &mut plane.pvsbits, plane.pvsvalid);
        plane.pvsvalid = true;
    }
}

/// `Matrix4x4_Reflect`: what `m` moves, moved again along the normal of a plane by `scale` times its distance
fn reflect(m: &mut Matrix4x4, normal: &[f32; 3], dist: f32, scale: f64) {
    let p = [normal[0] as f64, normal[1] as f64, normal[2] as f64, -(dist as f64)];
    let by = [p[0] * scale, p[1] * scale, p[2] * scale, 0.0];
    for i in 0..4 {
        let d = m.m[0][i] as f64 * p[0] + m.m[1][i] as f64 * p[1] + m.m[2][i] as f64 * p[2] + m.m[3][i] as f64 * p[3];
        for (row, by) in m.m.iter_mut().zip(by) {
            row[i] = (row[i] as f64 + by * d) as f32;
        }
    }
}

/// Cvars that are 0 while planes are rendered (r_water_lowquality), with the values they had
struct LowQuality([(*mut cvar_t, c_int); 6], usize);

impl LowQuality {
    unsafe fn begin(env: &Env) -> LowQuality {
        let n = match int(env.r_water_lowquality) {
            ..=0 => 0,
            1 => 3,
            _ => 6,
        };
        let vars = [env.r_shadows, env.r_shadow_realtime_world, env.r_shadow_realtime_dlight, env.r_dynamic, env.r_drawparticles, env.r_drawdecals].map(|v| (v, int(v)));
        for &(var, _) in &vars[..n] {
            (env.setcvar)(var, 0.0);
        }
        LowQuality(vars, n)
    }
    /// Not a Drop: an error in the engine may skip it, as in the C.
    unsafe fn end(self, env: &Env) {
        for &(var, old) in &self.0[..self.1] {
            (env.setcvar)(var, old as f32);
        }
    }
}

/// what can be seen from a plane's surfaces is all that has to be rendered
unsafe fn use_pvs(env: &Env, plane: &WaterPlane) {
    let world: *const model_t = *(*env.material).worldmodel;
    if world.is_null() || (*world).brush.num_pvsclusterbytes == 0 {
        return;
    }
    (*env.view).view.usecustompvs = true;
    let (bits, n) = ((*env.viewcache).world_pvsbits, (*world).brush.num_pvsclusterbytes as usize);
    if plane.pvsvalid {
        bits.copy_from_nonoverlapping(plane.pvsbits, n);
    } else {
        bits.write_bytes(0xFF, n);
    }
}

/// the same from where a camera is
unsafe fn camera_pvs(env: &Env, origin: &[f32; 3]) {
    let world: *const model_t = *(*env.material).worldmodel;
    if !world.is_null() && (*world).brush.FatPVS.is_some() {
        (*env.view).view.usecustompvs = true;
        (env.fatpvs)(origin.as_ptr(), &raw mut (*env.viewcache).world_pvsbits as *mut *mut c_uchar, false);
    }
}

/// looks at a plane from behind
fn flip(view: &mut FullView) {
    let plane = &mut view.clipplane;
    plane.normal = plane.normal.map(|x| -x);
    plane.dist = -plane.dist;
}

/// renders `r_refdef.view` to a texture, only the part in `scissor` (x, y, width, height)
unsafe fn render(env: &Env, rt: &Target, scissor: Option<&[c_int; 4]>) {
    let mode = int(env.r_water_scissormode);
    (env.reset3d)(rt.fbo, rt.depthtexture, rt.colortexture[0], 0, 0, rt.width, rt.height);
    (env.scissortest)(0);
    (env.clearscreen)(*(*env.material).fogenabled);
    (env.scissortest)(1);
    (env.updateview)(scissor.filter(|_| mode & 2 != 0).map_or(null(), |s| s.as_ptr()));
    xrs_frame_animcache(env);
    if let Some(&[x, y, w, h]) = scissor.filter(|_| mode & 1 != 0) {
        (env.scissor)(x, y, w, h);
    }
    (env.renderscene)(rt.fbo, rt.depthtexture, rt.colortexture[0], 0, 0, rt.width, rt.height);
    (*env.fb).water.hideplayer = false;
}

/// why a plane gets no texture
enum Skip {
    /// it is not on the screen
    Offscreen,
    /// no render target
    Failed,
}

struct Planes<'a> {
    env: &'a Env,
    /// what all planes start with
    view: FullView,
}

impl Planes<'_> {
    unsafe fn target(&self) -> Result<&mut Target, Skip> {
        let env = self.env;
        let size = &(*env.fb).water.sizes;
        let color = (*(*env.fb).screen).colortextype[0];
        let kind = Kind { size: [size[0], size[1]], depth: textype::DEPTHBUFFER24STENCIL8, color: [color, textype::UNUSED, textype::UNUSED, textype::UNUSED] };
        let rt = &mut *target(env, kind, true);
        if rt.colortexture[0].is_null() || rt.depthtexture.is_null() { Err(Skip::Failed) } else { Ok(rt) }
    }

    /// the part of the texture the plane's surfaces need
    unsafe fn scissor(&self, rt: &Target, plane: &WaterPlane) -> Result<[c_int; 4], Skip> {
        let env = self.env;
        let mut scissor = [0; 4];
        if int(env.r_water_scissormode) != 0 {
            let size = &(*env.fb).water.sizes;
            xrs_frame_setupview(env, true, rt.fbo, 0, 0, size[0], size[1]);
            if (env.scissorforbox)(plane.mins.as_ptr(), plane.maxs.as_ptr(), scissor.as_mut_ptr()) {
                return Err(Skip::Offscreen);
            }
        }
        Ok(scissor)
    }

    unsafe fn hideplayer(&self, from: c_int) -> bool {
        int(self.env.r_water_hideplayer) >= from && int(self.env.chase_active) == 0
    }

    unsafe fn reflection(&self, plane: &WaterPlane) -> Result<*mut Target, Skip> {
        let env = self.env;
        let rt = self.target()?;
        let view = &mut *env.view;
        *view = self.view;
        reflect(&mut view.view.matrix, &plane.plane.normal, plane.plane.dist, -2.0);
        view.origin = view.matrix.origin();
        let scissor = self.scissor(rt, plane)?;
        let view = &mut *env.view;
        view.clipplane = plane.plane;
        // the reflected origin may be in a wall, so nothing can be left out because of it
        view.usevieworiginculling = 0;
        view.cullface_front = GL_FRONT;
        view.cullface_back = GL_BACK;
        use_pvs(env, plane);
        (*env.fb).water.hideplayer = self.hideplayer(2);
        render(env, rt, Some(&scissor));
        Ok(rt)
    }

    /// the scene behind the plane, or what a camera sees
    unsafe fn refraction(&self, plane: &WaterPlane) -> Result<*mut Target, Skip> {
        let env = self.env;
        let rt = self.target()?;
        *env.view = self.view;
        let scissor = self.scissor(rt, plane)?;
        let view = &mut *env.view;
        use_pvs(env, plane);
        (*env.fb).water.hideplayer = self.hideplayer(1);
        view.clipplane = plane.plane;
        flip(view);
        if plane.materialflags & mf::CAMERA != 0 && plane.camera_entity != 0 {
            // the player is visible in cameras
            (*env.fb).water.hideplayer = false;
            let origin = self.transform(plane);
            xrs_frame_viewvectors(env);
            camera_pvs(env, &origin);
        }
        (*env.view).view.clipplane.classify();
        render(env, rt, Some(&scissor));
        Ok(rt)
    }

    unsafe fn camera(&self, plane: &WaterPlane) -> Result<*mut Target, Skip> {
        let env = self.env;
        let rt = self.target()?;
        let view = &mut *env.view;
        *view = self.view;
        view.clipplane = plane.plane;
        flip(view);
        let size = (*env.fb).water.sizes;
        [view.width, view.height] = [size[4], size[5]];
        // 90 degrees; the ortho fields are angles for VM_CL_R_SetView
        [view.frustum_x, view.frustum_y] = [1.0; 2];
        [view.ortho_x, view.ortho_y] = [90.0; 2];
        let origin = if plane.camera_entity != 0 { Some(self.transform(plane)) } else { None };
        // the texture is mapped the wrong way round, so render it that way (Matrix4x4_ConcatScale3)
        view.cullface_front = GL_FRONT;
        view.cullface_back = GL_BACK;
        let mirror = Matrix4x4 { m: [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, -1.0, 0.0], [0.0, 0.0, 0.0, 1.0]] };
        view.matrix = view.matrix.concat(&mirror);
        xrs_frame_viewvectors(env);
        if let Some(origin) = origin {
            camera_pvs(env, &origin);
        }
        view.useclipplane = false;
        view.usevieworiginculling = 0;
        view.clipplane.classify();
        (*env.fb).water.hideplayer = false;
        // all of the texture is used
        render(env, rt, None);
        Ok(rt)
    }

    /// `CL_VM_TransformView`: the view goes where the game says; returns where that is for visibility
    unsafe fn transform(&self, plane: &WaterPlane) -> [f32; 3] {
        let view = &mut (*self.env.view).view;
        let mut origin = [0.0; 3];
        (self.env.transformview)(plane.camera_entity - MAX_EDICTS, &mut view.matrix, &mut view.clipplane, origin.as_mut_ptr());
        origin
    }

    unsafe fn textures(&self, plane: *mut WaterPlane) -> Result<(), Skip> {
        // reborrowed for each: rendering a scene can use the list of planes
        let flags = (*plane).materialflags;
        if flags & (mf::WATERSHADER | mf::REFLECTION) != 0 {
            (*plane).reflection = self.reflection(&*plane)?.cast();
        }
        if flags & (mf::WATERSHADER | mf::REFRACTION) != 0 {
            (*plane).refraction = self.refraction(&*plane)?.cast();
        } else if flags & mf::CAMERA != 0 {
            (*plane).camera = self.camera(&*plane)?.cast();
        }
        Ok(())
    }
}

/// `R_Water_ProcessPlanes`: renders the textures of all planes, then goes back to the view of the scene, which is
/// rendered to `fbo`.
///
/// # Safety
/// As above.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn xrs_frame_waterplanetextures(env: *const Env, fbo: c_int, depth: *mut crate::sys::rtexture_t, color: *mut crate::sys::rtexture_t, x: c_int, y: c_int, width: c_int, height: c_int) {
    let env = &*env;
    let original = *env.view;
    let lowquality = LowQuality::begin(env);
    let water = &raw mut (*env.fb).water;
    let planes = &raw mut (*water).waterplanes as *mut WaterPlane;
    let clear = |p: *mut WaterPlane| {
        (*p).refraction = null_mut();
        (*p).reflection = null_mut();
        (*p).camera = null_mut();
    };
    for i in 0..(*water).numwaterplanes.max(0) as usize {
        clear(planes.add(i));
    }

    let mut view = original;
    view.showdebug = false;
    [view.width, view.height] = [(*water).sizes[0], (*water).sizes[1]];
    view.useclipplane = true;
    *env.view = view;
    let all = Planes { env, view };
    (*water).renderingscene = true;
    let mut failed = false;
    let mut i = 0;
    while (i as i64) < (*water).numwaterplanes as i64 {
        let plane = planes.add(i);
        i += 1;
        if value(env.r_water_cameraentitiesonly) != 0.0 && (*plane).camera_entity == 0 {
            continue;
        }
        match all.textures(plane) {
            Ok(()) => {}
            Err(Skip::Offscreen) => clear(plane),
            Err(Skip::Failed) => {
                failed = true;
                break;
            }
        }
    }
    (*water).renderingscene = false;
    *env.view = original;
    if failed {
        // turns r_water off
        (env.watererror)();
    } else {
        (env.reset3d)(fbo, depth, color, x, y, width, height);
        (env.updateview)(null());
        xrs_frame_animcache(env);
    }
    lowquality.end(env);
}
