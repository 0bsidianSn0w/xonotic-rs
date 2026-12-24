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

//! Opening and closing files: on the disk, in archives (through the search path, following links), and data in memory.

use super::engine::*;
use super::lookup::xrs_fs_findfile;
use super::path::xrs_fs_checknastypath;
use super::read::xrs_fs_read;
use super::types::*;
use super::write::xrs_fs_createpath;
use core::ffi::{c_char, c_int, c_uint, CStr};
use core::mem::MaybeUninit;
use core::ptr::{addr_of, addr_of_mut, null, null_mut};

/// how many links may lead to one file
const MAX_LINKS: u32 = 16;

extern "C" {
    /// the C library's: deletes a file
    fn remove(path: *const c_char) -> c_int;
}

/// "true" or "false"
pub(super) fn truth(b: bool) -> *const c_char {
    if b { c"true" } else { c"false" }.as_ptr()
}

unsafe fn new_file(handle: c_int) -> *mut QFile {
    let file = xrs_fs_alloc(POOL_FS, size_of::<QFile>()) as *mut QFile;
    (*file).handle = handle;
    (*file).ungetc = EOF;
    file
}

/// FS_SysOpen
pub(super) unsafe fn sys_open(path: *const c_char, mode: *const c_char, nonblocking: bool) -> *mut QFile {
    let handle = xrs_fs_fd_open(path, mode, nonblocking);
    if handle == -1 {
        return null_mut();
    }
    let file = new_file(handle);
    let size = CStr::from_ptr(path).count_bytes() + 1;
    let name = xrs_fs_alloc(POOL_FS, size) as *mut c_char;
    core::ptr::copy_nonoverlapping(path, name, size);
    (*file).filename = name;
    (*file).real_length = xrs_fs_fd_seek(handle, 0, SEEK_END);
    if *mode as u8 == b'a' {
        (*file).position = (*file).real_length;
    } else {
        xrs_fs_fd_seek(handle, 0, SEEK_SET);
    }
    file
}

/// FS_SysOpen: opens a file on the disk, null if that fails
///
/// # Safety
/// `path` and `mode` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_sysopen(path: *const c_char, mode: *const c_char, nonblocking: bool) -> *mut QFile {
    sys_open(path, mode, nonblocking)
}

/// FS_OpenPackedFile: opens the file number `index` of an archive, with a handle of its own
unsafe fn open_packed(pack: *mut Pack, index: usize) -> *mut QFile {
    let entry = (*pack).files.add(index);
    if (*entry).flags & PACKFILE_FLAG_TRUEOFFS == 0 && !super::archive::xrs_fs_truefileoffset(entry, pack) {
        return null_mut();
    }
    let entry = &*entry;
    let (name, packname) = (entry.name.as_ptr() as *const c_char, addr_of!((*pack).filename) as *const c_char);
    let deflated = entry.flags & PACKFILE_FLAG_DEFLATED != 0;
    if deflated && !xrs_fs_zlib_ready() {
        Con_Printf(c"^3WARNING: can't open the compressed file %s\nYou need the Zlib DLL to use compressed files\n".as_ptr(), name);
        return null_mut();
    }
    // before the dup: both handles have one position
    if xrs_fs_fd_seek((*pack).handle, entry.offset, SEEK_SET) == -1 {
        Con_Printf(c"FS_OpenPackedFile: can't lseek to %s in %s (offset: %08x%08x)\n".as_ptr(), name, packname, (entry.offset >> 32) as c_uint, entry.offset as c_uint);
        return null_mut();
    }
    let handle = xrs_fs_fd_dup(packname, (*pack).handle);
    if handle == -1 {
        Con_Printf(c"FS_OpenPackedFile: can't dup package's handle (pack: %s)\n".as_ptr(), packname);
        return null_mut();
    }
    let file = new_file(handle);
    (*file).flags = QFILE_FLAG_PACKED;
    (*file).real_length = entry.realsize;
    (*file).offset = entry.offset;
    if deflated {
        let ztk = xrs_fs_alloc(POOL_FS, size_of::<ZToolkit>()) as *mut ZToolkit;
        (*ztk).comp_length = entry.packsize as usize;
        let stream = addr_of_mut!((*ztk).zstream);
        (*stream).next_in = addr_of!((*ztk).input) as _;
        if xrs_fs_inflateinit(stream) != Z_OK {
            Con_Printf(c"FS_OpenPackedFile: inflate init error (file: %s)\n".as_ptr(), name);
            xrs_fs_fd_close(handle);
            xrs_fs_free(ztk as _);
            xrs_fs_free(file as _);
            return null_mut();
        }
        (*stream).next_out = addr_of_mut!((*file).buff) as _;
        (*stream).avail_out = FILE_BUFF_SIZE as c_uint;
        (*file).flags |= QFILE_FLAG_DEFLATED;
        (*file).ztk = ztk;
    }
    file
}

