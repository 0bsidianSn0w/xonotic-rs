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

//! The light at a point: `Mod_GenerateLightmaps_SamplePoint` and its users.

use super::env::Env;
use super::lights::Lights;
use crate::material::env::material as mf;
use crate::surf::env::SvbspNode;
use crate::sys::{model_t, q3dlightgrid_t, trace_t};
use crate::v4::{c_int as int, normalize, V4};
use core::ffi::c_int;
use core::mem::zeroed;
use core::ptr::null;

extern "C" {
    fn rand() -> c_int;
}

/// MAX_LIGHTMAPSAMPLES
const MAXSAMPLES: usize = 64;
/// SUPERCONTENTS_SOLID
const SOLID: c_int = 1;
/// light goes through these: `MATERIALFLAGMASK_TRANSLUCENT | MATERIALFLAG_NOSHADOW`
pub const TRANSPARENT: c_int = mf::WATERALPHA | mf::SKY | mf::NODRAW | mf::ALPHATEST | mf::BLENDED | mf::WATERSHADER | mf::REFRACTION | mf::NOSHADOW;

/// Where the light is tested around a point, as one ray would give hard shadows: for lightmaps, vertices, light grid
pub struct Offsets {
    count: [c_int; 3],
    offsets: [[[f32; 3]; MAXSAMPLES]; 3],
}

/// `lhrandom(-1, 1)`
unsafe fn random() -> f32 {
    ((rand() as f64 + 0.5) / 2147483648.0 * 2.0 - 1.0) as f32
}

impl Offsets {
    /// `Mod_GenerateLightmaps_InitSampleOffsets`
    pub unsafe fn new(env: &Env) -> Offsets {
        let mut o = Offsets { count: env.samples.map(|n| (*n).min(MAXSAMPLES as c_int)), offsets: [[[0.0; 3]; MAXSAMPLES]; 3] };
        for i in 0..3 {
            let radius = *env.radius[i];
            for offset in o.offsets[i].iter_mut().take(o.count[i].max(0) as usize).skip(1) {
                // a point in a sphere
                let v = loop {
                    let v = [random(), random(), random()];
                    if v[0] * v[0] + v[1] * v[1] + v[2] * v[2] <= 1.0 {
                        break v;
                    }
                };
                *offset = v.map(|v| v * radius);
            }
        }
        o
    }
}

/// ambient light, the light from the three axes, and the average direction to the light
type Sample = [[f32; 3]; 5];

/// adds a light in direction `relative`
#[inline(always)]
fn add_light(sample: &mut Sample, relative: V4, lightcolor: &[f32; 3], intensity: f32) {
    let relative = normalize(relative).xyz();
    let color = lightcolor.map(|c| c * intensity);
    for (part, scale) in sample.iter_mut().zip([0.5, relative[0], relative[1], relative[2]]) {
        for k in 0..3 {
            part[k] += scale * color[k];
        }
    }
    // calculate a weighted average light direction as well
    let length = ((color[0] * color[0] + color[1] * color[1] + color[2] * color[2]) as f64).sqrt();
    let intensity = (intensity as f64 * length) as f32;
    for k in 0..3 {
        sample[4][k] += intensity * relative[k];
    }
}

/// the direction to the light, and the color of the light from there
unsafe fn directional(sample: &Sample) -> ([f32; 3], [f32; 3]) {
    let d = normalize(V4::load3(sample[4].as_ptr())).xyz();
    (d, [0, 1, 2].map(|k| d[0] * sample[1][k] + d[1] * sample[2][k] + d[2] * sample[3][k] + sample[0][k]))
}

/// `(unsigned char)bound(0.0f, f, 255.0f)`
fn byte(f: f32) -> u8 {
    if f >= 0.0 {
        int(if f < 255.0 { f } else { 255.0 }) as u8
    } else {
        0
    }
}

/// the light at a distance, as a fraction of the light's radius
unsafe fn attenuation(env: &Env, dist: f32) -> f32 {
    (1.0 - dist) * *env.attenuation_scale / (*env.attenuation_bias + dist * dist)
}

