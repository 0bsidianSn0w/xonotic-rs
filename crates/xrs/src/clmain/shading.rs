// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_main.c (CL_UpdateEntityShading) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The light on each entity of the scene, for materials that don't have a lightmap: ambient and directed light at its
//! origin from the map, or what CSQC or a setting says instead.

use super::*;
use crate::clents::angles::forward_up;
use crate::sys::modtype_e;

/// `xrs_shading_t`
#[repr(C)]
pub struct Shading {
    pub cl: *const client_state_t,
    pub scene: *const Scene,
    /// R_CompleteLightPoint. Between two calls nothing changes that its result depends on.
    pub lightpoint: unsafe extern "C" fn(ambient: *mut f32, diffuse: *mut f32, dir: *mut f32, p: *const f32, flags: c_int),
    pub glowintensity: f32,
    pub sprite_pushback: f32,
    pub directed_ambient: f32,
    pub directed_diffuse: f32,
    pub directed_pitch: f32,
    pub fullbright: bool,
    pub directed: bool,
    pub directed_pitch_relative: bool,
    /// the light grid as a texture: at all, for the surfaces of the world, for those of other brush models
    pub lightgrid: bool,
    pub lightgrid_world: bool,
    pub lightgrid_bsp: bool,
}
const _: () = assert!(size_of::<Shading>() == 56 || cfg!(not(target_pointer_width = "64")));

const RENDER_CUSTOMIZEDMODELLIGHT: c_int = 4096;
const RENDER_LIGHT: c_int = 131072;
const MATERIALFLAG_FULLBRIGHT: c_int = 32;
const SPR_OVERHEAD: c_int = 7;
const LP_LIGHTMAP: c_int = 1;
const LP_RTWORLD: c_int = 2;
const LP_DYNLIGHT: c_int = 4;

/// ambient and diffuse color, and the direction the light comes from
#[derive(Clone, Copy, Default)]
struct Light {
    ambient: [f32; 3],
    diffuse: [f32; 3],
    dir: [f32; 3],
}

/// The lights that several entities have in common.
struct Shader<'a> {
    s: &'a Shading,
    /// r_fullbright_directed, once it is needed
    directed: Option<Light>,
    /// the last point sampled: things attached to a player follow each other, and use the player's origin
    last: Option<(c_int, [u32; 3], Light)>,
}

