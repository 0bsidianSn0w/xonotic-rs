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

//! Quake 2 models (MD2): Mod_IDP2_Load except its skins, which come in the middle.

use super::file::{File, Record};
use super::mdl::gather;
use super::{mesh, name, product, slice_mut, total, Loaded, Pieces};
use crate::sys::{animscene_s, model_s, modtype_t, msurface_s, synctype_t, trivertx_s};
use core::ffi::{c_char, c_int, CStr};
use core::mem::size_of;

const FUNCTION: &CStr = c"Mod_IDP2_Load";
const VERSION: i32 = 8;
/// md2_t
const HEADER: usize = 68;
/// md2frame_t
const FRAME: usize = 40;
const SKINNAME: i64 = 64;

// offsets in the header
const SKINWIDTH: usize = 8;
const SKINHEIGHT: usize = 12;
const NUM_SKINS: usize = 20;
const NUM_XYZ: usize = 24;
const NUM_ST: usize = 28;
const NUM_TRIS: usize = 32;
const NUM_FRAMES: usize = 40;
const OFS_SKINS: usize = 44;
const OFS_ST: usize = 48;
const OFS_TRIS: usize = 52;
const OFS_FRAMES: usize = 56;
const OFS_GLCMDS: usize = 60;
const OFS_END: usize = 64;

unsafe fn load_header(m: *mut model_s, file: File) -> Loaded {
    let h = file.record(0usize, HEADER)?;
    if h.le(4) != VERSION {
        super::xrs_modload_error(c"%s has wrong version number (%i should be %i)".as_ptr(), name(m), h.le(4), VERSION);
    }
    (*m).modeldatatypestring = c"MD2".as_ptr();
    (*m).type_ = modtype_t::mod_alias;
    super::xrs_modload_setfunctions(super::ANIMATE_MDL);
    let counts = [
        (NUM_TRIS, 1..=65536, c"%s has invalid number of triangles: %i"),
        (NUM_XYZ, 1..=65536, c"%s has invalid number of vertices: %i"),
        (NUM_FRAMES, 1..=65536, c"%s has invalid number of frames: %i"),
        (NUM_SKINS, 0..=256, c"%s has invalid number of skins: %i"),
    ];
    for (field, valid, message) in counts {
        if !valid.contains(&h.le(field)) {
            super::xrs_modload_error(message.as_ptr(), name(m), h.le(field));
        }
    }
    let inside = |field: usize| (1..h.le(OFS_END)).contains(&h.le(field));
    if (h.le(NUM_SKINS) >= 1 && !inside(OFS_SKINS)) || ![OFS_ST, OFS_TRIS, OFS_FRAMES, OFS_GLCMDS].into_iter().all(inside) {
        super::xrs_modload_error(c"%s is not a valid model".as_ptr(), name(m));
    }
    let (numskins, numtris, numframes) = (h.le(NUM_SKINS), h.le(NUM_TRIS), h.le(NUM_FRAMES));
    // the arrays are inside the file, before memory is allocated for them (the C loads the skins by their names)
    if numskins >= 1 {
        file.text(h.le(OFS_SKINS) as i64 + (numskins - 1) as i64 * SKINNAME)?;
    }
    file.records(h.le(OFS_TRIS), numtris, 12)?;
    file.records(h.le(OFS_FRAMES), numframes, FRAME + 4 * h.le(NUM_XYZ) as usize)?;

    (*m).numskins = numskins;
    (*m).numframes = numframes;
    (*m).num_poses = numframes;
    let s = &raw mut (*m).surfmesh;
    (*s).num_triangles = numtris;
    (*s).num_morphframes = numframes;
    (*m).num_surfaces = 1;
    (*m).submodelsurfaces_start = 0;
    (*m).submodelsurfaces_end = 1;
    let size = total(&[(1, size_of::<msurface_s>() + 4), (numframes, size_of::<animscene_s>() + 24), (numtris, 12)])?;
    let mut data = Pieces(super::alloc(size));
    (*m).data_surfaces = data.take(1);
    (*m).modelsurfaces_sorted = data.take(1);
    (*m).animscenes = data.take(numframes);
    (*s).data_morphmd2framesize6f = data.take(numframes * 6);
    (*s).data_element3i = data.take(numtris * 3);
    (*m).synctype = synctype_t::ST_RAND;
    Some(true)
}

/// the vertices of the model: pairs of a position and a texcoord, numbered as they first appear
struct Pairs {
    /// xyz << 16 | st
    pairs: Vec<u32>,
    /// pair number + 1, 0 is free; at most half full
    table: Vec<u32>,
}

impl Pairs {
    fn new(max: usize) -> Pairs {
        Pairs { pairs: Vec::new(), table: vec![0; (max * 2).next_power_of_two()] }
    }
    fn number(&mut self, xyz: i32, st: i32) -> i32 {
        let pair = (xyz as u32) << 16 | st as u32;
        let mask = self.table.len() - 1;
        let mut slot = (pair.wrapping_mul(0x9e37_79b1) >> 8) as usize & mask;
        loop {
            match self.table[slot] {
                0 => {
                    self.pairs.push(pair);
                    self.table[slot] = self.pairs.len() as u32;
                    return self.pairs.len() as i32 - 1;
                }
                n if self.pairs[n as usize - 1] == pair => return n as i32 - 1,
                _ => slot = (slot + 1) & mask,
            }
        }
    }
}

