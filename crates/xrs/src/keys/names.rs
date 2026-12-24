// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Blub\0, terencehill, David Knapp (Cloudwalk) and
// bones_was_here (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/keys.c of DarkPlaces; the original copyright and licence above carry over to this
// translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Key names to numbers and back. A key without a name is the lower case character it types, by its Unicode number.

use crate::utf8::{getnchar_macro, u8_fromchar};
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int};

pub const TAB: c_int = 9;
pub const ENTER: c_int = 13;
pub const ESCAPE: c_int = 27;
pub const BACKSPACE: c_int = 127;
pub const UPARROW: c_int = 128;
pub const DOWNARROW: c_int = 129;
pub const LEFTARROW: c_int = 130;
pub const RIGHTARROW: c_int = 131;
pub const ALT: c_int = 132;
pub const CTRL: c_int = 133;
pub const SHIFT: c_int = 134;
pub const F1: c_int = 135;
pub const F12: c_int = 146;
pub const INS: c_int = 147;
pub const DEL: c_int = 148;
pub const PGDN: c_int = 149;
pub const PGUP: c_int = 150;
pub const HOME: c_int = 151;
pub const END: c_int = 152;
pub const KP_0: c_int = 157;
pub const KP_9: c_int = 166;
pub const KP_PERIOD: c_int = 167;
pub const KP_DIVIDE: c_int = 168;
pub const KP_MINUS: c_int = 170;
pub const KP_PLUS: c_int = 171;
pub const KP_ENTER: c_int = 172;
pub const MWHEELUP: c_int = 515;
pub const MWHEELDOWN: c_int = 516;

/// a name, or `count` names that end with a number, from `first` on; the key numbers go up with it
struct Names {
    name: &'static str,
    key: u16,
    first: u16,
    count: u16,
}
const fn one(name: &'static str, key: u16) -> Names {
    Names { name, key, first: 0, count: 0 }
}
const fn many(name: &'static str, key: u16, first: u16, count: u16) -> Names {
    Names { name, key, first, count }
}

/// The keypad's keys have two names each; a key is shown by the first. ; " and \ mean something in a command.
#[rustfmt::skip]
static LIST: [Names; 92] = [
    one("TAB", 9), one("ENTER", 13), one("ESCAPE", 27), one("SPACE", 32), one("BACKSPACE", 127), one("UPARROW", 128),
    one("DOWNARROW", 129), one("LEFTARROW", 130), one("RIGHTARROW", 131), one("ALT", 132), one("CTRL", 133),
    one("SHIFT", 134), many("F", 135, 1, 12), one("INS", 147), one("DEL", 148), one("PGDN", 149), one("PGUP", 150),
    one("HOME", 151), one("END", 152), one("PAUSE", 153), one("NUMLOCK", 154), one("CAPSLOCK", 155),
    one("SCROLLOCK", 156), one("KP_INS", 157), one("KP_0", 157), one("KP_END", 158), one("KP_1", 158),
    one("KP_DOWNARROW", 159), one("KP_2", 159), one("KP_PGDN", 160), one("KP_3", 160), one("KP_LEFTARROW", 161),
    many("KP_", 161, 4, 2), one("KP_RIGHTARROW", 163), one("KP_6", 163), one("KP_HOME", 164), one("KP_7", 164),
    one("KP_UPARROW", 165), one("KP_8", 165), one("KP_PGUP", 166), one("KP_9", 166), one("KP_DEL", 167),
    one("KP_PERIOD", 167), one("KP_SLASH", 168), one("KP_DIVIDE", 168), one("KP_MULTIPLY", 169), one("KP_MINUS", 170),
    one("KP_PLUS", 171), one("KP_ENTER", 172), one("KP_EQUALS", 173), one("PRINTSCREEN", 174),
    many("MOUSE", 512, 1, 3), one("MWHEELUP", 515), one("MWHEELDOWN", 516), many("MOUSE", 517, 4, 13),
    many("JOY", 768, 1, 16), many("AUX", 784, 1, 32), one("X360_DPAD_UP", 816), one("X360_DPAD_DOWN", 817),
    one("X360_DPAD_LEFT", 818), one("X360_DPAD_RIGHT", 819), one("X360_START", 820), one("X360_BACK", 821),
    one("X360_LEFT_THUMB", 822), one("X360_RIGHT_THUMB", 823), one("X360_LEFT_SHOULDER", 824),
    one("X360_RIGHT_SHOULDER", 825), one("X360_A", 826), one("X360_B", 827), one("X360_X", 828), one("X360_Y", 829),
    one("X360_LEFT_TRIGGER", 830), one("X360_RIGHT_TRIGGER", 831), one("X360_LEFT_THUMB_UP", 832),
    one("X360_LEFT_THUMB_DOWN", 833), one("X360_LEFT_THUMB_LEFT", 834), one("X360_LEFT_THUMB_RIGHT", 835),
    one("X360_RIGHT_THUMB_UP", 836), one("X360_RIGHT_THUMB_DOWN", 837), one("X360_RIGHT_THUMB_LEFT", 838),
    one("X360_RIGHT_THUMB_RIGHT", 839), one("JOY_UP", 840), one("JOY_DOWN", 841), one("JOY_LEFT", 842),
    one("JOY_RIGHT", 843), one("SEMICOLON", 59), one("TILDE", 126), one("BACKQUOTE", 96), one("QUOTE", 34),
    one("APOSTROPHE", 39), one("BACKSLASH", 92), many("MIDINOTE", 896, 0, 128),
];
/// how many names that makes
const COUNT: usize = 291;
/// behind the highest key number with a name
const KEYS: usize = 1024;

