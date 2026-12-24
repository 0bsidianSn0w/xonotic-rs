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

//! Game directories: which are there, which are in use.

use super::engine::*;
use super::open::{sys_open, xrs_fs_close};
use super::path::xrs_fs_checknastypath;
use super::read::xrs_fs_read;
use super::strlist::{xrs_stringlist_free, xrs_stringlist_sort};
use super::types::*;
use core::ffi::{c_char, c_int, CStr};
use core::ptr::{addr_of, addr_of_mut, null, null_mut};

/// the size of the buffer the C put paths together in here
const VABUF: usize = 1024;
const DESCRIPTION: usize = 8192;

/// what xrs_fs_checkgamedir returns points here
static mut INFO: [c_char; DESCRIPTION] = [0; DESCRIPTION];

const NO_STRINGS: StringList = StringList { maxstrings: 0, numstrings: 0, strings: null_mut() };

/// FS_SysCheckGameDir: reads the modinfo.txt of the directory `base``gamedir` to INFO, "" if it has none. False if
/// there is nothing in the directory.
unsafe fn read_info(base: *const c_char, gamedir: *const c_char) -> bool {
    let (mut dir, mut file) = ([0 as c_char; VABUF], [0 as c_char; VABUF]);
    dpsnprintf(dir.as_mut_ptr(), VABUF, c"%s%s/".as_ptr(), base, gamedir);
    let mut list = NO_STRINGS;
    listdirectory(&mut list, dir.as_ptr(), c"".as_ptr());
    let found = list.numstrings > 0;
    xrs_stringlist_free(&mut list);
    if !found {
        return false;
    }
    dpsnprintf(file.as_mut_ptr(), VABUF, c"%smodinfo.txt".as_ptr(), dir.as_ptr());
    let info = addr_of_mut!(INFO) as *mut c_char;
    let f = sys_open(file.as_ptr(), c"r".as_ptr(), false);
    let mut n = 0;
    if !f.is_null() {
        n = xrs_fs_read(f, info as _, DESCRIPTION - 1).max(0);
        xrs_fs_close(f);
    }
    *info.add(n as usize) = 0;
    true
}

/// FS_CheckGameDir: the description of a game directory (valid until the next call), "" if it has none,
/// fs_checkgamedir_missing if there is no such directory, or null if its name isn't allowed
///
/// # Safety
/// `gamedir` NUL-terminated. On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_checkgamedir(gamedir: *const c_char) -> *const c_char {
    if xrs_fs_checknastypath(gamedir, true) != 0 {
        return null();
    }
    let info = addr_of!(INFO) as *const c_char;
    let user = read_info(addr_of!(fs_userdir) as _, gamedir);
    if user && *info != 0 {
        return info;
    }
    if read_info(addr_of!(fs_basedir) as _, gamedir) {
        return info;
    }
    if user {
        c"".as_ptr()
    } else {
        fs_checkgamedir_missing
    }
}

/// FS_ListGameDirs: makes the list of all game directories that have a description
///
/// # Safety
/// On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_listgamedirs() {
    fs_all_gamedirs_count = 0;
    if !fs_all_gamedirs.is_null() {
        xrs_fs_free(fs_all_gamedirs as _);
        // (the C left it until the end)
        fs_all_gamedirs = null_mut();
    }
    let mut list = NO_STRINGS;
    let mut dir = [0 as c_char; VABUF];
    for base in [addr_of!(fs_basedir) as *const c_char, addr_of!(fs_userdir) as _] {
        dpsnprintf(dir.as_mut_ptr(), VABUF, c"%s/".as_ptr(), base);
        listdirectory(&mut list, dir.as_ptr(), c"".as_ptr());
    }
    xrs_stringlist_sort(&mut list, false);

    // the C went through them twice, to know how many there are before it allocates the list
    let names = if list.numstrings > 0 { core::slice::from_raw_parts(list.strings, list.numstrings as usize) } else { &[] };
    let mut found: Vec<(*const c_char, Box<CStr>)> = Vec::new();
    for (i, &name) in names.iter().enumerate() {
        if i > 0 && CStr::from_ptr(names[i - 1]) == CStr::from_ptr(name) {
            continue;
        }
        let info = xrs_fs_checkgamedir(name);
        if info.is_null() || info == fs_checkgamedir_missing || *info == 0 {
            continue;
        }
        found.push((name, CStr::from_ptr(info).into()));
    }
    fs_all_gamedirs = xrs_fs_alloc(POOL_FS, found.len() * size_of::<GameDir>()) as *mut GameDir;
    for (i, (name, info)) in found.iter().enumerate() {
        let entry = fs_all_gamedirs.add(i);
        strlcpy(c"FS_ListGameDirs", addr_of_mut!((*entry).name) as _, *name, MAX_OSPATH);
        strlcpy(c"FS_ListGameDirs", addr_of_mut!((*entry).description) as _, info.as_ptr(), DESCRIPTION);
    }
    fs_all_gamedirs_count = found.len() as c_int;
    xrs_stringlist_free(&mut list);
}

