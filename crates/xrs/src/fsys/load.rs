// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2003-2006 Mathieu Olivier
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), David Knapp (Cloudwalk) and Blub\0
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/fs.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Whole files in memory.

use super::engine::*;
use super::open::{sys_open, truth, xrs_fs_close, xrs_fs_openvirtualfile};
use super::read::xrs_fs_read;
use super::types::*;
use core::ffi::{c_char, c_int, c_uint, c_void};
use core::ptr::{addr_of_mut, null_mut};

/// how much compressed data is read at once
const CHUNK: usize = 65536;

/// Inflates a file that was just opened to `out`, in as few steps as possible: FS_Read goes 2 KB of compressed data at
/// a time, with two system calls each. True only if the data ends exactly where the file does. FS_Read gives the same
/// then; in all other cases it has to do it, as what it makes of broken data depends on its steps.
unsafe fn inflate_whole(file: *mut QFile, out: *mut u8, size: usize) -> bool {
    let ztk = (*file).ztk;
    let Ok(avail_out) = u32::try_from(size) else { return false };
    let mut left = (*ztk).comp_length;
    let mut offset = (*file).offset;
    let mut input: Vec<u8> = Vec::with_capacity(left.min(CHUNK));
    let stream = addr_of_mut!((*ztk).zstream);
    (*stream).next_out = out;
    (*stream).avail_out = avail_out;
    while left > 0 {
        let count = left.min(CHUNK);
        xrs_fs_fd_seek((*file).handle, offset, SEEK_SET);
        if xrs_fs_fd_read((*file).handle, input.as_mut_ptr() as _, count) != count as i64 {
            return false;
        }
        left -= count;
        offset += count as i64;
        (*stream).next_in = input.as_ptr();
        (*stream).avail_in = count as u32;
        match xrs_fs_inflate(file) {
            Z_STREAM_END => return (*stream).avail_out == 0,
            Z_OK if (*stream).avail_in == 0 => {}
            _ => return false,
        }
    }
    false
}

/// FS_LoadAndCloseQFile: all of a file with a 0 behind it, in memory of `pool`. Null if `file` is null or has no size.
unsafe fn load_and_close(file: *mut QFile, path: *const c_char, pool: *mut c_void, quiet: bool, size_out: *mut i64) -> *mut u8 {
    let mut data = null_mut();
    let mut size = 0;
    if !file.is_null() {
        size = (*file).real_length;
        if size < 0 {
            Con_Printf(c"FS_LoadFile(\"%s\", pool, %s, filesizepointer): trying to open a non-regular file\n".as_ptr(), path, truth(quiet));
            xrs_fs_close(file);
            return null_mut();
        }
        let bytes = size as usize;
        // zeroed
        data = xrs_fs_poolalloc(pool, bytes + 1) as *mut u8;
        let deflated = (*file).flags & QFILE_FLAG_DEFLATED != 0;
        if !(deflated && inflate_whole(file, data, bytes)) {
            if deflated {
                // as if nothing had happened
                core::ptr::write_bytes(data, 0, bytes);
                xrs_fs_inflatereset(file);
            }
            xrs_fs_read(file, data as _, bytes);
        }
        xrs_fs_close(file);
        if developer_loadfile.integer != 0 {
            Con_Printf(c"loaded file \"%s\" (%u bytes)\n".as_ptr(), path, size as c_uint);
        }
    }
    if !size_out.is_null() {
        *size_out = size;
    }
    data
}

/// FS_LoadFile: loads a file of the search path
///
/// # Safety
/// `path` NUL-terminated, `pool` one of the engine's, `size` null or valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_loadfile(path: *const c_char, pool: *mut c_void, quiet: bool, size: *mut i64) -> *mut u8 {
    load_and_close(xrs_fs_openvirtualfile(path, quiet), path, pool, quiet, size)
}

/// FS_SysLoadFile: loads a file from the disk
///
/// # Safety
/// As `xrs_fs_loadfile`.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_sysloadfile(path: *const c_char, pool: *mut c_void, quiet: bool, size: *mut i64) -> *mut u8 {
    load_and_close(sys_open(path, c"rb".as_ptr(), false), path, pool, quiet, size)
}

/// FS_CRCFile: the CRC of a file, or -1. `size` gets its size, 0 if there is none.
///
/// # Safety
/// `path` null or NUL-terminated, `size` null or valid, `pool` for the time being.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_crcfile(path: *const c_char, size: *mut usize, pool: *mut c_void) -> c_int {
    let mut bytes = 0i64;
    let data = if path.is_null() || *path == 0 { null_mut() } else { xrs_fs_loadfile(path, pool, true, &mut bytes) };
    let mut crc = -1;
    if !data.is_null() {
        crc = crate::msg::crc::crc_block(core::slice::from_raw_parts(data, bytes as usize)) as c_int;
        xrs_fs_free(data as _);
    } else {
        bytes = 0;
    }
    if !size.is_null() {
        *size = bytes as usize;
    }
    crc
}