/// `Mod_GenerateLightmaps_SamplePoint_SVBSP`: whether the point isn't in a shadow
#[inline(always)]
unsafe fn lit(nodes: *const SvbspNode, pos: &[f32; 3]) -> bool {
    if nodes.is_null() {
        return true;
    }
    let mut num = 0;
    while num >= 0 {
        let node = &*nodes.offset(num as isize);
        let p = &node.plane;
        num = node.children[(p[0] * pos[0] + p[1] * pos[1] + p[2] * pos[2] < p[3]) as usize];
    }
    num == -1
}

pub struct Sampler<'a> {
    pub env: &'a Env,
    pub lights: &'a Lights,
    pub offsets: &'a Offsets,
}

impl Sampler<'_> {
    /// `Mod_GenerateLightmaps_SamplePoint`; a point without a normal is one in the air
    unsafe fn point(&self, pos: &[f32; 3], normal: Option<&[f32; 3]>, kind: usize) -> Sample {
        let mut sample = [[0.0; 3]; 5];
        let count = self.offsets.count[kind];
        let world = *self.env.worldmodel;
        let trace = if world.is_null() || count <= 0 { None } else { (*world).TraceLine };
        let p = V4::load3(pos.as_ptr());
        let n = normal.map(|n| V4::load3(n.as_ptr()));
        for i in 0..self.lights.count {
            let sphere = &*self.lights.spheres.add(i);
            let relative = V4::load3(sphere as *const [f32; 4] as *const f32) - p;
            let dist2 = relative.dot(relative);
            // don't accept light from behind a surface, it causes bad shading
            if dist2 >= sphere[3] || n.is_some_and(|n| relative.dot(n) <= 0.0) {
                continue;
            }
            let light = &*self.lights.lights.add(i);
            let dist = ((dist2 as f64).sqrt() * light.iradius as f64) as f32;
            let mut intensity = if dist < 1.0 { attenuation(self.env, dist) } else { 0.0 };
            if intensity <= 0.0 {
                continue;
            }
            if let Some(trace) = trace {
                let mut hits = lit(light.nodes, pos) as c_int;
                for offset in &self.offsets.offsets[kind][1..count.max(1) as usize] {
                    let mut at = [pos[0] + offset[0], pos[1] + offset[1], pos[2] + offset[2]];
                    if normal.is_none() {
                        // for light grid we'd better check visibility of the offset point
                        let mut t: trace_t = zeroed();
                        trace(world, null(), null(), &mut t, pos.as_ptr(), at.as_ptr(), SOLID, 0, TRANSPARENT);
                        if t.fraction < 1.0 {
                            at = [0, 1, 2].map(|k| (pos[k] as f64 + t.fraction * (at[k] - pos[k]) as f64) as f32);
                        }
                    }
                    hits += lit(light.nodes, &at) as c_int;
                }
                if hits == 0 {
                    continue;
                }
                // scale intensity according to how many rays succeeded
                intensity *= hits as f32 / count as f32;
            }
            add_light(&mut sample, relative, &light.color, intensity);
        }
        sample
    }

    /// `Mod_GenerateLightmaps_LightmapSample`: a pixel of the lightmap and one of the deluxemap, which has the
    /// direction, both BGRA
    pub unsafe fn pixel(&self, pos: &[f32; 3], normal: &[f32; 3]) -> ([u8; 4], [u8; 4]) {
        let sample = self.point(pos, Some(normal), 0);
        let d = normalize(V4::load3(sample[4].as_ptr())).xyz();
        let f = d[0] * normal[0] + d[1] * normal[1] + d[2] * normal[2];
        let f = if 0.0 > f { 0.0 } else { f } * 255.0;
        let light = sample[0].map(|c| byte(c * f));
        let dir = d.map(|d| int((d + 1.0) * 127.5) as u8);
        ([light[2], light[1], light[0], 255], [dir[2], dir[1], dir[0], 255])
    }

    /// `Mod_GenerateLightmaps_UpdateVertexColors`
    pub unsafe fn vertex_colors(&self, model: &mut model_t) {
        let mesh = &model.surfmesh;
        for i in 0..mesh.num_vertices.max(0) as usize {
            let normal = *(mesh.data_normal3f as *const [f32; 3]).add(i);
            let sample = self.point(&*(mesh.data_vertex3f as *const [f32; 3]).add(i), Some(&normal), 1);
            // alpha stays
            *(mesh.data_lightmapcolor4f.add(i * 4) as *mut [f32; 3]) = sample[0];
        }
    }

    /// `Mod_GenerateLightmaps_GridSample`
    unsafe fn cell(&self, pos: &[f32; 3]) -> q3dlightgrid_t {
        let sample = self.point(pos, None, 2);
        let (dir, diffuse) = directional(&sample);
        let diffuse = diffuse.map(|d| d * 127.5);
        // scale the ambient from 0-2 to 0-255 and subtract some of diffuse
        let ambient = [0, 1, 2].map(|k| sample[0][k] * 127.5 + -0.333 * diffuse[k]);
        let angle = |radians: f64| (radians * (127.5 / core::f64::consts::PI)) as c_int as u8;
        let (diffusepitch, diffuseyaw) = if dir[2] >= 0.99 {
            (0, 0)
        } else if dir[2] <= -0.99 {
            (128, 0)
        } else {
            (angle((dir[2] as f64).acos()), angle((dir[1] as f64).atan2(dir[0] as f64)))
        };
        q3dlightgrid_t { ambientrgb: ambient.map(byte), diffusergb: diffuse.map(byte), diffusepitch, diffuseyaw }
    }

    /// `Mod_GenerateLightmaps_UpdateLightGrid`
    pub unsafe fn light_grid(&self, model: &mut model_t) {
        let b = &model.brushq3;
        if b.data_lightgrid.is_null() {
            return;
        }
        let mut out = b.data_lightgrid;
        let middle = |axis: usize, i: c_int| (b.num_lightgrid_imins[axis].wrapping_add(i) as f32 + 0.5) * b.num_lightgrid_cellsize[axis];
        for z in 0..b.num_lightgrid_isize[2] {
            for y in 0..b.num_lightgrid_isize[1] {
                for x in 0..b.num_lightgrid_isize[0] {
                    *out = self.cell(&[middle(0, x), middle(1, y), middle(2, z)]);
                    out = out.add(1);
                }
            }
        }
    }
}

