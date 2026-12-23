// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent) and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/model_brush.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the loaders share: the settings and engine functions they get from the C, errors, reading lumps, and the
//! header of the file.

use crate::sys::{colbrushf_s, colplanef_s, mempool_s, model_t, rtexture_s, texture_s};
use core::ffi::{c_char, c_int, c_uchar, c_uint, c_void, CStr};

/// lump_t
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Lump {
    pub fileofs: c_int,
    pub filelen: c_int,
}

/// how finely to divide curved surfaces: the r_subdivisions_* cvars, or mod_q3bsp_curves_subdivisions_* for collision
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Subdivisions {
    pub tolerance: f32,
    pub mintess: c_int,
    pub maxtess: c_int,
}

/// a function that takes printf arguments
pub type Print = unsafe extern "C" fn(*const c_char, ...);

/// xrs_q3loader_t of model_brush.c (which checks the layout): the model being loaded, the file, the cvars the loaders
/// look at, and the engine functions they call. Host_Error leaves by longjmp, so it is only called when no Rust frame
/// holds anything to drop (`Loader::run`).
#[repr(C)]
pub struct Loader {
    /// loadmodel
    pub model: *mut model_t,
    pub file: *const c_uchar,
    pub filesize: usize,
    /// for memory that is freed again (tempmempool)
    pub temppool: *mut mempool_s,
    /// mod_md3_sin (320 floats)
    pub sin: *const f32,
    /// r_texture_blanknormalmap
    pub blanknormalmap: *mut rtexture_s,

    pub host_error: Print,
    pub printf: Print,
    pub dprintf: Print,
    /// Mem_Alloc: zeroed; NULL for size 0; quits the engine if there is no memory
    pub alloc: unsafe extern "C" fn(*mut mempool_s, usize) -> *mut c_void,
    pub free: unsafe extern "C" fn(*mut c_void),
    /// Com_BlockChecksum (MD4)
    pub checksum: unsafe extern "C" fn(*mut c_void, c_int) -> c_uint,
    /// CL_KeepaliveMessage(false)
    pub keepalive: unsafe extern "C" fn(),
    /// Collision_NewBrushFromPlanes
    pub newbrush: unsafe extern "C" fn(*mut mempool_s, c_int, *const colplanef_s, c_int, c_int, *const texture_s, c_int) -> *mut colbrushf_s,
    /// Mod_AllocSurfMesh
    pub allocsurfmesh: unsafe extern "C" fn(*mut mempool_s, c_int, c_int, bool, bool),
    /// R_TextureWidth and R_TextureHeight
    pub texturesize: unsafe extern "C" fn(*mut rtexture_s, *mut c_int),
    /// uploads a lightmap (index, is it a deluxemap, width, height, BGRA pixels, which it may change)
    pub uploadlightmap: unsafe extern "C" fn(c_int, bool, c_int, c_int, *mut c_uchar) -> *mut rtexture_s,
    /// uploads the light grid (width, height, depth, RGBA pixels)
    pub uploadlightgrid: unsafe extern "C" fn(c_int, c_int, c_int, *const c_uchar) -> *mut rtexture_s,

    /// is there no client (then no light or textures are needed)
    pub dedicated: c_int,
    pub developer_extra: c_int,
    /// mod_q3bsp_sRGBlightmaps: light in the file is sRGB
    pub srgblightmaps: c_int,
    /// vid_sRGB without support for it in the renderer: colors are converted here
    pub srgbfallback: c_int,
    pub areaweighting: c_int,
    /// mod_q3bsp_lightmapmergepower
    pub mergepower: c_int,
    /// vid.maxtexturesize_2d
    pub maxtexturesize: c_int,
    pub lightgridtexture: c_int,
    /// a patch must have fewer control points
    pub maxpatchvertices: c_int,
    /// mod_recalculatenodeboxes
    pub recalculatenodeboxes: c_int,
    pub visual: Subdivisions,
    pub collision: Subdivisions,
}
const _: () = assert!(size_of::<usize>() != 8 || size_of::<Loader>() == 208 && core::mem::offset_of!(Loader, dedicated) == 144);

/// Host_Error of a loader: the format, and what goes in it
pub struct LoadError {
    format: &'static CStr,
    args: Args,
}

