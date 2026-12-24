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

//! The structs fs.c shares with this module (fs.c checks sizes and offsets), and the calls back into it.

use core::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

pub const MAX_QPATH: usize = 128;
/// PATH_MAX of the platform (fs.c checks it)
pub const MAX_OSPATH: usize = if cfg!(any(target_os = "linux", target_os = "android")) {
    4096
} else if cfg!(windows) {
    260
} else {
    1024
};

pub const PACKFILE_FLAG_TRUEOFFS: c_int = 1;
pub const PACKFILE_FLAG_DEFLATED: c_int = 2;
pub const PACKFILE_FLAG_SYMLINK: c_int = 4;

pub const QFILE_FLAG_PACKED: c_int = 1;
pub const QFILE_FLAG_DEFLATED: c_int = 2;
pub const QFILE_FLAG_DATA: c_int = 4;
pub const QFILE_FLAG_REMOVE: c_int = 8;

pub const FILE_BUFF_SIZE: usize = 2048;
pub const EOF: c_int = -1;
pub const SEEK_SET: c_int = 0;
pub const SEEK_CUR: c_int = 1;
pub const SEEK_END: c_int = 2;
pub const Z_OK: c_int = 0;
pub const Z_STREAM_END: c_int = 1;
pub const Z_STREAM_ERROR: c_int = -2;
pub const Z_DATA_ERROR: c_int = -3;
pub const Z_MEM_ERROR: c_int = -4;
pub const Z_BUF_ERROR: c_int = -5;

/// packfile_t
#[repr(C)]
pub struct PackFile {
    /// NUL-terminated, and zero from there on (lookup.rs compares whole words)
    pub name: [u8; MAX_QPATH],
    pub flags: c_int,
    pub offset: i64,
    pub packsize: i64,
    pub realsize: i64,
}

/// pack_t. `files` is followed in the same allocation by the hash table (see lookup.rs).
#[repr(C)]
pub struct Pack {
    pub filename: [u8; MAX_OSPATH],
    pub shortname: [u8; MAX_QPATH],
    pub handle: c_int,
    pub ignorecase: bool,
    pub numfiles: c_int,
    pub vpack: bool,
    pub dlcache: bool,
    pub files: *mut PackFile,
}

/// searchpath_t
#[repr(C)]
pub struct SearchPath {
    pub filename: [u8; MAX_OSPATH],
    pub pack: *mut Pack,
    pub next: *mut SearchPath,
}

/// z_stream
#[repr(C)]
pub struct ZStream {
    pub next_in: *const u8,
    pub avail_in: c_uint,
    pub total_in: c_ulong,
    pub next_out: *mut u8,
    pub avail_out: c_uint,
    pub total_out: c_ulong,
    pub msg: *mut c_char,
    pub state: *mut c_void,
    pub zalloc: *mut c_void,
    pub zfree: *mut c_void,
    pub opaque: *mut c_void,
    pub data_type: c_int,
    pub adler: c_ulong,
    pub reserved: c_ulong,
}

/// ztoolkit_t
#[repr(C)]
pub struct ZToolkit {
    pub zstream: ZStream,
    pub comp_length: usize,
    pub in_ind: usize,
    pub in_len: usize,
    pub in_position: usize,
    pub input: [u8; FILE_BUFF_SIZE],
}

/// qfile_t
#[repr(C)]
pub struct QFile {
    pub flags: c_int,
    pub handle: c_int,
    pub real_length: i64,
    pub position: i64,
    pub offset: i64,
    pub ungetc: c_int,
    pub buff_ind: i64,
    pub buff_len: i64,
    pub buff: [u8; FILE_BUFF_SIZE],
    pub ztk: *mut ZToolkit,
    pub data: *const u8,
    pub filename: *const c_char,
}

/// stringlist_t
#[repr(C)]
pub struct StringList {
    pub maxstrings: c_int,
    pub numstrings: c_int,
    pub strings: *mut *mut c_char,
}

/// fssearch_t
#[repr(C)]
pub struct FsSearch {
    pub numfilenames: c_int,
    pub filenames: *mut *mut c_char,
    pub filenamesbuffer: *mut c_char,
}

/// xrs_fs_alloc's pools
pub const POOL_FS: c_int = 0;
pub const POOL_ZONE: c_int = 1;