/// `Mod_GenerateLightmaps_LightPoint`: the light at a point of a map with lightmaps made here
///
/// # Safety
/// `env` as the engine sets it up, a model or null, 3 floats each.
#[no_mangle]
pub unsafe extern "C" fn xrs_lightgen_lightpoint(env: *const Env, model: *mut model_t, pos: *const [f32; 3], ambient: *mut [f32; 3], diffuse: *mut [f32; 3], lightdir: *mut [f32; 3]) {
    let env = &*env;
    let mut sample = [[0.0; 3]; 5];
    let trace = if model.is_null() { None } else { (*model).TraceLine };
    for index in 0.. {
        let (mut origin, mut radius, mut color) = ([0f32; 3], 0f32, [0f32; 3]);
        let result = (env.lightinfo)(index, origin.as_mut_ptr(), &mut radius, color.as_mut_ptr());
        if result < 0 {
            break;
        }
        if result == 0 {
            continue;
        }
        let relative = V4::load3(origin.as_ptr()) - V4::load3(pos as *const f32);
        let dist2 = relative.dot(relative);
        if dist2 >= radius * radius {
            continue;
        }
        let dist = ((dist2 as f64).sqrt() * (1.0 / radius) as f64) as f32;
        let intensity = attenuation(env, dist);
        if intensity <= 0.0 {
            continue;
        }
        if let Some(trace) = trace {
            let mut t: trace_t = zeroed();
            trace(model, null(), null(), &mut t, pos as *const f32, origin.as_ptr(), SOLID, 0, TRANSPARENT);
            if t.fraction < 1.0 {
                continue;
            }
        }
        add_light(&mut sample, relative, &color, intensity);
    }
    let (dir, light) = directional(&sample);
    *diffuse = light;
    // subtract some of diffuse from ambient
    *ambient = [0, 1, 2].map(|k| sample[0][k] + -0.333 * light[k]);
    *lightdir = dir;
}
