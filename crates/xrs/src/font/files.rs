// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Rudolf Polzer (divVerent), Wolfgang Bumiller (Blub\0) and Ashley Rose Hale (LadyHavoc)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/ft2.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! fontfilecache: a font file is loaded once, however many fonts and fallbacks use it.

use super::types::*;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_uint};
use core::ptr::null_mut;

struct File {
    data: *mut u8,
    size: i64,
    /// 0 for a free entry
    refcount: c_uint,
    path: [c_char; MAX_QPATH],
}

static FILES: MainThread<[File; 8]> = MainThread::new([const { File { data: null_mut(), size: 0, refcount: 0, path: [0; MAX_QPATH] } }; 8]);

/// The file at `path`, or null. Release it with `free_file`.
///
/// # Safety
/// `path` is NUL-terminated and shorter than MAX_QPATH.
pub unsafe fn load(path: *const c_char, size: &mut i64) -> *const u8 {
    let files = FILES.get();
    let name = bytes(path);
    if let Some(f) = files.iter_mut().find(|f| f.refcount > 0 && bytes(f.path.as_ptr()) == name) {
        *size = f.size;
        f.refcount += 1;
        return f.data;
    }
    let data = load_file(path, size);
    if !data.is_null() {
        // if there is no free entry the file isn't shared
        if let Some(f) = files.iter_mut().find(|f| f.refcount == 0) {
            copy_name(&mut f.path, path, c"fontfilecache_LoadFile");
            f.size = *size;
            f.data = data;
            f.refcount = 1;
        }
    }
    data
}

/// # Safety
/// `data` came from `load` and this user is done with it.
pub unsafe fn free_file(data: *const u8) {
    if let Some(f) = FILES.get().iter_mut().find(|f| f.refcount > 0 && f.data as *const u8 == data) {
        f.refcount -= 1;
        if f.refcount > 0 {
            return;
        }
        f.data = null_mut();
    }
    free(data as *mut u8);
}

/// # Safety
/// No font uses a file anymore.
pub unsafe fn free_all() {
    for f in FILES.get() {
        if f.refcount > 0 {
            free(f.data);
        }
        f.data = null_mut();
        f.refcount = 0;
    }
}
