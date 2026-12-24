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

//! Loading and using maps in the older formats: Quake 1, Half-Life, BSP2 and 2PSB (`q1`), Quake 2 (`q2`) and OBJ
//! files used as maps (`obj`), and the functions that look things up in the BSP tree of any map (`hull`, `query`).
//! The Quake 3 loaders are in q3load, the visibility culling in vis, the light at a point in light, and the traces
//! through bounding interval hierarchies in bihtrace.
//!
//! The C keeps the order of loading, the function pointers of the model, and everything that needs the renderer or the
//! file system: textures, shaders, WAD, .lit and .wal files. Per lump, it calls a function here.
//!
//! Maps are downloaded from servers, so nothing in them is trusted. What makes the C read or write out of bounds is
//! an error here, or is ignored when a map can be used without it; the comments of the functions say which.

mod faces;
pub mod hull;
mod obj;
mod q1;
mod q2;
pub mod query;
mod submodels;
mod textures;
mod tree;

use crate::q3load::lump::{int, slice, slice_mut, Loader, Lump, Result};
use core::ffi::{c_int, c_void, CStr};

/// All bytes of the lump the loader was set up for (here, `Loader::file` isn't the whole file).
unsafe fn whole(l: &Loader) -> &[u8] {
    if l.file.is_null() { &[] } else { core::slice::from_raw_parts(l.file, l.filesize) }
}

/// The records of `N` bytes the lump consists of, or an error if it isn't a whole number of them.
unsafe fn records<'a, const N: usize>(l: &'a Loader, funnysize: &'static CStr) -> Result<&'a [[u8; N]]> {
    l.records::<N>(&Lump { fileofs: 0, filelen: l.filesize as c_int }, funnysize)
}

/// a short of a record
#[inline(always)]
fn short<const N: usize>(record: &[u8; N], offset: usize) -> c_int {
    i16::from_le_bytes([record[offset], record[offset + 1]]) as c_int
}

/// an unsigned short of a record
#[inline(always)]
fn ushort<const N: usize>(record: &[u8; N], offset: usize) -> c_int {
    u16::from_le_bytes([record[offset], record[offset + 1]]) as c_int
}

/// MSG_ReadLittleLong at a place in a lump: -1 behind the end
fn long_at(data: &[u8], offset: usize) -> c_int {
    data.get(offset..).and_then(|d| d.first_chunk::<4>()).map_or(-1, |b| int(b, 0))
}

/// Reads where the `count` lumps are from the table at `table`, checks that they are in the file, and computes the
/// checksums of the map: one of all but the entities (the first lump), and one that also leaves out those with a bit
/// in `unimportant`.
///
/// The C lets a negative size through; that's an error here.
///
/// # Safety
/// `loader` valid, for the whole file; `lumps` has room for `count`.
#[no_mangle]
pub unsafe extern "C" fn xrs_bsp_header(loader: *const Loader, lumps: *mut Lump, count: c_int, table: c_int, unimportant: u32, invalid: *const core::ffi::c_char) {
    (*loader).run(|l| {
        let file = whole(l);
        let lumps = slice_mut(lumps, count);
        for (i, lump) in lumps.iter_mut().enumerate() {
            let at = table as usize + i * 8;
            let (offset, size) = (long_at(file, at), long_at(file, at + 4));
            if offset < 0 || size < 0 || offset as i64 + size as i64 > file.len() as i64 {
                (l.host_error)(invalid, l.name(), i as c_int, offset, size, file.len() as c_int);
            }
            *lump = Lump { fileofs: offset, filelen: size };
        }
        let brush = &raw mut (*l.model).brush;
        ((*brush).qw_md4sum, (*brush).qw_md4sum2) = (0, 0);
        for (i, lump) in slice(lumps.as_ptr(), count).iter().enumerate().skip(1) {
            let sum = (l.checksum)(l.file.add(lump.fileofs as usize) as *mut c_void, lump.filelen) as c_int;
            (*brush).qw_md4sum ^= sum;
            if unimportant >> i & 1 == 0 {
                (*brush).qw_md4sum2 ^= sum;
            }
        }
        Ok(())
    })
}
