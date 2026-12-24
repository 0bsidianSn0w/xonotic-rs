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

//! The console commands path, dir, ls and which.

use super::engine::*;
use super::lookup::xrs_fs_findfile;
use super::search::xrs_fs_search;
use super::types::*;
use crate::cmdcvar::types::{CmdState, MAX_INPUTLINE};
use core::ffi::{c_char, c_int, CStr};
use core::ptr::{addr_of, null, null_mut};

/// FS_Path_f
///
/// # Safety
/// On the main thread.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_path_f() {
    Con_Printf(c"Current search path:\n".as_ptr());
    let mut path = fs_searchpaths;
    while !path.is_null() {
        let search = &*path;
        match search.pack.as_ref() {
            None => Con_Printf(c"%s\n".as_ptr(), search.filename.as_ptr()),
            Some(p) if p.vpack => Con_Printf(c"%sdir (virtual pack)\n".as_ptr(), p.filename.as_ptr()),
            Some(p) => Con_Printf(c"%s (%i files)\n".as_ptr(), p.filename.as_ptr(), p.numfiles),
        }
        path = search.next;
    }
}

/// prints names in columns of equal width, as many as fit into a line of the console
unsafe fn print_columns(names: &[*mut c_char]) -> bool {
    let names: Vec<&[u8]> = names.iter().map(|&n| CStr::from_ptr(n).to_bytes()).collect();
    // with the space between
    let width = names.iter().map(|n| n.len()).max().unwrap_or(0) + 1;
    let columns = con_linewidth / width as c_int;
    if columns < 2 {
        return false;
    }
    let mut line = Vec::new();
    for (i, row) in names.chunks(columns as usize).enumerate() {
        line.clear();
        for (k, name) in row.iter().enumerate() {
            line.extend_from_slice(name);
            // none behind the last of the line or of all
            if k + 1 < columns as usize && i * columns as usize + k + 1 < names.len() {
                line.resize(line.len() + width - name.len(), b' ');
            }
        }
        line.truncate(MAX_INPUTLINE - 1);
        line.push(0);
        Con_Printf(c"%s\n".as_ptr(), line.as_ptr());
    }
    true
}

/// FS_Dir_f and FS_Ls_f: lists the files that match a pattern
///
/// # Safety
/// `cmd` is an interpreter of the engine with a command in it.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_list_f(cmd: *const CmdState, oneperline: bool) {
    let cmd = &*cmd;
    if cmd.argc >= 3 {
        Con_Printf(c"usage:\n%s [path/pattern]\n".as_ptr(), if oneperline { c"dir" } else { c"ls" }.as_ptr());
        return;
    }
    let pattern = if cmd.argc == 2 { cmd.argv(1) } else { c"*".as_ptr() };
    let search = xrs_fs_search(fs_searchpaths, pattern, null(), false);
    if search.is_null() {
        Con_Printf(c"No files found.\n".as_ptr());
        return;
    }
    let names = core::slice::from_raw_parts((*search).filenames, (*search).numfilenames as usize);
    if oneperline || !print_columns(names) {
        for &name in names {
            Con_Printf(c"%s\n".as_ptr(), name);
        }
    }
    xrs_fs_free(search as _);
}

/// FS_Which_f: says where a file is
///
/// # Safety
/// As `xrs_fs_list_f`.
#[no_mangle]
pub unsafe extern "C" fn xrs_fs_which_f(cmd: *const CmdState) {
    let cmd = &*cmd;
    if cmd.argc != 2 {
        Con_Printf(c"usage:\n%s <file>\n".as_ptr(), cmd.argv(0));
        return;
    }
    let name = cmd.argv(1);
    let search = xrs_fs_findfile(fs_searchpaths, name, null_mut(), null_mut(), fs_empty_files_in_pack_mark_deletions.integer != 0, false);
    if search.is_null() {
        Con_Printf(c"%s isn't anywhere\n".as_ptr(), name);
        return;
    }
    match (*search).pack.as_ref() {
        Some(p) if p.vpack => Con_Printf(c"%s is in virtual package %sdir\n".as_ptr(), name, p.shortname.as_ptr()),
        Some(p) => Con_Printf(c"%s is in package %s\n".as_ptr(), name, p.shortname.as_ptr()),
        None => Con_Printf(c"%s is file %s%s\n".as_ptr(), name, addr_of!((*search).filename) as *const c_char, name),
    }
}