enum Args {
    ModelName,
    /// as many as the format has are used
    Ints([c_int; 4]),
}

pub type Result<T = ()> = core::result::Result<T, LoadError>;

/// an error about the whole map; the %s in the format is its name
pub fn map_error<T>(format: &'static CStr) -> Result<T> {
    Err(LoadError { format, args: Args::ModelName })
}

/// an error about up to four numbers
pub fn number_error<T, const N: usize>(format: &'static CStr, numbers: [c_int; N]) -> Result<T> {
    const { assert!(N <= 4) };
    let mut ints = [0; 4];
    ints[..N].copy_from_slice(&numbers);
    Err(LoadError { format, args: Args::Ints(ints) })
}

impl Loader {
    /// Runs a loader; if it fails, Host_Error, which doesn't return. The loader has dropped everything by then.
    #[inline]
    pub unsafe fn run(&self, load: impl FnOnce(&Self) -> Result) {
        let Err(e) = load(self) else { return };
        match e.args {
            Args::ModelName => (self.host_error)(e.format.as_ptr(), self.name()),
            Args::Ints([a, b, c, d]) => (self.host_error)(e.format.as_ptr(), a, b, c, d),
        }
    }

    /// the name of the map
    pub unsafe fn name(&self) -> *const c_char {
        (*self.model).name.as_ptr()
    }

    /// The bytes of a lump. xrs_q3load_header has checked all of them; one that is out of bounds after all is empty.
    pub unsafe fn lump(&self, lump: &Lump) -> &[u8] {
        let file = if self.file.is_null() { &[] } else { core::slice::from_raw_parts(self.file, self.filesize) };
        let (start, len) = (lump.fileofs as usize, lump.filelen.max(0) as usize);
        file.get(start..).and_then(|f| f.get(..len)).unwrap_or(&[])
    }

    /// The records of `N` bytes a lump consists of, or an error if it isn't a whole number of them.
    pub unsafe fn records<const N: usize>(&self, lump: &Lump, funnysize: &'static CStr) -> Result<&[[u8; N]]> {
        let (records, rest) = self.lump(lump).as_chunks::<N>();
        if rest.is_empty() { Ok(records) } else { map_error(funnysize) }
    }

    /// Zeroed memory for `count` `T` from the model's pool; NULL if `count` is 0.
    pub unsafe fn alloc<T>(&self, count: usize) -> *mut T {
        (self.alloc)((*self.model).mempool, count * size_of::<T>()) as *mut T
    }

    /// Memory as `alloc` that the loader frees again.
    pub unsafe fn alloc_temporary<T>(&self, count: usize) -> *mut T {
        (self.alloc)(self.temppool, count * size_of::<T>()) as *mut T
    }

    pub unsafe fn free<T>(&self, p: *mut T) {
        if !p.is_null() {
            (self.free)(p as *mut c_void);
        }
    }
}

/// `count` elements at `p`, which may be NULL if there are none (or if the map has none of them: then it's empty)
pub unsafe fn slice<'a, T>(p: *const T, count: c_int) -> &'a [T] {
    if p.is_null() || count <= 0 { &[] } else { core::slice::from_raw_parts(p, count as usize) }
}

/// as `slice`, to write
pub unsafe fn slice_mut<'a, T>(p: *mut T, count: c_int) -> &'a mut [T] {
    if p.is_null() || count <= 0 { &mut [] } else { core::slice::from_raw_parts_mut(p, count as usize) }
}

/// four bytes of a record
#[inline(always)]
fn word<const N: usize>(record: &[u8; N], offset: usize) -> [u8; 4] {
    [record[offset], record[offset + 1], record[offset + 2], record[offset + 3]]
}

/// LittleLong of a field
#[inline(always)]
pub fn int<const N: usize>(record: &[u8; N], offset: usize) -> c_int {
    c_int::from_le_bytes(word(record, offset))
}

/// LittleFloat of a field
#[inline(always)]
pub fn float<const N: usize>(record: &[u8; N], offset: usize) -> f32 {
    f32::from_le_bytes(word(record, offset))
}

