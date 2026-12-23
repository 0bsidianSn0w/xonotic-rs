// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and eihrul
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_alias.c and engine/model_alias.h of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Quake 3 models (MD3): Mod_IDP3_Load.

use super::file::{copy_floats, File, Record};
use super::{mesh, name, product, slice_mut, total, Loaded, Pieces};
use crate::sys::{aliastag_s, animscene_s, md3vertex_s, model_s, modtype_t, synctype_t};
use core::ffi::{c_char, c_int, CStr};
use core::mem::size_of;

const FUNCTION: &CStr = c"Mod_IDP3_Load";
const VERSION: i32 = 15;
/// md3modelheader_t
const HEADER: usize = 108;
/// md3mesh_t
const MESH: usize = 108;

/// one mesh: its header and where that is, as its lumps are relative to it
struct Mesh<'a> {
    r: Record<'a>,
    start: i64,
}

impl<'a> Mesh<'a> {
    fn at(file: File<'a>, start: i64) -> Option<Mesh<'a>> {
        Some(Mesh { r: file.record(start, MESH)?, start })
    }
    fn is_mesh(&self) -> bool {
        &self.r.0[..4] == b"IDP3"
    }
    fn num_vertices(&self) -> i32 {
        self.r.le(80)
    }
    fn num_triangles(&self) -> i32 {
        self.r.le(84)
    }
    /// where the lump begins whose offset is in the field at `field`
    fn lump(&self, field: usize) -> i64 {
        self.start + self.r.le(field) as i64
    }
    fn elements(&self) -> i64 {
        self.lump(88)
    }
    fn texcoords(&self) -> i64 {
        self.lump(96)
    }
    fn framevertices(&self) -> i64 {
        self.lump(100)
    }
    fn next(&self) -> i64 {
        self.lump(104)
    }
    /// the first shader's name
    fn shader(&self, file: File) -> Option<*const c_char> {
        if self.r.le(76) >= 1 {
            file.text(self.lump(92))
        } else {
            Some(c"".as_ptr())
        }
    }
}

unsafe fn load(m: *mut model_s, file: File, areaweighting: bool) -> Loaded {
    let h = file.record(0usize, HEADER)?;
    if &h.0[..4] != b"IDP3" {
        super::xrs_modload_error(c"%s is not a MD3 (IDP3) file".as_ptr(), name(m));
    }
    if h.le(4) != VERSION {
        super::xrs_modload_error(c"%s has wrong version number (%i should be %i)".as_ptr(), name(m), h.le(4), VERSION);
    }
    let skinfiles = super::load_skinfiles(m);
    (*m).modeldatatypestring = c"MD3".as_ptr();
    (*m).type_ = modtype_t::mod_alias;
    super::xrs_modload_setfunctions(super::ANIMATE_MD3);
    (*m).synctype = synctype_t::ST_RAND;
    (*m).effects = model_effects(h.le(72));
    (*m).numframes = h.le(76);
    (*m).num_surfaces = h.le(84);
    let frames = (*m).numframes;
    // (the C loads a model without frames, and crashes when it is used)
    if frames < 1 {
        return None;
    }

    (*m).skinscenes = super::alloc(total(&[((*m).numskins, size_of::<animscene_s>())])?) as *mut animscene_s;
    super::skin_scenes(m);

    let infos = file.records(h.le(92), frames, 56)?;
    (*m).animscenes = super::alloc(total(&[(frames, size_of::<animscene_s>())])?) as *mut animscene_s;
    for (i, r) in infos.iter().enumerate() {
        let scene = (*m).animscenes.add(i);
        super::xrs_modload_strlcpy(&raw mut (*scene).name as *mut c_char, r.ptr(40), 32, FUNCTION.as_ptr());
        super::single_scene(scene, i as i32);
    }

    (*m).num_tagframes = frames;
    (*m).num_tags = h.le(80);
    let tags = product(frames, (*m).num_tags)?;
    let records = file.records(h.le(96), tags, 112)?;
    (*m).data_tags = super::alloc(total(&[(tags, size_of::<aliastag_s>())])?) as *mut aliastag_s;
    for (i, r) in records.iter().enumerate() {
        let tag = (*m).data_tags.add(i);
        super::xrs_modload_strlcpy(&raw mut (*tag).name as *mut c_char, r.ptr(0), 64, FUNCTION.as_ptr());
        // the file has the origin before the rotation
        let (o, r) = (r.le_floats::<3>(64), r.le_floats::<9>(76));
        (*tag).matrixgl = [r[0], r[1], r[2], r[3], r[4], r[5], r[6], r[7], r[8], o[0], o[1], o[2]];
    }

    load_meshes(m, file, h.le(100) as i64, skinfiles)?;
    mesh::compile_morph_frames(m, areaweighting)?;
    (*m).surfmesh.isanimated = mesh::calculate_bounding_box(m);
    super::xrs_modload_freeskinfiles(skinfiles);
    super::xrs_modload_sortsurfaces();
    Some(true)
}

/// the model flags of the file as EF_ flags (MF_ROCKET becomes EF_ROCKET and so on)
pub fn model_effects(flags: i32) -> u32 {
    (flags as u32 & 255) << 24 | flags as u32 & 0x00ff_ff00
}

unsafe fn load_meshes(m: *mut model_s, file: File, start: i64, skinfiles: *mut core::ffi::c_void) -> Option<()> {
    let s = &raw mut (*m).surfmesh;
    let (frames, surfaces) = ((*m).numframes, (*m).num_surfaces);
    if surfaces < 0 {
        return None;
    }
    let (mut vertices, mut triangles) = (0i32, 0i32);
    let mut at = start;
    for _ in 0..surfaces {
        let mesh = Mesh::at(file, at)?;
        if !mesh.is_mesh() {
            super::xrs_modload_error(c"Mod_IDP3_Load: invalid mesh identifier (not IDP3)".as_ptr());
        }
        if mesh.r.le(72) != frames {
            super::xrs_modload_error(c"Mod_IDP3_Load: mesh numframes differs from header".as_ptr());
        }
        // all lumps are inside the file, before memory is allocated for them
        file.records(mesh.elements(), mesh.num_triangles(), 12)?;
        file.records(mesh.texcoords(), mesh.num_vertices(), 8)?;
        file.records(mesh.framevertices(), product(frames, mesh.num_vertices())?, 8)?;
        vertices = vertices.checked_add(mesh.num_vertices())?;
        triangles = triangles.checked_add(mesh.num_triangles())?;
        at = mesh.next();
    }

    super::count_surfaces(m)?;
    (*s).num_vertices = vertices;
    (*s).num_triangles = triangles;
    (*s).num_morphframes = frames;
    (*m).num_poses = frames;
    let shorts = if vertices <= 65536 { triangles } else { 0 };
    // in descending order of alignment
    let mut data = Pieces(super::alloc(total(&[(vertices, 8), (surfaces, 4), (triangles, 12), (shorts, 6)])?));
    (*s).data_texcoordtexture2f = data.take(vertices * 2);
    (*m).modelsurfaces_sorted = data.take(surfaces);
    (*s).data_element3i = data.take(triangles * 3);
    if vertices <= 65536 {
        (*s).data_element3s = data.take(triangles * 3);
    }
    (*m).data_surfaces = super::alloc_type(surfaces)?;
    (*m).data_textures = super::alloc_type((*m).num_textures)?;
    (*s).data_morphmd3vertex = super::alloc_type(product(vertices, frames)?)?;

    let (mut firstvertex, mut firsttriangle) = (0, 0);
    let mut at = start;
    for i in 0..surfaces as usize {
        let mesh = Mesh::at(file, at)?;
        let (vertices, triangles) = (mesh.num_vertices(), mesh.num_triangles());
        super::has_vertices(m, firstvertex, vertices, triangles)?;
        *(*m).modelsurfaces_sorted.add(i) = i as c_int;
        let texture = (*m).data_textures.add(i);
        let surface = (*m).data_surfaces.add(i);
        (*surface).texture = texture;
        (*surface).num_firsttriangle = firsttriangle;
        (*surface).num_triangles = triangles;
        (*surface).num_firstvertex = firstvertex;
        (*surface).num_vertices = vertices;

        // null stays null
        let element3i = (*s).data_element3i.wrapping_add(firsttriangle as usize * 3);
        let element3s = if (*s).data_element3s.is_null() { (*s).data_element3s } else { (*s).data_element3s.add(firsttriangle as usize * 3) };
        for (o, w) in slice_mut(element3i, triangles * 3).iter_mut().zip(file.records(mesh.elements(), triangles, 12)?.words()) {
            *o = firstvertex.wrapping_add(i32::from_le_bytes(w));
        }
        if !element3s.is_null() {
            for (o, &e) in slice_mut(element3s, triangles * 3).iter_mut().zip(&*slice_mut(element3i, triangles * 3)) {
                *o = e as u16;
            }
        }
        copy_floats(file.records(mesh.texcoords(), vertices, 8)?, slice_mut((*s).data_texcoordtexture2f.wrapping_add(firstvertex as usize * 2), vertices * 2));
        let stride = vertices as usize * 8;
        let input = file.records(mesh.framevertices(), product(frames, vertices)?, 8)?.bytes();
        for j in 0..if stride > 0 { frames as usize } else { 0 } {
            let out = (*s).data_morphmd3vertex.add(firstvertex as usize + j * (*s).num_vertices as usize);
            for (o, v) in slice_mut(out, vertices).iter_mut().zip(input[j * stride..][..stride].chunks_exact(8)) {
                let v = Record(v);
                *o = md3vertex_s { origin: [v.le_short(0), v.le_short(2), v.le_short(4)], pitch: v.0[6], yaw: v.0[7] };
            }
        }

        super::xrs_modload_buildskins(texture, skinfiles, mesh.r.ptr(4), mesh.shader(file)?);
        super::xrs_modload_validateelements(element3i, element3s, triangles, firstvertex, vertices);
        firstvertex += vertices;
        firsttriangle += triangles;
        at = mesh.next();
    }
    Some(())
}

/// Mod_IDP3_Load up to the collision tree
///
/// # Safety
/// as xrs_modload_iqm
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_md3(m: *mut model_s, buffer: *const u8, bufferend: *const u8, areaweighting: bool) -> bool {
    let loaded = match File::new(buffer, bufferend) {
        Some(file) => load(m, file, areaweighting),
        None => None,
    };
    super::finish(m, loaded)
}
