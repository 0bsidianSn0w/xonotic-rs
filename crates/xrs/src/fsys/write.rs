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

//! Writing files.

use super::engine::*;
use super::open::{xrs_fs_close, xrs_fs_openrealfile};
use super::types::*;
use core::ffi::{c_char, c_uint, c_void};

/// FS_CreatePath: makes the directories on the way to a file. The path is changed for a while.
///
/// # Safety
/// `path` NUL-terminated, not empty, writable.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_createpath(path: *mut c_char) {
    let mut p = path.add(1);
    while *p != 0 {
        if matches!(*p as u8, b'/' | b'\\') {
            let separator = core::mem::replace(&mut *p, 0);
            xrs_fs_mkdir(path);
            *p = separator;
        }
        p = p.add(1);
    }
}

/// FS_Write: writes at the current position, returns how many bytes
///
/// # Safety
/// `file` open, `data` valid for `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_write(file: *mut QFile, data: *const c_void, size: usize) -> i64 {
    /// 1 GB, so that every system can count it
    const CHUNK: i64 = 1 << 30;
    let f = &mut *file;
    // the system is further than what was read from the buffer
    if f.buff_ind != f.buff_len && xrs_fs_fd_seek(f.handle, f.buff_ind - f.buff_len, SEEK_CUR) == -1 {
        Con_Printf(c"^3WARNING: could not seek in %s.\n".as_ptr(), f.filename);
    }
    f.purge();
    let mut written = 0;
    while written < size as i64 {
        let chunk = (size as i64 - written).min(CHUNK);
        let result = xrs_fs_fd_write(f.handle, data.add(written as usize), chunk as usize);
        written += result.max(0);
        if result != chunk {
            break;
        }
    }
    f.position = xrs_fs_fd_seek(f.handle, 0, SEEK_CUR);
    f.real_length = f.real_length.max(f.position);
    written
}

/// FS_WriteFileInBlocks: writes a file in the game directory. False if it can't be opened.
///
/// # Safety
/// `name` NUL-terminated, `data` and `sizes` have `count` elements, each block is valid for its size.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_writefileinblocks(name: *const c_char, data: *const *const c_void, sizes: *const i64, count: usize) -> bool {
    let file = xrs_fs_openrealfile(name, c"wb".as_ptr(), false);
    if file.is_null() {
        Con_Printf(c"FS_WriteFile: failed on %s\n".as_ptr(), name);
        return false;
    }
    let total = (0..count).fold(0i64, |sum, i| sum.wrapping_add(*sizes.add(i)));
    Con_DPrintf(c"FS_WriteFile: %s (%u bytes)\n".as_ptr(), name, total as c_uint);
    for i in 0..count {
        xrs_fs_write(file, *data.add(i), *sizes.add(i) as usize);
    }
    xrs_fs_close(file);
    true
}