/// The path that a link to `target`, found at `name`, leads to. None if it is too long. Only a leading ../ goes up,
/// and not above the top.
fn follow(name: &[u8], target: &[u8]) -> Option<[u8; MAX_QPATH]> {
    // the slash behind the directory the link is relative to; 0: the top
    let mut slash = name.iter().rposition(|&c| c == b'/').unwrap_or(0);
    let mut rest = target;
    while let Some(r) = rest.strip_prefix(b"../") {
        rest = r;
        slash = name[..slash].iter().rposition(|&c| c == b'/').unwrap_or(0);
    }
    let dir = if slash == 0 { &[] } else { &name[..slash + 1] };
    let mut path = [0; MAX_QPATH];
    if dir.len() + rest.len() >= MAX_QPATH {
        return None;
    }
    path[..dir.len()].copy_from_slice(dir);
    path[dir.len()..dir.len() + rest.len()].copy_from_slice(rest);
    Some(path)
}

/// FS_OpenReadFile: the first file of the search path with this name
unsafe fn open_read(mut name: *const c_char, quiet: bool, nonblocking: bool) -> *mut QFile {
    // where the last link led to
    let mut path;
    let mut links = 0;
    loop {
        let mut index = -1;
        let search = xrs_fs_findfile(fs_searchpaths, name, &mut index, null_mut(), fs_empty_files_in_pack_mark_deletions.integer != 0, !quiet && developer_extra.integer != 0);
        if search.is_null() {
            return null_mut();
        }
        if index < 0 {
            let mut full = MaybeUninit::<[c_char; MAX_OSPATH]>::uninit();
            let full = full.as_mut_ptr() as *mut c_char;
            join(full, MAX_OSPATH, addr_of!((*search).filename) as _, name);
            return sys_open(full, c"rb".as_ptr(), nonblocking);
        }
        let file = open_packed_unless_deep((*search).pack, index as usize, name, links);
        if file.is_null() || (*(*(*search).pack).files.add(index as usize)).flags & PACKFILE_FLAG_SYMLINK == 0 {
            return file;
        }

        // (links to directories aren't supported)
        let mut target = [0u8; MAX_QPATH];
        let count = xrs_fs_read(file, target.as_mut_ptr() as _, MAX_QPATH - 1);
        xrs_fs_close(file);
        if count < 0 {
            return null_mut();
        }
        let Some(next) = follow(CStr::from_ptr(name).to_bytes(), &target[..count as usize]) else {
            Con_DPrintf(c"symlink: too long path rejected\n".as_ptr());
            return null_mut();
        };
        if !quiet && developer_loading.integer != 0 {
            Con_DPrintf(c"symlink: %s -> %s\n".as_ptr(), name, next.as_ptr());
        }
        path = next;
        name = path.as_ptr() as _;
        if xrs_fs_checknastypath(name, false) != 0 {
            Con_DPrintf(c"symlink: nasty path %s rejected\n".as_ptr(), name);
            return null_mut();
        }
        links += 1;
    }
}

/// open_packed, but no link that is one too many
unsafe fn open_packed_unless_deep(pack: *mut Pack, index: usize, name: *const c_char, links: u32) -> *mut QFile {
    if links >= MAX_LINKS && (*(*pack).files.add(index)).flags & PACKFILE_FLAG_SYMLINK != 0 {
        Con_Printf(c"symlink: %s: too many levels of symbolic links\n".as_ptr(), name);
        return null_mut();
    }
    open_packed(pack, index)
}

