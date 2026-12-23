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

//! Word wrapping of console lines, remembered between frames. Wrapping measures every word, for FreeType fonts with a map
//! and a kerning lookup per character, and the C does it twice per line and frame: once to count and once to draw.
//!
//! The result depends on the text and on what `Key` holds. The text is named by the line's serial number: it never
//! changes while the line exists. A font only changes in LoadFont, which counts `FontEnv::generation` up; the character
//! maps a FreeType font loads on the way add characters and don't change widths. All else that the measuring reads (size,
//! video mode, virtual screen size, font cvars, utf8_enable) is in the key and compared by its bits.

use super::buffer::LineInfo;
use crate::sys::dp_font_t;
use crate::text::{xrs_com_wordwrap, xrs_draw_textwidth};
use core::ffi::{c_char, c_int, c_void};
use core::ptr::{addr_of_mut, null, null_mut};

/// xrs_confontenv_t of console.c. The floats are kept as their bits, to compare them exactly.
#[repr(C)]
#[derive(Clone, Copy, PartialEq)]
pub struct FontEnv {
    vidwidth: c_int,
    vidheight: c_int,
    conwidth: u32,
    conheight: u32,
    snapping: u32,
    kerning: c_int,
    disable_incmaps: c_int,
    utf8: c_int,
    generation: u32,
}
const _: () = assert!(core::mem::size_of::<FontEnv>() == 36);

/// where the text is shown; each has its own font, size and width, and its own memory
#[derive(Clone, Copy, PartialEq)]
pub enum Area {
    Console,
    Notify,
    Chat,
}

#[derive(Clone, Copy, PartialEq)]
struct Key {
    env: FontEnv,
    font: *const dp_font_t,
    ft2: *const c_void,
    size: u32,
    width: u32,
}

/// one line on the screen: a part of the text (whose length has the top bit set if it continues a line)
#[derive(Clone, Copy)]
struct Segment {
    start: u32,
    len: u32,
    width: f32,
}
const CONTINUED: u32 = 1 << 31;
/// lines that wrap into more than this are measured each time they are drawn
const SEGMENTS: usize = 10;

#[derive(Clone, Copy)]
#[repr(align(64))]
struct Entry {
    /// of the line, 0 if unused
    serial: u32,
    count: c_int,
    segments: [Segment; SEGMENTS],
}

/// consecutive lines have consecutive serial numbers, so this holds the last screenful of any size in use
const ENTRIES: usize = 256;
struct Cache {
    key: Key,
    continuation: f32,
    entries: [Entry; ENTRIES],
}
const EMPTY: Entry = Entry { serial: 0, count: 0, segments: [Segment { start: 0, len: 0, width: 0.0 }; SEGMENTS] };
const NO_ENV: FontEnv = FontEnv { vidwidth: 0, vidheight: 0, conwidth: 0, conheight: 0, snapping: 0, kerning: 0, disable_incmaps: 0, utf8: 0, generation: 0 };
const UNUSED: Cache = Cache { key: Key { env: NO_ENV, font: null(), ft2: null(), size: 0, width: 0 }, continuation: 0.0, entries: [EMPTY; ENTRIES] };
/// drawing holds con_mutex
static mut CACHES: [Cache; 3] = [UNUSED; 3];

extern "C" {
    /// the C's complaint about a negative width (not Con_Printf, which could print recursively)
    fn xrs_con_badwidth(width: f32);
}

/// How text is wrapped now
pub struct Wrap {
    cache: *mut Cache,
    pub font: *const dp_font_t,
    pub size: f32,
    pub width: f32,
    /// of the string in front of continued lines, in whole units
    continuation: f32,
}

/// the user data of the callbacks while a line is measured
struct Measure<'a, F> {
    wrap: &'a Wrap,
    /// a width was refused, which has to be reported again next time
    refused: bool,
    entry: Entry,
    start: *const c_char,
    each: F,
}

