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

//! What the port uses of the rest of the engine: the variables of fs.c, and small C functions for system calls, zlib,
//! allocation and the console.
//!
//! With the difftest feature most link to corexrs_* instead: tests/core_diff.rs has fs.c twice (the original and with
//! this port), each copy with an engine of its own.

use super::types::*;
use crate::sys::cvar_t;
pub use crate::sys::{Con_DPrintf, Con_Printf};
use core::ffi::{c_char, c_int, c_uint, c_void, CStr};
use core::ptr::copy_nonoverlapping;

/// MAX_GAMEDIRS
pub const MAX_GAMEDIRS: usize = 17;

/// gamedir_t
#[repr(C)]
pub struct GameDir {
    pub name: [c_char; MAX_OSPATH],
    pub description: [c_char; 8192],
}

unsafe extern "C" {
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_searchpaths")]
    pub static mut fs_searchpaths: *mut SearchPath;
    /// the archive in the engine's own file, or null
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_selfpack")]
    pub static mut fs_selfpack: *mut Pack;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_gamedir")]
    pub static mut fs_gamedir: [c_char; MAX_OSPATH];
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_basedir")]
    pub static mut fs_basedir: [c_char; MAX_OSPATH];
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_userdir")]
    pub static mut fs_userdir: [c_char; MAX_OSPATH];
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_numgamedirs")]
    pub static mut fs_numgamedirs: c_int;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_gamedirs")]
    pub static mut fs_gamedirs: [[c_char; MAX_QPATH]; MAX_GAMEDIRS];
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_all_gamedirs")]
    pub static mut fs_all_gamedirs: *mut GameDir;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_all_gamedirs_count")]
    pub static mut fs_all_gamedirs_count: c_int;
    /// its address says that a game directory is missing
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_checkgamedir_missing")]
    pub static mut fs_checkgamedir_missing: *const c_char;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_gamedirname1")]
    pub static mut gamedirname1: *const c_char;
    /// may be null or empty
    #[cfg_attr(feature = "difftest", link_name = "corexrs_gamedirname2")]
    pub static mut gamedirname2: *const c_char;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_con_linewidth")]
    pub static mut con_linewidth: c_int;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_unload_dlcache")]
    pub static mut fs_unload_dlcache: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_fs_empty_files_in_pack_mark_deletions")]
    pub static mut fs_empty_files_in_pack_mark_deletions: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_developer_extra")]
    pub static mut developer_extra: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_developer_loading")]
    pub static mut developer_loading: cvar_t;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_developer_loadfile")]
    pub static mut developer_loadfile: cvar_t;

    #[cfg_attr(feature = "difftest", link_name = "corexrs_Sys_Error")]
    pub fn Sys_Error(fmt: *const c_char, ...) -> !;
    /// always terminates; tells the terminal when it has to cut
    #[cfg_attr(feature = "difftest", link_name = "corexrs_dpsnprintf")]
    pub fn dpsnprintf(out: *mut c_char, size: usize, fmt: *const c_char, ...) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_dp__strlcpy")]
    fn dp__strlcpy(dst: *mut c_char, src: *const c_char, size: usize, func: *const c_char, line: c_uint) -> usize;

    // fs.c, only there for this port
    /// FS_SysOpenFiledesc: a file descriptor, or -1
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_fd_open")]
    pub fn xrs_fs_fd_open(path: *const c_char, mode: *const c_char, nonblocking: bool) -> c_int;
    /// not 0 if it failed
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_fd_close")]
    pub fn xrs_fs_fd_close(fd: c_int) -> c_int;
    /// dup, or -1
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_fd_dup")]
    pub fn xrs_fs_fd_dup(filename: *const c_char, fd: c_int) -> c_int;
    /// WriteAll: `len`, or negative
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_fd_write")]
    pub fn xrs_fs_fd_write(fd: c_int, data: *const c_void, len: usize) -> i64;
    /// FS_mkdir
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_mkdir")]
    pub fn xrs_fs_mkdir(path: *const c_char);
    /// takes or releases fs_mutex, if there is one
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_lock")]
    pub fn xrs_fs_lock(lock: bool);
    /// whether zlib is loaded
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_zlib_ready")]
    pub fn xrs_fs_zlib_ready() -> bool;
    /// inflateInit2 for data without a header; also for the stream of a file
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_inflateinit")]
    pub fn xrs_fs_inflateinit(stream: *mut ZStream) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_inflateend")]
    pub fn xrs_fs_inflateend(stream: *mut ZStream) -> c_int;
    /// inflate with Z_NO_FLUSH
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_inflatestream")]
    pub fn xrs_fs_inflatestream(stream: *mut ZStream) -> c_int;
    /// deflateInit2 for data without a header, -1 is the default level
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_deflateinit")]
    pub fn xrs_fs_deflateinit(stream: *mut ZStream, level: c_int) -> c_int;
    /// deflate with Z_FINISH
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_deflatestream")]
    pub fn xrs_fs_deflatestream(stream: *mut ZStream) -> c_int;
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_deflateend")]
    pub fn xrs_fs_deflateend(stream: *mut ZStream) -> c_int;
    /// Mem_Alloc: zeroed, null for 0 bytes
    #[cfg_attr(feature = "difftest", link_name = "corexrs_xrs_fs_poolalloc")]
    pub fn xrs_fs_poolalloc(pool: *mut c_void, size: usize) -> *mut c_void;
}

/// dp_strlcpy: copies as much as fits, and warns in the name of `func` if that isn't all
///
/// # Safety
/// `dst` has room for `size` > 0 bytes, `src` is NUL-terminated.
pub unsafe fn strlcpy(func: &CStr, dst: *mut c_char, src: *const c_char, size: usize) {
    dp__strlcpy(dst, src, size, func.as_ptr(), 0);
}

/// `dpsnprintf(out, size, "%s%s", a, b)`
///
/// # Safety
/// `out` has room for `size` > 0 bytes, `a` and `b` are NUL-terminated and not in it.
#[inline]
pub unsafe fn join(out: *mut c_char, size: usize, a: *const c_char, b: *const c_char) {
    let (alen, blen) = (CStr::from_ptr(a).count_bytes(), CStr::from_ptr(b).count_bytes());
    if alen + blen < size {
        copy_nonoverlapping(a, out, alen);
        copy_nonoverlapping(b, out.add(alen), blen + 1);
    } else {
        // cuts it, and says so
        dpsnprintf(out, size, c"%s%s".as_ptr(), a, b);
    }
}

/// strcasecmp(a, b) == 0
///
/// # Safety
/// Both are NUL-terminated.
#[inline]
pub unsafe fn same(a: *const c_char, b: *const c_char) -> bool {
    CStr::from_ptr(a).to_bytes().eq_ignore_ascii_case(CStr::from_ptr(b).to_bytes())
}
