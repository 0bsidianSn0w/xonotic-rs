// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, David Knapp (Cloudwalk) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/console.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The ring buffer of lines (ConBuffer_*), for the console and for the input history of keys.c. Text and line records are
//! both cyclic; the text of a line is contiguous. Lines follow each other without a terminator between them: a new line
//! starts on the terminator of the line before it.

use core::ffi::{c_char, c_int};
use core::ptr::addr_of_mut;

/// con_lineinfo_t of console.h (console.c checks the layout)
#[repr(C)]
pub struct LineInfo {
    pub start: *mut c_char,
    pub len: usize,
    pub mask: u32,
    pub addtime: f64,
    pub height: c_int,
    /// a number no other line has had: it stands for the text, which never changes while the line exists
    pub serial: u32,
}

/// conbuffer_t of console.h (console.c checks the layout)
#[repr(C)]
pub struct ConBuffer {
    pub active: bool,
    pub textsize: c_int,
    pub text: *mut c_char,
    pub maxlines: c_int,
    pub lines: *mut LineInfo,
    pub lines_first: c_int,
    pub lines_count: c_int,
}
#[cfg(target_pointer_width = "64")]
const _: () = assert!(core::mem::size_of::<LineInfo>() == 40 && core::mem::offset_of!(LineInfo, serial) == 36 && core::mem::size_of::<ConBuffer>() == 40);

static mut SERIAL: u32 = 0;

/// line `i` of the buffer, counted from the oldest (CONBUFFER_LINES)
///
/// # Safety
/// `b` is a valid buffer that has lines, 0 <= i <= maxlines.
#[inline]
pub unsafe fn line(b: *const ConBuffer, i: c_int) -> *mut LineInfo {
    let mut k = (*b).lines_first + i;
    if k >= (*b).maxlines {
        k -= (*b).maxlines;
    }
    (*b).lines.add(k as usize)
}

/// Shifts the times of all lines back when the clock went back (a new level)
///
/// # Safety
/// `b` is a valid buffer.
#[no_mangle]
pub unsafe extern "C" fn xrs_conbuffer_fixtimes(b: *mut ConBuffer, time: f64) {
    let count = (*b).lines_count;
    if count >= 1 {
        let diff = time - (*line(b, count - 1)).addtime;
        if diff < 0.0 {
            for i in 0..count {
                (*line(b, i)).addtime += diff;
            }
        }
    }
}

/// Deletes the oldest line
///
/// # Safety
/// `b` is a valid buffer.
#[no_mangle]
pub unsafe extern "C" fn xrs_conbuffer_deleteline(b: *mut ConBuffer) {
    if (*b).lines_count == 0 {
        return;
    }
    (*b).lines_count -= 1;
    (*b).lines_first = if (*b).lines_first + 1 >= (*b).maxlines { 0 } else { (*b).lines_first + 1 };
}

/// Deletes the newest line
///
/// # Safety
/// `b` is a valid buffer.
#[no_mangle]
pub unsafe extern "C" fn xrs_conbuffer_deletelastline(b: *mut ConBuffer) {
    if (*b).lines_count != 0 {
        (*b).lines_count -= 1;
    }
}

/// ConBuffer_BytesLeft: where `len` bytes fit without deleting a line
unsafe fn space(b: *const ConBuffer, len: isize) -> Option<*mut c_char> {
    let size = (*b).textsize as isize;
    if len > size {
        return None;
    }
    let text = (*b).text;
    if (*b).lines_count == 0 {
        return Some(text);
    }
    let first = (*line(b, 0)).start;
    let last = line(b, (*b).lines_count - 1);
    let end = (*last).start.add((*last).len);
    let (first_ofs, end_ofs) = (first.offset_from(text), end.offset_from(text));
    if first_ofs < end_ofs {
        // the used part is contiguous: behind it, or in front of it
        if len <= size - end_ofs {
            Some(end)
        } else if len <= first_ofs {
            Some(text)
        } else {
            None
        }
    } else if len <= first_ofs - end_ofs {
        Some(end)
    } else {
        None
    }
}

/// Appends a line, deleting old ones to make room. Of a line longer than the buffer only the end is kept.
///
/// # Safety
/// `b` is a valid buffer, `text` holds `len` bytes outside the buffer.
#[no_mangle]
pub unsafe extern "C" fn xrs_conbuffer_addline(b: *mut ConBuffer, mut text: *const c_char, len: c_int, mask: u32, time: f64) {
    // developer_memory 1 prints while the buffer is being freed at shutdown
    if !(*b).active {
        return;
    }
    let mut len = len.max(0);
    xrs_conbuffer_fixtimes(b, time);
    if len >= (*b).textsize {
        text = text.add((len - (*b).textsize + 1) as usize);
        len = (*b).textsize - 1;
    }
    let to = loop {
        if (*b).lines_count < (*b).maxlines {
            if let Some(p) = space(b, len as isize + 1) {
                break p;
            }
        }
        if (*b).lines_count == 0 {
            return; // a buffer without any room (the C never returns)
        }
        xrs_conbuffer_deleteline(b);
    };
    core::ptr::copy_nonoverlapping(text, to, len as usize);
    *to.add(len as usize) = 0;
    (*b).lines_count += 1;
    let serial = addr_of_mut!(SERIAL);
    *serial = (*serial).wrapping_add(1).max(1);
    // height: worked out when needed
    *line(b, (*b).lines_count - 1) = LineInfo { start: to, len: len as usize, mask, addtime: time, height: -1, serial: *serial };
}

/// The line before `start` (-1: the end) that has all bits of `must` and none of `mustnot`, or -1
///
/// # Safety
/// `b` is a valid buffer, `start` at most its number of lines.
#[no_mangle]
pub unsafe extern "C" fn xrs_conbuffer_findprevline(b: *const ConBuffer, must: u32, mustnot: u32, start: c_int) -> c_int {
    let mut i = if start == -1 { (*b).lines_count } else { start } - 1;
    while i >= 0 {
        if shown((*line(b, i)).mask, must, mustnot) {
            return i;
        }
        i -= 1;
    }
    -1
}

/// whether a line with this mask has all bits of `must` and none of `mustnot`
#[inline]
pub fn shown(mask: u32, must: u32, mustnot: u32) -> bool {
    mask & must == must && mask & mustnot == 0
}
