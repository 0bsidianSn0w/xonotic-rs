// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c and engine/modelgen.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Quake models (MDL): Mod_IDP0_Load except its skins, and Mod_MDL_LoadFrames.

use super::file::{File, Record, Records};
use super::{mesh, name, total, Loaded, Pieces};
use crate::sys::{animscene_s, model_s, modtype_t, msurface_s, synctype_t, trivertx_s};
use core::ffi::{c_char, c_int};
use core::mem::size_of;

const VERSION: i32 = 6;
/// mdl_t
const HEADER: usize = 84;
/// daliasframe_t: two corners and the name
const FRAME: usize = 24;

/// the part of the file that has no offsets: one thing after the other
#[derive(Clone, Copy)]
struct Cursor<'a> {
    file: File<'a>,
    at: usize,
}

impl<'a> Cursor<'a> {
    fn records(&mut self, count: i32, size: usize) -> Option<Records<'a>> {
        let r = self.file.records(self.at, count, size)?;
        self.at += r.bytes().len();
        Some(r)
    }
    fn record(&mut self, size: usize) -> Option<Record<'a>> {
        Some(self.records(1, size)?.at(0))
    }

    /// The head of a frame or a group of frames: their number, and the time between them if it is a group. The
    /// same for skins (`header` is the size of what a group starts with).
    fn group(&mut self, header: usize) -> Option<(i32, Option<f32>)> {
        if self.record(4)?.le(0) == 0 {
            return Some((1, None));
        }
        let count = self.record(header)?.le(0);
        // only the first interval is used. There is one even without frames: what follows, as in the C
        let [interval] = self.file.record(self.at, 4)?.le_floats(0);
        self.records(count, 4)?;
        Some((count, Some(interval)))
    }
    fn frames(&mut self) -> Option<(i32, Option<f32>)> {
        self.group(12)
    }
    fn skins(&mut self) -> Option<(i32, Option<f32>)> {
        self.group(4)
    }
}

unsafe fn bound(m: *const model_s, value: i32, max: i32) {
    if value < 0 || value >= max {
        super::xrs_modload_error(c"model %s has an invalid ##VALUE (%d exceeds %d - %d)".as_ptr(), name(m), value, 0 as c_int, max);
    }
}

/// Copies one frame's vertices in the model's order: vertex i is number `sources[i]` in the file.
pub fn gather(out: &mut [trivertx_s], sources: &[u32], vertices: Records) {
    let (vertices, _) = vertices.bytes().as_chunks::<4>();
    for (o, &i) in out.iter_mut().zip(sources) {
        let v = vertices[i as usize];
        *o = trivertx_s { v: [v[0], v[1], v[2]], lightnormalindex: v[3] };
    }
}

/// the skins, for the C to load: where they start, and how many images there are
#[derive(Clone, Copy)]
struct Skins {
    start: *const u8,
    count: i32,
}

unsafe fn load(m: *mut model_s, file: File, areaweighting: bool, skins: &mut Skins) -> Loaded {
    let h = file.record(0usize, HEADER)?;
    if h.le(4) != VERSION {
        super::xrs_modload_error(c"%s has wrong version number (%i should be %i)".as_ptr(), name(m), h.le(4), VERSION);
    }
    (*m).modeldatatypestring = c"MDL".as_ptr();
    (*m).type_ = modtype_t::mod_alias;
    super::xrs_modload_setfunctions(super::ANIMATE_MDL);
    (*m).num_surfaces = 1;
    (*m).submodelsurfaces_start = 0;
    (*m).submodelsurfaces_end = 1;
    let mut data = Pieces(super::alloc(total(&[(1, size_of::<msurface_s>() + 4)])?));
    (*m).data_surfaces = data.take(1);
    (*m).modelsurfaces_sorted = data.take(1);

    let [numskins, skinwidth, skinheight, numverts, numtris, numframes, synctype] = [48, 52, 56, 60, 64, 68, 72].map(|o| h.le(o));
    for value in [numskins, skinwidth, skinheight, numverts, numtris, numframes] {
        bound(m, value, 65536);
    }
    bound(m, synctype, 2);
    (*m).numskins = numskins;
    (*m).numframes = numframes;
    (*m).synctype = if synctype == 0 { synctype_t::ST_SYNC } else { synctype_t::ST_RAND };
    (*m).effects = super::md3::model_effects(h.le(76));
    let s = &raw mut (*m).surfmesh;
    (*s).num_triangles = numtris;
    (*s).num_morphmdlframescale = h.le_floats(8);
    (*s).num_morphmdlframetranslate = h.le_floats(20);

    let mut c = Cursor { file, at: HEADER };
    skins.start = file.record(HEADER, 0)?.0.as_ptr();
    for _ in 0..numskins {
        let (count, _) = c.skins()?;
        c.records(count, skinwidth as usize * skinheight as usize)?;
        skins.count = skins.count.checked_add(count)?;
    }
    let stverts = c.records(numverts, 12)?;
    let triangles = c.records(numtris, 16)?;
    let frames = c;
    let mut poses = 0i32;
    for _ in 0..numframes {
        let (count, _) = c.frames()?;
        c.records(count, FRAME + 4 * numverts as usize)?;
        poses = poses.checked_add(count)?;
    }
    (*s).num_morphframes = poses;
    (*m).num_poses = poses;
    // a model without frames only crashes the C when it is used, and vertex 0 has to exist for bad indices
    if poses == 0 || (numverts == 0 && numtris > 0) {
        return None;
    }

    let scale = [(1.0 / skinwidth as f64) as f32, (1.0 / skinheight as f64) as f32];
    let sources = load_triangles(m, stverts, triangles, scale)?;
    load_frames(m, frames, numverts, &sources)?;
    (*s).isanimated = mesh::calculate_bounding_box(m);
    mesh::compile_morph_frames(m, areaweighting)?;
    Some(true)
}