unsafe fn load_mesh(m: *mut model_s, file: File, areaweighting: bool) -> Loaded {
    let h = file.record(0usize, HEADER)?;
    let pairs = load_triangles(m, file, h)?;
    load_vertices(m, file, h, &pairs)?;
    let s = &raw mut (*m).surfmesh;
    (*s).isanimated = mesh::calculate_bounding_box(m);
    mesh::compile_morph_frames(m, areaweighting)?;
    Some(true)
}

unsafe fn load_triangles(m: *mut model_s, file: File, h: Record) -> Option<Vec<u32>> {
    let s = &raw mut (*m).surfmesh;
    let triangles = (*s).num_triangles;
    let mut pairs = Pairs::new(triangles as usize * 3);
    let out = slice_mut((*s).data_element3i as *mut [i32; 3], triangles);
    // an index out of range becomes 0, with a message
    let checked = |index: i16, count: i32, message: &CStr, triangle: usize| {
        let index = index as u16 as i32;
        if index < count {
            return index;
        }
        super::xrs_modload_printf(message.as_ptr(), name(m), index, triangle as c_int);
        0
    };
    for (i, (r, o)) in file.records(h.le(OFS_TRIS), triangles, 12)?.iter().zip(out).enumerate() {
        for (j, o) in o.iter_mut().enumerate() {
            let xyz = checked(r.le_short(2 * j), h.le(NUM_XYZ), c"%s has an invalid xyz index (%i) on triangle %i, resetting to 0\n", i);
            let st = checked(r.le_short(6 + 2 * j), h.le(NUM_ST), c"%s has an invalid st index (%i) on triangle %i, resetting to 0\n", i);
            *o = pairs.number(xyz, st);
        }
    }
    Some(pairs.pairs)
}

/// texcoords and frames
unsafe fn load_vertices(m: *mut model_s, file: File, h: Record, pairs: &[u32]) -> Option<()> {
    let s = &raw mut (*m).surfmesh;
    let (n, frames) = (pairs.len() as i32, (*s).num_morphframes);
    let (width, height) = (h.le(SKINWIDTH), h.le(SKINHEIGHT));
    let scale = [1.0 / width as f32, 1.0 / height as f32];
    (*s).num_vertices = n;
    let morphs = product(n, frames)?;
    let mut data = Pieces(super::alloc(total(&[(n, 8), (morphs, size_of::<trivertx_s>())])?));
    (*s).data_texcoordtexture2f = data.take(n * 2);
    (*s).data_morphmdlvertex = data.take(morphs);
    for (i, (o, &pair)) in slice_mut((*s).data_texcoordtexture2f as *mut [f32; 2], n).iter_mut().zip(pairs).enumerate() {
        let r = file.record(h.le(OFS_ST) as i64 + (pair & 0xffff) as i64 * 4, 4)?;
        let (mut x, mut y) = (r.le_short(0) as i32, r.le_short(2) as i32);
        if x < 0 || x >= width || y < 0 || y >= height {
            super::xrs_modload_printf(c"%s has an invalid skin coordinate (%i %i) on vert %i, changing to 0 0\n".as_ptr(), name(m), x, y, i as c_int);
            (x, y) = (0, 0);
        }
        *o = [x as f32 * scale[0], y as f32 * scale[1]];
    }
    if n <= 65536 {
        (*s).data_element3s = super::alloc(total(&[((*s).num_triangles, 6)])?) as *mut u16;
    }
    mesh::copy_elements(m);

    let sources: Vec<u32> = pairs.iter().map(|p| p >> 16).collect();
    let numxyz = h.le(NUM_XYZ);
    let size = FRAME + 4 * numxyz as usize;
    let start = h.le(OFS_FRAMES) as usize;
    let sizes = (*s).data_morphmd2framesize6f as *mut [f32; 6];
    for (i, out) in slice_mut((*s).data_morphmdlvertex, morphs).chunks_exact_mut(n as usize).enumerate() {
        let at = start + i * size;
        let r = file.record(at, FRAME)?;
        // scale and translation
        *sizes.add(i) = r.le_floats(0);
        gather(out, &sources, file.records(at + FRAME, numxyz, 4)?);
        let scene = (*m).animscenes.add(i);
        super::xrs_modload_strlcpy(&raw mut (*scene).name as *mut c_char, r.ptr(24), 32, FUNCTION.as_ptr());
        super::single_scene(scene, i as i32);
    }
    Some(())
}

/// Mod_IDP2_Load up to the skins
///
/// # Safety
/// as xrs_modload_iqm
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_md2_header(m: *mut model_s, buffer: *const u8, bufferend: *const u8) -> bool {
    let loaded = match File::new(buffer, bufferend) {
        Some(file) => load_header(m, file),
        None => None,
    };
    super::finish(m, loaded)
}

/// Mod_IDP2_Load from the skins to the collision tree
///
/// # Safety
/// xrs_modload_md2_header has accepted the same file for `m`
#[no_mangle]
pub unsafe extern "C" fn xrs_modload_md2_mesh(m: *mut model_s, buffer: *const u8, bufferend: *const u8, areaweighting: bool) -> bool {
    let loaded = match File::new(buffer, bufferend) {
        Some(file) => load_mesh(m, file, areaweighting),
        None => None,
    };
    super::finish(m, loaded)
}