extern "C" {
    /// lseek
    pub fn xrs_fs_fd_seek(fd: c_int, offset: i64, whence: c_int) -> i64;
    /// ReadAll: the bytes read (less than `len` only at the end of the file), or negative
    pub fn xrs_fs_fd_read(fd: c_int, buf: *mut c_void, len: usize) -> i64;
    /// Mem_Alloc: zeroed, null for size 0
    pub fn xrs_fs_alloc(pool: c_int, size: usize) -> *mut c_void;
    pub fn xrs_fs_free(data: *mut c_void);
    /// inflate(&file->ztk->zstream, Z_SYNC_FLUSH)
    pub fn xrs_fs_inflate(file: *mut QFile) -> c_int;
    pub fn xrs_fs_inflatereset(file: *mut QFile);
    /// FS_FILETYPE_NONE 0, FILE 1, DIRECTORY 2
    pub fn FS_SysFileType(path: *const c_char) -> c_int;
    pub fn FS_SysFileExists(path: *const c_char) -> bool;
    pub fn listdirectory(list: *mut StringList, basepath: *const c_char, path: *const c_char);
}

/// the bytes of a C string field, up to its NUL
#[inline]
pub fn until_nul(s: &[u8]) -> &[u8] {
    &s[..s.iter().position(|&c| c == 0).unwrap_or(s.len())]
}

/// the same numbers as in fs.c
#[cfg(target_pointer_width = "64")]
const _: () = {
    use core::mem::offset_of;
    let path = MAX_OSPATH.next_multiple_of(8);
    assert!(size_of::<PackFile>() == 160 && offset_of!(PackFile, flags) == 128 && offset_of!(PackFile, offset) == 136);
    assert!(offset_of!(PackFile, packsize) == 144 && offset_of!(PackFile, realsize) == 152);
    assert!(offset_of!(Pack, shortname) == MAX_OSPATH && offset_of!(Pack, handle) == MAX_OSPATH + 128);
    assert!(offset_of!(Pack, ignorecase) == MAX_OSPATH + 132 && offset_of!(Pack, numfiles) == MAX_OSPATH + 136);
    assert!(offset_of!(Pack, vpack) == MAX_OSPATH + 140 && offset_of!(Pack, dlcache) == MAX_OSPATH + 141);
    assert!(offset_of!(Pack, files) == (MAX_OSPATH + 142).next_multiple_of(8) && size_of::<Pack>() == offset_of!(Pack, files) + 8);
    assert!(offset_of!(SearchPath, pack) == path && offset_of!(SearchPath, next) == path + 8 && size_of::<SearchPath>() == path + 16);
    let long = size_of::<c_ulong>() == 8;
    assert!(offset_of!(ZStream, avail_in) == 8 && offset_of!(ZStream, next_out) == if long { 24 } else { 16 });
    assert!(offset_of!(ZStream, avail_out) == if long { 32 } else { 24 } && size_of::<ZStream>() == if long { 112 } else { 88 });
    assert!(offset_of!(ZToolkit, comp_length) == size_of::<ZStream>() && offset_of!(ZToolkit, in_ind) == size_of::<ZStream>() + 8);
    assert!(offset_of!(ZToolkit, in_len) == size_of::<ZStream>() + 16 && offset_of!(ZToolkit, in_position) == size_of::<ZStream>() + 24);
    assert!(offset_of!(ZToolkit, input) == size_of::<ZStream>() + 32);
    assert!(size_of::<QFile>() == 2128 && offset_of!(QFile, handle) == 4 && offset_of!(QFile, real_length) == 8);
    assert!(offset_of!(QFile, position) == 16 && offset_of!(QFile, offset) == 24 && offset_of!(QFile, ungetc) == 32);
    assert!(offset_of!(QFile, buff_ind) == 40 && offset_of!(QFile, buff_len) == 48 && offset_of!(QFile, buff) == 56);
    assert!(offset_of!(QFile, ztk) == 2104 && offset_of!(QFile, data) == 2112 && offset_of!(QFile, filename) == 2120);
    assert!(size_of::<StringList>() == 16 && offset_of!(StringList, numstrings) == 4 && offset_of!(StringList, strings) == 8);
    assert!(size_of::<FsSearch>() == 24 && offset_of!(FsSearch, filenames) == 8 && offset_of!(FsSearch, filenamesbuffer) == 16);
};
