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

//! The search path: a list of directories and archives, those added last first. A directory's archives are searched
//! after its plain files. An archive can also be virtual: a directory whose name ends in .pk3dir or .dpkdir.

use super::archive::{xrs_fs_loadpak, xrs_fs_loadpk3};
use super::engine::*;
use super::lookup::xrs_fs_findfile;
use super::path::extension;
use super::strlist::{xrs_stringlist_free, xrs_stringlist_sort};
use super::types::*;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::{addr_of, addr_of_mut, null_mut};

/// the size of the buffer the C put paths together in here
const VABUF: usize = 1024;

/// a file that holds an archive
unsafe fn load(path: *const c_char, reader: unsafe fn(*const c_char, c_int) -> *mut Pack) -> *mut Pack {
    let fd = xrs_fs_fd_open(path, c"rb".as_ptr(), false);
    if fd == -1 {
        return null_mut();
    }
    let pack = reader(path, fd);
    if pack.is_null() {
        xrs_fs_fd_close(fd);
    }
    pack
}

/// FS_LoadPackVirtual
unsafe fn virtual_pack(dir: *const c_char) -> *mut Pack {
    let pack = xrs_fs_alloc(POOL_FS, size_of::<Pack>()) as *mut Pack;
    (*pack).vpack = true;
    strlcpy(c"FS_LoadPackVirtual", addr_of_mut!((*pack).filename) as _, dir, MAX_OSPATH);
    (*pack).handle = -1;
    (*pack).numfiles = -1;
    Con_DPrintf(c"Added packfile %s (virtual pack)\n".as_ptr(), dir);
    pack
}

/// the names an archive's extension can have, in any case
#[derive(PartialEq, Clone, Copy)]
enum Kind {
    Virtual,
    Pak,
    Pk3,
}

unsafe fn kind(path: *const c_char) -> Option<Kind> {
    let ext = extension(CStr::from_ptr(path).to_bytes());
    let is = |names: &[&[u8]]| names.iter().any(|n| ext.eq_ignore_ascii_case(n));
    if is(&[b"pak"]) {
        Some(Kind::Pak)
    } else if is(&[b"pk3", b"dpk", b"obb"]) {
        Some(Kind::Pk3) // (obb: Android's expansion files)
    } else if is(&[b"pk3dir", b"dpkdir"]) {
        Some(Kind::Virtual)
    } else {
        None
    }
}

/// cuts the "dir" off a name that ends in .pk3dir or .dpkdir
fn strip_dir(name: &mut [u8]) {
    let len = until_nul(name).len();
    if len >= 7 && [&b".pk3dir"[..], b".dpkdir"].iter().any(|e| name[len - 7..len].eq_ignore_ascii_case(e)) {
        name[len - 3] = 0;
    }
}

/// a new element in front of what `link` points to
unsafe fn insert(link: *mut *mut SearchPath) -> *mut SearchPath {
    let search = xrs_fs_alloc(POOL_FS, size_of::<SearchPath>()) as *mut SearchPath;
    (*search).next = *link;
    *link = search;
    search
}

unsafe fn free_pack(pack: *mut Pack) {
    if !(*pack).files.is_null() {
        xrs_fs_free((*pack).files as _);
    }
    xrs_fs_free(pack as _);
}

/// FS_AddPack_Fullpath: adds the archive at `path` (its type goes by the extension) to the front of the search path,
/// or behind the plain directories at its front. True if it is in the search path then; `already_loaded` says
/// whether it was before.
unsafe fn add_pack(path: *const c_char, shortname: *const c_char, already_loaded: Option<&mut bool>, keep_plain_dirs: bool, dlcache: bool) -> bool {
    let mut search = fs_searchpaths;
    while !search.is_null() && ((*search).pack.is_null() || !same(addr_of!((*(*search).pack).filename) as _, path)) {
        search = (*search).next;
    }
    let loaded = !search.is_null();
    if let Some(a) = already_loaded {
        *a = loaded;
    }
    if loaded {
        return true;
    }

    let pack = match kind(path) {
        Some(Kind::Virtual) => virtual_pack(path),
        Some(Kind::Pak) => load(path, |p, fd| xrs_fs_loadpak(p, fd)),
        Some(Kind::Pk3) => load(path, |p, fd| xrs_fs_loadpk3(p, fd, false)),
        None => {
            Con_Printf(c"\"%s\" does not have a pack extension\n".as_ptr(), path);
            null_mut()
        }
    };
    if pack.is_null() {
        Con_Printf(c"^1unable to load pak \"%s\"\n".as_ptr(), path);
        return false;
    }

    strlcpy(c"FS_AddPack_Fullpath", addr_of_mut!((*pack).shortname) as _, shortname, MAX_QPATH);
    let mut link = addr_of_mut!(fs_searchpaths);
    if keep_plain_dirs {
        while !(*link).is_null() && (**link).pack.is_null() {
            link = addr_of_mut!((**link).next);
        }
    }
    let search = insert(link);
    (*search).pack = pack;
    let pack = &mut *pack;
    pack.dlcache = dlcache;
    if pack.vpack {
        join(addr_of_mut!((*search).filename) as _, MAX_OSPATH, path, c"/".as_ptr());
        strip_dir(&mut pack.shortname);
        strip_dir(&mut pack.filename);
    }
    true
}

