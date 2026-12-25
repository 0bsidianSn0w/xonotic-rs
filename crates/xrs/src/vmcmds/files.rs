// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_cmds.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! fgets, and lines of files for buf_loadfile. A line ends with \n, \r or \r\n.

use super::vm::*;
use crate::fsys::read::xrs_fs_getc;
use crate::fsys::types::{QFile, EOF, QFILE_FLAG_DATA};
use core::ffi::c_int;
use core::mem::MaybeUninit;

/// the longest line; what is behind that is skipped
const MAX_LINE: usize = TEXT - 1;

/// room for a line that isn't in one piece in the file's buffer
pub(super) struct Line(MaybeUninit<[u8; TEXT]>);

impl Line {
    #[inline(always)]
    pub fn new() -> Self {
        Line(MaybeUninit::uninit())
    }
}

/// the first \r or \n
#[inline(always)]
fn line_end(s: &[u8]) -> Option<usize> {
    const EVERY: u64 = 0x0101_0101_0101_0101;
    let has = |w: u64, c: u8| {
        let x = w ^ (EVERY * c as u64);
        x.wrapping_sub(EVERY) & !x & (EVERY << 7)
    };
    let mut i = 0;
    while let Some(w) = s.get(i..i + 8) {
        let w = u64::from_le_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]]);
        // (the lowest bit found is right, those above it may not be)
        let found = has(w, b'\n') | has(w, b'\r');
        if found != 0 {
            return Some(i + found.trailing_zeros() as usize / 8);
        }
        i += 8;
    }
    s[i..].iter().position(|c| matches!(c, b'\n' | b'\r')).map(|n| i + n)
}

/// The next line without its end, or None at the end of the file. The byte behind it can be written.
///
/// # Safety
/// `file` is open, `line` is not in use.
#[inline(always)]
pub(super) unsafe fn next_line<'a>(file: *mut QFile, line: &'a mut Line) -> Option<&'a [u8]> {
    let out = line.0.as_mut_ptr().cast::<u8>();
    let mut len = 0;
    let mut c;
    loop {
        let f = &mut *file;
        if f.ungetc == EOF && f.buff_ind < f.buff_len && f.flags & QFILE_FLAG_DATA == 0 {
            // what the file has read already
            let from = f.buff_ind as usize;
            let s = &f.buff[from..f.buff_len as usize];
            let end = line_end(s);
            let n = end.unwrap_or(s.len());
            let copied = n.min(MAX_LINE - len);
            core::ptr::copy_nonoverlapping(s.as_ptr(), out.add(len), copied);
            len += copied;
            f.buff_ind += n as i64;
        }
        // the line's end, or the first byte of the next piece
        c = xrs_fs_getc(file);
        if c == b'\r' as c_int || c == b'\n' as c_int || c < 0 {
            break;
        }
        if len < MAX_LINE {
            *out.add(len) = c as u8;
            len += 1;
        }
    }
    if c == b'\r' as c_int {
        c = xrs_fs_getc(file);
        // FS_UnGetc, which has room for one; the end of the file is put back as the byte 255, like in the C
        if c != b'\n' as c_int && (*file).ungetc == EOF {
            (*file).ungetc = c as u8 as c_int;
        }
    }
    (c >= 0 || len > 0).then(|| core::slice::from_raw_parts(out, len))
}

/// #112 string(float fhandle) fgets
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_vm_fgets(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_fgets", 1);
    let handle = vm.float_int(PARM0);
    vm.return_int(0);
    if handle < 0 || handle as usize >= (*prog).openfiles.len() {
        warning!(vm, c"VM_fgets: invalid file handle %i\n", handle);
        return;
    }
    let file = (*prog).openfiles[handle as usize].cast::<QFile>();
    if file.is_null() {
        warning!(vm, c"VM_fgets: no such file handle %i (or file has been closed)\n", handle);
        return;
    }
    let mut line = Line::new();
    let len = next_line(file, &mut line).map(|s| s.len());
    let text = line.0.as_mut_ptr().cast::<u8>();
    *text.add(len.unwrap_or(0)) = 0;
    if on(env().developer_extra) {
        (env().dprintf)(c"fgets: %s: %s\n".as_ptr(), (*prog).name, text);
    }
    if let Some(len) = len {
        vm.return_int(vm.tempstring(text.cast(), len));
    }
}
