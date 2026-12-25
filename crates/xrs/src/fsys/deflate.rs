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

//! FS_Deflate and FS_Inflate: raw deflate data in memory.

use super::engine::*;
use super::types::*;
use core::ffi::{c_int, c_uint, c_void};
use core::ptr::null_mut;

/// how much is inflated at once (what the message about broken data says depends on it)
const STEP: usize = 2048;

/// a copy in the engine's memory; null if there is nothing to copy
unsafe fn give(data: &[u8], pool: *mut c_void) -> *mut u8 {
    let out = xrs_fs_poolalloc(pool, data.len()) as *mut u8;
    if !out.is_null() {
        core::ptr::copy_nonoverlapping(data.as_ptr(), out, data.len());
    }
    out
}

/// FS_Deflate: null if it fails or doesn't make the data smaller
///
/// # Safety
/// `data` valid for `size` bytes, `deflated_size` valid, `pool` one of the engine's.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_deflate(data: *const u8, size: usize, deflated_size: *mut usize, level: c_int, pool: *mut c_void) -> *mut u8 {
    *deflated_size = 0;
    if !xrs_fs_zlib_ready() {
        return null_mut();
    }
    let mut stream: ZStream = core::mem::zeroed();
    if xrs_fs_deflateinit(&mut stream, level.max(-1)) != Z_OK {
        Con_Printf(c"FS_Deflate: deflate init error!\n".as_ptr());
        return null_mut();
    }
    if size == 0 {
        // the C's allocation of nothing
        Con_Printf(c"FS_Deflate: not enough memory in tempmempool!\n".as_ptr());
        xrs_fs_deflateend(&mut stream);
        return null_mut();
    }
    let mut buf: Vec<u8> = Vec::with_capacity(size);
    stream.next_in = data;
    stream.avail_in = size as c_uint;
    stream.next_out = buf.as_mut_ptr();
    stream.avail_out = size as c_uint;
    if xrs_fs_deflatestream(&mut stream) != Z_STREAM_END {
        Con_Printf(c"FS_Deflate: deflate failed!\n".as_ptr());
        xrs_fs_deflateend(&mut stream);
        return null_mut();
    }
    if xrs_fs_deflateend(&mut stream) != Z_OK {
        Con_Printf(c"FS_Deflate: deflateEnd failed\n".as_ptr());
        return null_mut();
    }
    let total = stream.total_out as usize;
    if total >= size {
        Con_Printf(c"FS_Deflate: deflate is useless on this data!\n".as_ptr());
        return null_mut();
    }
    buf.set_len(total);
    let out = give(&buf, pool);
    if out.is_null() {
        Con_Printf(c"FS_Deflate: not enough memory in target mempool!\n".as_ptr());
    } else {
        *deflated_size = total;
    }
    out
}

/// FS_Inflate: null if the data is broken or there is nothing in it
///
/// # Safety
/// As `xrs_fs_deflate`.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_inflatedata(data: *const u8, size: usize, inflated_size: *mut usize, pool: *mut c_void) -> *mut u8 {
    *inflated_size = 0;
    if !xrs_fs_zlib_ready() {
        return null_mut();
    }
    let mut stream: ZStream = core::mem::zeroed();
    if xrs_fs_inflateinit(&mut stream) != Z_OK {
        Con_Printf(c"FS_Inflate: inflate init error!\n".as_ptr());
        return null_mut();
    }
    stream.next_in = data;
    stream.avail_in = size as c_uint;
    // (the C copied everything for each 2 KB more)
    let mut buf: Vec<u8> = Vec::with_capacity(size.saturating_mul(4).clamp(STEP, 1 << 20));
    loop {
        // sizes are ints in the engine; the C's overflowed
        let room = buf.len() <= c_int::MAX as usize - STEP;
        let mut result = Z_MEM_ERROR;
        if room {
            buf.reserve(STEP);
            stream.next_out = buf.as_mut_ptr().add(buf.len());
            stream.avail_out = STEP as c_uint;
            result = xrs_fs_inflatestream(&mut stream);
        }
        let message = match result {
            Z_OK | Z_STREAM_END => {
                buf.set_len(buf.len() + STEP - stream.avail_out as usize);
                if result == Z_OK {
                    continue;
                }
                break;
            }
            Z_STREAM_ERROR => c"FS_Inflate: stream error!\n",
            Z_DATA_ERROR => c"FS_Inflate: data error!\n",
            Z_MEM_ERROR => c"FS_Inflate: mem error!\n",
            Z_BUF_ERROR => c"FS_Inflate: buf error!\n",
            _ => c"FS_Inflate: unknown error!\n",
        };
        Con_Printf(message.as_ptr());
        Con_Printf(c"Error after inflating %u bytes\n".as_ptr(), stream.total_in as c_uint);
        xrs_fs_inflateend(&mut stream);
        return null_mut();
    }
    xrs_fs_inflateend(&mut stream);
    let out = give(&buf, pool);
    if out.is_null() {
        Con_Printf(c"FS_Inflate: not enough memory in target mempool!\n".as_ptr());
    } else {
        *inflated_size = buf.len();
    }
    out
}