/// Triangles and texcoords. A vertex on the seam of the skin counts twice, front and back, with different texcoords;
/// vertices that no triangle uses are left out. Returns the vertex in the file for each of the model.
unsafe fn load_triangles(m: *mut model_s, stverts: Records, triangles: Records, scale: [f32; 2]) -> Option<Vec<u32>> {
    let s = &raw mut (*m).surfmesh;
    let numverts = stverts.iter().len();
    (*s).data_element3i = super::alloc(total(&[((*s).num_triangles, 12)])?) as *mut c_int;
    let elements = super::slice_mut((*s).data_element3i as *mut [i32; 3], (*s).num_triangles);
    for (e, r) in elements.iter_mut().zip(triangles.iter()) {
        *e = [r.le(4), r.le(8), r.le(12)];
    }
    super::xrs_modload_validateelements((*s).data_element3i, core::ptr::null_mut(), (*s).num_triangles, 0, numverts as i32);
    let mut remap = vec![-1i32; numverts * 2];
    for (e, r) in elements.iter_mut().zip(triangles.iter()) {
        let back = r.le(0) == 0;
        for i in e {
            if back && stverts.at(*i as usize).le(0) != 0 {
                *i += numverts as i32;
            }
            remap[*i as usize] = 0;
        }
    }
    let used = remap.iter().filter(|&&r| r == 0).count();
    let mut sources = Vec::with_capacity(used);
    let mut texcoords = Vec::with_capacity(used);
    for (i, r) in remap.iter_mut().enumerate().filter(|(_, r)| **r == 0) {
        *r = sources.len() as i32;
        let (vertex, back) = if i < numverts { (i, false) } else { (i - numverts, true) };
        sources.push(vertex as u32);
        let v = stverts.at(vertex);
        let s = v.le(4) as f32 * scale[0];
        texcoords.push([if back { (s as f64 + 0.5) as f32 } else { s }, v.le(8) as f32 * scale[1]]);
    }
    elements.as_flattened_mut().iter_mut().for_each(|i| *i = remap[*i as usize]);

    (*s).num_vertices = used as i32;
    (*s).data_texcoordtexture2f = super::alloc(total(&[(used as i32, 8)])?) as *mut f32;
    super::slice_mut((*s).data_texcoordtexture2f as *mut [f32; 2], used as i32).copy_from_slice(&texcoords);
    if used <= 65536 {
        (*s).data_element3s = super::alloc(total(&[((*s).num_triangles, 6)])?) as *mut u16;
    }
    mesh::copy_elements(m);
    Some(sources)
}

/// Mod_MDL_LoadFrames: a scene for each frame or group
unsafe fn load_frames(m: *mut model_s, mut c: Cursor, numverts: i32, sources: &[u32]) -> Option<()> {
    let s = &raw mut (*m).surfmesh;
    let (numframes, n) = ((*m).numframes, (*s).num_vertices);
    (*m).animscenes = super::alloc(total(&[(numframes, size_of::<animscene_s>())])?) as *mut animscene_s;
    let vertices = super::product((*s).num_morphframes, n)?;
    (*s).data_morphmdlvertex = super::alloc(total(&[(vertices, size_of::<trivertx_s>())])?) as *mut trivertx_s;
    let mut out = super::slice_mut((*s).data_morphmdlvertex, vertices);
    let mut pose = 0;
    for f in 0..numframes {
        let (count, interval) = c.frames()?;
        let mut interval = interval.unwrap_or(0.1);
        if interval < 0.01 {
            super::xrs_modload_printf(c"%s has an invalid interval %f, changing to 0.1\n".as_ptr(), name(m), interval as f64);
            interval = 0.1;
        }
        // named after its first frame
        let scene = (*m).animscenes.add(f as usize);
        let first = c.file.record(c.at, FRAME)?;
        super::xrs_modload_strlcpy(&raw mut (*scene).name as *mut c_char, first.ptr(8), 32, c"Mod_MDL_LoadFrames".as_ptr());
        super::single_scene(scene, pose);
        (*scene).framecount = count;
        (*scene).framerate = 1.0 / interval;
        for _ in 0..count {
            c.record(FRAME)?;
            let frame;
            (frame, out) = out.split_at_mut(n as usize);
            gather(frame, sources, c.records(numverts, 4)?);
        }
        pose += count;
    }
    Some(())
}

/// Mod_IDP0_Load up to the skins. Returns where they start in the file, and how many images they have.
///
/// # Safety
/// as xrs_modload_iqm, and `startskins` and `totalskins` writable
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_mdl(
    m: *mut model_s,
    buffer: *const u8,
    bufferend: *const u8,
    areaweighting: bool,
    startskins: *mut *const u8,
    totalskins: *mut c_int,
) -> bool {
    let mut skins = Skins { start: core::ptr::null(), count: 0 };
    let loaded = match File::new(buffer, bufferend) {
        Some(file) => load(m, file, areaweighting, &mut skins),
        None => None,
    };
    *startskins = skins.start;
    *totalskins = skins.count;
    super::finish(m, loaded)
}