/// is `first`, `first` + `count` a range within 0 to `limit`. The C adds in an int, so a huge count wraps around and
/// gets through; not here. A negative count is let through, as in the C: it means nothing.
#[inline(always)]
pub fn in_range(first: c_int, count: c_int, limit: c_int) -> bool {
    first >= 0 && first as i64 + count as i64 <= limit as i64
}

const LUMPS_MAX: usize = 18;
const LUMPS: usize = 17;
const HEADER_SIZE: usize = 8 + LUMPS_MAX * 8;
/// Quake 3, id Tech 3 games with 12 byte brush sides, Quake Live (one more lump)
const VERSION: c_int = 46;
const VERSION_IG: c_int = 48;
const VERSION_LIVE: c_int = 47;

const LUMP_ENTITIES: usize = 0;
const LUMP_LEAFS: usize = 4;
const LUMP_NODES: usize = 3;
const LUMP_PVS: usize = 16;

/// The version of the file, after checking that it has a whole header and a version we know.
///
/// # Safety
/// `loader` valid, with a valid model and file.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_version(loader: *const Loader, version: *mut c_int) {
    (*loader).run(|l| {
        let file = l.lump(&Lump { fileofs: 0, filelen: HEADER_SIZE as c_int });
        let Some(header) = file.first_chunk::<HEADER_SIZE>() else {
            return map_error(c"Mod_Q3BSP_Load: %s is smaller than its header");
        };
        *version = int(header, 4);
        if ![VERSION, VERSION_IG, VERSION_LIVE].contains(&*version) {
            // the format takes the name and two numbers, unlike all others
            (l.host_error)(c"Mod_Q3BSP_Load: %s has wrong version number (%i, should be %i)".as_ptr(), l.name(), *version, VERSION);
        }
        Ok(())
    })
}

/// Reads where the lumps are and checks that they are in the file, then computes the checksums of the map.
/// `lumps` gets all 18, but the last one is only checked if the file has it (its bytes may be something else then).
///
/// A negative offset or length, which the C lets through and then reads out of bounds, gives the error for a lump
/// outside of the file, except that an empty lump may be anywhere before the file (nothing is read from it).
///
/// # Safety
/// `loader` valid, xrs_q3load_version was called, `lumps` has room for 18.
#[no_mangle]
pub unsafe extern "C" fn xrs_q3load_header(loader: *const Loader, lumps: *mut Lump) {
    let lumps = &mut *(lumps as *mut [Lump; LUMPS_MAX]);
    (*loader).run(|l| {
        let file = l.lump(&Lump { fileofs: 0, filelen: HEADER_SIZE as c_int });
        let Some(header) = file.first_chunk::<HEADER_SIZE>() else {
            return map_error(c"Mod_Q3BSP_Load: %s is smaller than its header");
        };
        for (i, lump) in lumps.iter_mut().enumerate() {
            *lump = Lump { fileofs: int(header, 8 + i * 8), filelen: int(header, 12 + i * 8) };
        }
        let used = if int(header, 4) == VERSION_LIVE { LUMPS_MAX } else { LUMPS };
        for lump in &mut lumps[..used] {
            let (start, len) = (lump.fileofs as i64, lump.filelen as i64);
            if start > l.filesize as i64 || (start < 0 && len > 0) {
                return map_error(c"Mod_Q3BSP_Load: %s has a lump that starts outside the file!");
            }
            if start + len > l.filesize as i64 || len < 0 {
                return map_error(c"Mod_Q3BSP_Load: %s has a lump that ends outside the file!");
            }
            if start < 0 {
                lump.fileofs = 0;
            }
        }

        let brush = &raw mut (*l.model).brush;
        (*brush).qw_md4sum = 0;
        (*brush).qw_md4sum2 = 0;
        for (i, lump) in lumps[..used].iter().enumerate() {
            if i == LUMP_ENTITIES {
                continue;
            }
            // (the C computes the same checksum twice)
            let sum = (l.checksum)(l.file.add(lump.fileofs as usize) as *mut c_void, lump.filelen) as c_int;
            (*brush).qw_md4sum ^= sum;
            if i == LUMP_PVS || i == LUMP_LEAFS || i == LUMP_NODES {
                continue;
            }
            (*brush).qw_md4sum2 ^= sum;
            // this can take a while
            (l.keepalive)();
        }
        Ok(())
    })
}