/// FS_OpenVirtualFile: opens a file of the search path for reading
///
/// # Safety
/// `path` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_openvirtualfile(path: *const c_char, quiet: bool) -> *mut QFile {
    if xrs_fs_checknastypath(path, false) != 0 {
        Con_Printf(c"FS_OpenVirtualFile(\"%s\", %s): nasty filename rejected\n".as_ptr(), path, truth(quiet));
        return null_mut();
    }
    xrs_fs_lock(true);
    let file = open_read(path, quiet, false);
    xrs_fs_lock(false);
    file
}

/// FS_OpenRealFile: opens a file in the game directory that is written to. Makes the directories on the way if the
/// file is to be written.
///
/// # Safety
/// `path` and `mode` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_openrealfile(path: *const c_char, mode: *const c_char, quiet: bool) -> *mut QFile {
    if xrs_fs_checknastypath(path, false) != 0 {
        Con_Printf(c"FS_OpenRealFile(\"%s\", \"%s\", %s): nasty filename rejected\n".as_ptr(), path, mode, truth(quiet));
        return null_mut();
    }
    let mut real = [0 as c_char; MAX_OSPATH];
    dpsnprintf(real.as_mut_ptr(), MAX_OSPATH, c"%s/%s".as_ptr(), addr_of!(fs_gamedir) as *const c_char, path);
    let m = CStr::from_ptr(mode).to_bytes();
    if matches!(m.first(), Some(b'w' | b'a')) || m.contains(&b'+') {
        xrs_fs_createpath(real.as_mut_ptr());
    }
    sys_open(real.as_ptr(), mode, false)
}

/// FS_FileFromData: a file that reads from memory, which must outlive it
///
/// # Safety
/// `data` valid for `size` bytes until the file is closed.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_filefromdata(data: *const u8, size: usize) -> *mut QFile {
    let file = new_file(0);
    (*file).flags = QFILE_FLAG_DATA;
    (*file).real_length = size as i64;
    (*file).data = data;
    file
}

/// FS_Close: 0, or EOF if the system can't close it
///
/// # Safety
/// `file` open; it isn't any more after that.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_close(file: *mut QFile) -> c_int {
    let f = &mut *file;
    if f.flags & QFILE_FLAG_DATA == 0 {
        if xrs_fs_fd_close(f.handle) != 0 {
            return EOF;
        }
        if !f.filename.is_null() {
            if f.flags & QFILE_FLAG_REMOVE != 0 {
                // if that fails, someone else deleted it first
                remove(f.filename);
            }
            xrs_fs_free(f.filename as _);
        }
        if !f.ztk.is_null() {
            xrs_fs_inflateend(addr_of_mut!((*f.ztk).zstream));
            xrs_fs_free(f.ztk as _);
        }
    }
    xrs_fs_free(file as _);
    0
}

/// FS_FileType: what is at this place of the search path (FS_FILETYPE_*)
///
/// # Safety
/// `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_filetype(name: *const c_char) -> c_int {
    let search = xrs_fs_findfile(fs_searchpaths, name, null_mut(), null_mut(), fs_empty_files_in_pack_mark_deletions.integer != 0, false);
    if search.is_null() {
        return 0;
    }
    // (directories in archives aren't found)
    if !(*search).pack.is_null() && !(*(*search).pack).vpack {
        return 1;
    }
    let mut full = [0 as c_char; MAX_OSPATH];
    join(full.as_mut_ptr(), MAX_OSPATH, addr_of!((*search).filename) as _, name);
    FS_SysFileType(full.as_ptr())
}

/// FS_WhichPack: the short name of the archive a file is in, "" for a plain file, null if it isn't found
///
/// # Safety
/// `name` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_whichpack(name: *const c_char) -> *const c_char {
    let search = xrs_fs_findfile(fs_searchpaths, name, null_mut(), null_mut(), fs_empty_files_in_pack_mark_deletions.integer != 0, false);
    if search.is_null() {
        null()
    } else if (*search).pack.is_null() {
        c"".as_ptr()
    } else {
        addr_of!((*(*search).pack).shortname) as _
    }
}