/// a name with its terminator, and its length
#[derive(Clone, Copy)]
struct Name {
    text: [u8; 23],
    len: u8,
}
/// all names in order, and their keys
static NAMES: ([Name; COUNT], [u16; COUNT]) = {
    let mut names = [Name { text: [0; 23], len: 0 }; COUNT];
    let mut keys = [0; COUNT];
    let (mut n, mut i) = (0, 0);
    while i < LIST.len() {
        let from = &LIST[i];
        let mut k = 0;
        loop {
            let mut len = 0;
            while len < from.name.len() {
                names[n].text[len] = from.name.as_bytes()[len];
                len += 1;
            }
            if from.count > 0 {
                let number = from.first + k;
                let mut unit = 100;
                while unit > 0 {
                    if number >= unit || unit == 1 {
                        names[n].text[len] = b'0' + (number / unit % 10) as u8;
                        len += 1;
                    }
                    unit /= 10;
                }
            }
            names[n].len = len as u8;
            keys[n] = from.key + k;
            n += 1;
            k += 1;
            if k >= from.count {
                break;
            }
        }
        i += 1;
    }
    assert!(n == COUNT);
    (names, keys)
};
/// the first name of each key, plus one (0: none)
static BY_KEY: [u16; KEYS] = {
    let mut t = [0; KEYS];
    let mut i = COUNT;
    while i > 0 {
        t[NAMES.1[i - 1] as usize] = i as u16;
        i -= 1;
    }
    t
};

/// Key_StringToKeynum: the key with this name, or the lower case of a single character, or -1. A single byte above 127
/// is the key with that number, except for 255, which is -1 (what glibc's tolower makes of a negative char).
///
/// # Safety
/// `s` is null or NUL-terminated.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_from_string(s: *const c_char) -> c_int {
    if s.is_null() || *s == 0 {
        return -1;
    }
    if *s.add(1) == 0 {
        return match *s as u8 {
            255 => -1,
            c => c.to_ascii_lowercase() as c_int,
        };
    }
    let name = bytes(s);
    let found = NAMES.0.iter().position(|n| n.len as usize == name.len() && n.text[..name.len()].eq_ignore_ascii_case(name));
    if let Some(i) = found {
        return NAMES.1[i] as c_int;
    }
    // one character of several bytes
    let mut end = s;
    let ch = getnchar_macro(s, &mut end, 3);
    if ch == 0 || *end != 0 {
        -1
    } else {
        ch as c_int
    }
}

/// Key_KeynumToString: a key's name or its character, which is written to `buf`
///
/// # Safety
/// `buf` holds `size` bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_key_to_string(key: c_int, buf: *mut c_char, size: usize) -> *const c_char {
    if key < 0 {
        return c"<KEY NOT FOUND>".as_ptr();
    }
    if let Some(&i @ 1..) = BY_KEY.get(key as usize) {
        return NAMES.0[i as usize - 1].text.as_ptr() as *const c_char;
    }
    if key > 32 {
        u8_fromchar(key as u32, buf, size);
        return buf;
    }
    c"<UNKNOWN KEYNUM>".as_ptr()
}