/// FS_AddPack: looks for the archive in the plain directories of the search path and adds it
///
/// # Safety
/// `pakfile` NUL-terminated, `already_loaded` null or valid.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_addpack(pakfile: *const c_char, already_loaded: *mut bool, keep_plain_dirs: bool, dlcache: bool) -> bool {
    let mut already_loaded = already_loaded.as_mut();
    if let Some(a) = &mut already_loaded {
        **a = false;
    }
    let search = xrs_fs_findfile(fs_searchpaths, pakfile, null_mut(), null_mut(), fs_empty_files_in_pack_mark_deletions.integer != 0, false);
    if search.is_null() || !(*search).pack.is_null() {
        Con_Printf(c"could not find pak \"%s\"\n".as_ptr(), pakfile);
        return false;
    }
    let mut path = [0 as c_char; MAX_OSPATH];
    join(path.as_mut_ptr(), MAX_OSPATH, addr_of!((*search).filename) as _, pakfile);
    add_pack(path.as_ptr(), pakfile, already_loaded, keep_plain_dirs, dlcache)
}

/// FS_AddGameDirectory: makes `dir` the one that is written to, and adds it to the front of the search path. Behind
/// it come its archives, the last by name first, pk3 before pak.
unsafe fn add_directory(dir: *const c_char) {
    strlcpy(c"FS_AddGameDirectory", addr_of_mut!(fs_gamedir) as _, dir, MAX_OSPATH);
    let dir_len = CStr::from_ptr(dir).count_bytes();

    let mut list = StringList { maxstrings: 0, numstrings: 0, strings: null_mut() };
    listdirectory(&mut list, c"".as_ptr(), dir);
    xrs_stringlist_sort(&mut list, false);
    for paks in [true, false] {
        for i in 0..list.numstrings.max(0) as usize {
            let path: *const c_char = *list.strings.add(i);
            if kind(path).is_some_and(|k| (k == Kind::Pak) == paks) {
                add_pack(path, path.add(dir_len), None, false, false);
            }
        }
    }
    xrs_stringlist_free(&mut list);

    let search = insert(addr_of_mut!(fs_searchpaths));
    strlcpy(c"FS_AddGameDirectory", addr_of_mut!((*search).filename) as _, dir, MAX_OSPATH);
}

/// FS_AddGameHierarchy: adds the game directory `dir` of the base directory, then the user's
///
/// # Safety
/// `dir` NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_addgamehierarchy(dir: *const c_char) {
    let mut path = [0 as c_char; VABUF];
    for base in [addr_of!(fs_basedir) as *const c_char, addr_of!(fs_userdir) as _] {
        if base == addr_of!(fs_userdir) as _ && *base == 0 {
            continue;
        }
        dpsnprintf(path.as_mut_ptr(), VABUF, c"%s%s/".as_ptr(), base, dir);
        add_directory(path.as_ptr());
    }
}

/// FS_AddSelfPack: adds the archive in the engine's own file, if there is one
///
/// # Safety
/// On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_addselfpack() {
    if !fs_selfpack.is_null() {
        (*insert(addr_of_mut!(fs_searchpaths))).pack = fs_selfpack;
    }
}

/// FS_ClearSearchPath: closes all archives but the engine's own. Files that are open have handles of their own.
///
/// # Safety
/// On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_clearsearchpath() {
    while !fs_searchpaths.is_null() {
        let search = fs_searchpaths;
        fs_searchpaths = (*search).next;
        let pack = (*search).pack;
        if !pack.is_null() && pack != fs_selfpack {
            if !(*pack).vpack {
                xrs_fs_fd_close((*pack).handle);
            }
            free_pack(pack);
        }
        xrs_fs_free(search as _);
    }
}

/// FS_UnloadPacks_dlcache: removes the archives that were downloaded for a server
///
/// # Safety
/// On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_unloaddlcache() {
    if fs_unload_dlcache.integer == 0 {
        return;
    }
    let mut link = addr_of_mut!(fs_searchpaths);
    while !(*link).is_null() {
        let search = *link;
        let pack = (*search).pack;
        if pack.is_null() || !(*pack).dlcache {
            link = addr_of_mut!((*search).next);
            continue;
        }
        Con_DPrintf(c"Unloading pack: %s\n".as_ptr(), addr_of!((*pack).shortname) as *const c_char);
        *link = (*search).next;
        if !(*pack).vpack {
            xrs_fs_fd_close((*pack).handle);
        }
        free_pack(pack);
        xrs_fs_free(search as _);
    }
}