/// what xrs_fs_setgamedirs returns (addgamedirs_t)
const ALLGOOD: c_int = -1;
const FAILURE: c_int = 0;
const SUCCESS: c_int = 1;

/// An error is only its colour: in the C, the text belongs to the warning alone (`error ? CON_ERROR : CON_WARN "text"`).
macro_rules! complain {
    ($error:expr, $text:literal $(, $arg:expr)*) => {
        if $error {
            Con_Printf(c"^1".as_ptr() $(, $arg)*)
        } else {
            Con_Printf(concat!("^3", $text, "\0").as_ptr() as *const c_char $(, $arg)*)
        }
    };
}

/// FS_SetGameDirs: chooses the game directories: the game's own and those of the user, of equal ones the last.
///
/// # Safety
/// `gamedirs` has `count` NUL-terminated strings. On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_setgamedirs(count: c_int, gamedirs: *const *const c_char, failmissing: bool, abortonfail: bool) -> c_int {
    let mut dirs: [*const c_char; MAX_GAMEDIRS + 2] = [null(); MAX_GAMEDIRS + 2];
    dirs[0] = gamedirname1;
    let mut n = 1;
    if !gamedirname2.is_null() && *gamedirname2 != 0 {
        dirs[1] = gamedirname2;
        n = 2;
    }
    for &dir in &dirs[..n] {
        let info = xrs_fs_checkgamedir(dir);
        if info.is_null() {
            Sys_Error(c"BUG: nasty gamedir name \"%s\" in gamemode_info".as_ptr(), dir);
        }
        if info == fs_checkgamedir_missing && failmissing {
            complain!(abortonfail, "Base gamedir \"%s\" empty or not found!\n", dir);
            if abortonfail {
                return FAILURE;
            }
        }
    }

    for i in 0..count.max(0) as usize {
        if n >= dirs.len() {
            break;
        }
        let dir = *gamedirs.add(i);
        // the last of equal ones wins
        let mut j = 0;
        while j < n {
            if same(dirs[j], dir) {
                dirs.copy_within(j + 1..n, j);
                n -= 1;
            }
            j += 1;
        }
        let info = xrs_fs_checkgamedir(dir);
        if info.is_null() {
            complain!(abortonfail, "Nasty gamedir name \"%s\" rejected\n", dir);
        } else if info == fs_checkgamedir_missing && failmissing {
            complain!(abortonfail, "Gamedir \"%s\" empty or not found!\n", dir);
        } else {
            dirs[n] = dir;
            n += 1;
            continue;
        }
        if abortonfail {
            return FAILURE;
        }
    }

    let active = |i: usize| addr_of!(fs_gamedirs[i]) as *const c_char;
    if fs_numgamedirs as usize == n && (0..n).all(|i| same(active(i), dirs[i])) {
        return ALLGOOD;
    }
    if n > MAX_GAMEDIRS {
        complain!(abortonfail, "That is too many gamedirs (%i > %i)\n", n as c_int, MAX_GAMEDIRS as c_int);
        if abortonfail {
            return FAILURE;
        }
    }
    let n = n.min(MAX_GAMEDIRS);
    for (i, &dir) in dirs[..n].iter().enumerate() {
        strlcpy(c"FS_SetGameDirs", addr_of_mut!(fs_gamedirs[i]) as _, dir, MAX_QPATH);
    }
    fs_numgamedirs = n as c_int;
    SUCCESS
}