impl Wrap {
    /// `continuation` goes in front of continued lines; always the same string for the same area
    ///
    /// # Safety
    /// `font` is valid, `continuation` NUL-terminated, con_mutex held.
    pub unsafe fn new(area: Area, env: &FontEnv, font: *const dp_font_t, size: f32, width: f32, continuation: *const c_char) -> Wrap {
        let cache = (addr_of_mut!(CACHES) as *mut Cache).add(area as usize);
        let key = Key { env: *env, font, ft2: (*font).ft2 as *const c_void, size: size.to_bits(), width: width.to_bits() };
        if key != (*cache).key {
            for i in 0..ENTRIES {
                (*cache).entries[i].serial = 0;
            }
            (*cache).key = key;
            (*cache).continuation = if *continuation == 0 { 0.0 } else { crate::msg::write::c_int_f64(textwidth(font, size, continuation, 0) as f64) as f32 };
        }
        Wrap { cache, font, size, width, continuation: (*cache).continuation }
    }

    unsafe fn entry(&self, line: *const LineInfo) -> *mut Entry {
        addr_of_mut!((*self.cache).entries[(*line).serial as usize % ENTRIES])
    }

    /// how many lines on the screen the line takes
    ///
    /// # Safety
    /// `line` is a line of a console buffer, con_mutex held.
    pub unsafe fn count(&self, line: *const LineInfo) -> c_int {
        let e = self.entry(line);
        if (*e).serial == (*line).serial && (*e).serial != 0 {
            return (*e).count;
        }
        self.each(line, |_, _, _, _| ())
    }

    /// Calls `each` with the text, length and width of every line on the screen and whether it continues one, and
    /// returns how many there were
    ///
    /// # Safety
    /// As for `count`. `each` may print (and so delete the line).
    pub unsafe fn each<F: FnMut(*const c_char, usize, f32, bool)>(&self, line: *const LineInfo, mut each: F) -> c_int {
        let e = self.entry(line);
        let (start, len, serial) = ((*line).start as *const c_char, (*line).len, (*line).serial);
        if serial != 0 && (*e).serial == serial && (*e).count as usize <= SEGMENTS {
            let known = *e;
            for s in &known.segments[..known.count as usize] {
                each(start.add(s.start as usize), (s.len & !CONTINUED) as usize, s.width, s.len & CONTINUED != 0);
            }
            return known.count;
        }
        let mut m = Measure { wrap: self, refused: false, entry: EMPTY, start, each };
        let pass = addr_of_mut!(m) as *mut c_void;
        let count = xrs_com_wordwrap(start, len, self.continuation, self.width, word_width::<F>, pass, screen_line::<F>, pass);
        if serial != 0 && !m.refused {
            m.entry.serial = serial;
            *e = m.entry;
        }
        count
    }
}

/// DrawQ_TextWidth: of the whole string if `len` is 0
unsafe fn textwidth(font: *const dp_font_t, size: f32, text: *const c_char, mut len: usize) -> f32 {
    xrs_draw_textwidth(text, &mut len, size, size, 1.0, 1.0, null_mut(), false, font, 1000000000.0)
}

/// Con_WordWidthFunc
unsafe extern "C" fn word_width<F>(pass: *mut c_void, w: *const c_char, length: *mut usize, max_width: f32) -> f32 {
    let m = pass as *mut Measure<F>;
    let (font, size) = ((*m).wrap.font, (*m).wrap.size);
    if w.is_null() {
        size * (*font).maxwidth
    } else if max_width >= 0.0 {
        // negative: at least one character
        xrs_draw_textwidth(w, length, size, size, 1.0, 1.0, null_mut(), false, font, -max_width)
    } else if max_width == -1.0 {
        textwidth(font, size, w, *length)
    } else {
        (*m).refused = true;
        xrs_con_badwidth(max_width);
        0.0
    }
}

unsafe extern "C" fn screen_line<F: FnMut(*const c_char, usize, f32, bool)>(pass: *mut c_void, line: *const c_char, length: usize, width: f32, continued: bool) -> c_int {
    let m = pass as *mut Measure<F>;
    let e = addr_of_mut!((*m).entry);
    if ((*e).count as usize) < SEGMENTS {
        let start = (line as usize).wrapping_sub((*m).start as usize);
        (*e).segments[(*e).count as usize] = Segment { start: start as u32, len: length as u32 | if continued { CONTINUED } else { 0 }, width };
    }
    (*e).count += 1;
    ((*m).each)(line, length, width, continued);
    1
}