impl Shader<'_> {
    /// CL_UpdateEntityShading_GetDirectedFullbright: light from the viewer's direction (of cl.viewangles, which is the
    /// same for both eyes, and can be beyond straight up or down)
    unsafe fn directed(&mut self) -> Light {
        let s = self.s;
        *self.directed.get_or_insert_with(|| {
            let mut angles = (*s.cl).viewangles;
            angles[0] = if s.directed_pitch_relative { angles[0] + s.directed_pitch } else { s.directed_pitch };
            Light { ambient: [s.directed_ambient; 3], diffuse: [s.directed_diffuse; 3], dir: forward_up(&angles).0.map(|x| -x) }
        })
    }

    /// the light at a point of the map
    unsafe fn sample(&mut self, p: &[f32; 3], flags: c_int) -> Light {
        let key = p.map(f32::to_bits);
        if let Some((f, k, light)) = &self.last {
            if *f == flags && *k == key {
                return *light;
            }
        }
        let mut l = Light::default();
        (self.s.lightpoint)(l.ambient.as_mut_ptr(), l.diffuse.as_mut_ptr(), l.dir.as_mut_ptr(), p.as_ptr(), flags);
        self.last = Some((flags, key, l));
        l
    }

    /// where an entity takes its light from: attached ones from what they are attached to, so that both look the
    /// same and their shadows fall the same way
    unsafe fn origin(&self, ent: &entity_render_t) -> [f32; 3] {
        let cl = self.s.cl;
        // CSQC always says where
        let o = ent.custommodellight_origin;
        if o[0] * o[0] + o[1] * o[1] + o[2] * o[2] != 0.0 {
            return o;
        }
        if ent.entitynumber <= 0 || ent.entitynumber >= (*cl).num_entities {
            return matrix(&ent.matrix).origin();
        }
        let mut number = ent.entitynumber as usize;
        for _ in 0..32 {
            let parent = (*(*cl).entities.add(number)).state_current.tagentity as usize;
            if parent < 1 || parent as c_int >= (*cl).num_entities || *(*cl).entities_active.add(parent) == 0 {
                break;
            }
            number = parent;
        }
        matrix(&(*(*cl).entities.add(number)).render.matrix).origin()
    }

    /// CL_UpdateEntityShading_Entity
    unsafe fn entity(&mut self, ent: *mut entity_render_t) {
        let (s, scene) = (self.s, &*self.s.scene);
        let writable = ent;
        let ent = &*writable;
        let (mut lightgrid, mut forced, mut rtdisabled) = (false, false, false);
        let custom = |ent: &entity_render_t| Light { ambient: ent.custommodellight_ambient, diffuse: ent.custommodellight_diffuse, dir: ent.custommodellight_lightdir };
        // SAFETY: a model of the scene is null or valid
        let model = ent.model.as_ref();
        let mut light = Light::default();
        if ent.flags & RENDER_LIGHT == 0 || s.fullbright {
            // meant to be bright: not scaled by the scene's intensity
            rtdisabled = true;
            forced = true;
            if ent.flags & RENDER_CUSTOMIZEDMODELLIGHT != 0 {
                light = custom(ent);
            } else if s.directed {
                light = self.directed();
            } else {
                light.ambient = [1.0; 3];
            }
        } else if ent.flags & RENDER_CUSTOMIZEDMODELLIGHT != 0 {
            forced = true;
            light = custom(ent);
        } else if let Some(sprite) = model.filter(|m| m.type_ == modtype_e::mod_sprite && (*m.data_textures).basematerialflags & MATERIALFLAG_FULLBRIGHT == 0) {
            let mut origin = self.origin(ent);
            if sprite.sprite.sprnum_type == SPR_OVERHEAD {
                origin[2] += s.sprite_pushback;
            }
            light = self.sample(&origin, LP_LIGHTMAP | LP_RTWORLD | LP_DYNLIGHT);
            forced = true;
            rtdisabled = true;
        } else {
            // SAFETY: null or valid
            let lit = scene.worldmodel.as_ref().filter(|w| w.lit);
            let grid = model.is_some_and(|m| !m.lit) || if ent.model == scene.worldmodel { s.lightgrid_world } else { s.lightgrid_bsp };
            if s.lightgrid && grid && lit.is_some_and(|w| !w.brushq3.lightgridtexture.is_null()) {
                // the shader reads it, on top of the render_lightmap_ colors
                lightgrid = true;
            } else if s.directed && !lit.is_some_and(|w| w.brush.LightPoint.is_some()) {
                light = self.directed();
            } else {
                light = self.sample(&self.origin(ent), LP_LIGHTMAP);
            }
        }

        // (nothing else reads the entities any more)
        let ent = &mut *writable;
        let color = ent.colormod;
        let times = |v: [f32; 3], w: [f32; 3]| [v[0] * w[0], v[1] * w[1], v[2] * w[2]];
        ent.render_fullbright = color;
        ent.render_glowmod = ent.glowmod.map(|g| g * s.glowintensity);
        ent.render_modellight_ambient = times(light.ambient, color);
        ent.render_modellight_diffuse = times(light.diffuse, color);
        ent.render_modellight_specular = light.diffuse;
        // 0 1 2 is easy to recognize where something that is turned off is used anyway
        const OFF: [f32; 3] = [0.0, 1.0, 2.0];
        (ent.render_lightmap_ambient, ent.render_lightmap_diffuse, ent.render_lightmap_specular) =
            if forced { (OFF, OFF, OFF) } else { (color.map(|c| c * scene.ambientintensity), color.map(|c| c * scene.lightmapintensity), [scene.lightmapintensity; 3]) };
        (ent.render_rtlight_diffuse, ent.render_rtlight_specular) = if rtdisabled { (OFF, OFF) } else { (color, [1.0; 3]) };

        let d = light.dir;
        // it has to be some direction
        let dir = normalize(if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] == 0.0 { [0.0, 0.0, 1.0] } else { d });
        let m = &matrix(&ent.inversematrix).m;
        let local = [0, 1, 2].map(|i| dir[0] * m[i][0] + dir[1] * m[i][1] + dir[2] * m[i][2]);
        ent.render_modellight_lightdir_world = dir;
        ent.render_modellight_lightdir_local = normalize(local);
        ent.render_lightgrid = lightgrid;
        ent.render_modellight_forced = forced;
        ent.render_rtlight_disabled = rtdisabled;
    }
}

/// CL_UpdateEntityShading
///
/// # Safety
/// `s` is filled in from the client and the scene.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_shading(s: *const Shading) {
    let s = &*s;
    let scene = s.scene;
    let mut shader = Shader { s, directed: None, last: None };
    shader.entity((*scene).worldentity);
    for i in 0..(*scene).numentities.max(0) as usize {
        shader.entity(*(*scene).entities.add(i));
    }
}
