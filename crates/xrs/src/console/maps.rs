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

//! The parts of GetMapList that don't read files: the format of a map from its first bytes, its title from the entities,
//! and what the names of the maps have in common.

use crate::msg::token::xrs_com_parsetoken_simple;
use crate::vmstr::bytes;
use core::ffi::{c_char, c_int, c_uint};
use std::io::Write;

extern "C" {
    /// developer_extra: prints a key and com_token
    fn xrs_con_mapkey(key: *const c_char);
}

/// Names the format of a map that starts with the 1024 bytes `head` in `desc` (64 bytes), and finds its entity text;
/// returns false if the format isn't known
///
/// # Safety
/// The pointers are valid for these sizes.
#[no_mangle]
pub unsafe extern "C" fn xrs_maps_format(head: *const u8, desc: *mut c_char, ofs: *mut c_int, len: *mut c_int) -> bool {
    let head = &*(head as *const [u8; 1024]);
    let int = |i: usize| i32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
    let version = int(4);
    // the entities are the first lump, behind the version, or behind magic and version
    let (name, number, lump) = match &head[..4] {
        b"IBSP" if (46..=48).contains(&version) => ("Q3BSP", Some(version), 8),
        b"IBSP" if version == 38 => ("Q2BSP", Some(version), 8),
        b"IBSP" => ("IBSP", Some(version), 0),
        [29, 0, 0, 0] => ("BSP29", None, 4),
        [30, 0, 0, 0] => ("BSPHL", None, 4),
        b"BSP2" => ("BSP2", None, 4),
        b"2PSB" => ("BSP2RMQe", None, 4),
        b"VBSP" => ("VBSP", Some(version), 8),
        _ => ("unknown", Some(int(0)), 0),
    };
    let mut out = &mut (&mut *(desc as *mut [u8; 64]))[..];
    // both fit
    let _ = match number {
        Some(n) => write!(out, "{name}{n}\0"),
        None => write!(out, "{name}\0"),
    };
    if lump != 0 {
        *ofs = int(lump);
        *len = int(lump + 4);
    }
    lump != 0
}

/// Looks for the "message" of the first entity in `data`; if there is one, `token` (com_token) holds it afterwards
///
/// # Safety
/// `data` is NUL-terminated, `token` and `token_len` are com_token and com_token_len.
#[no_mangle]
pub unsafe extern "C" fn xrs_maps_message(mut data: *const c_char, token: *mut c_char, token_len: *mut c_uint, developer_extra: bool) -> bool {
    let mut next = || xrs_com_parsetoken_simple(&mut data, false, false, true, token, token_len);
    let white = |c: &u8| matches!(*c, b' ' | b'\t' | b'\r' | b'\n');
    while next() {
        let word = bytes(token);
        match word.first() {
            Some(b'{') => continue,
            Some(b'}') => return false,
            _ => {}
        }
        // the first word of the key, at most 63 bytes
        let skip = word.iter().take_while(|c| white(c)).count();
        let mut key = [0u8; 64];
        for (to, c) in key[..63].iter_mut().zip(word[skip..].iter().take_while(|c| !white(c))) {
            *to = *c;
        }
        if !next() {
            return false;
        }
        if developer_extra {
            xrs_con_mapkey(key.as_ptr() as *const c_char);
        }
        if key.starts_with(b"message\0") {
            return true;
        }
    }
    false
}

/// Lengths of the names of the maps (maps/NAME.bsp) into `len`. Returns the C's idea of the shortest: a name that is
/// longer than all before it is not looked at.
///
/// # Safety
/// `files` has `count` file names, `len` as many bytes.
#[no_mangle]
pub unsafe extern "C" fn xrs_maps_lengths(files: *const *const c_char, count: c_int, len: *mut u8) -> c_int {
    let (mut min, mut max) = (666, 0);
    for i in 0..count as usize {
        let k = bytes(*files.add(i)).len() as c_int - 9;
        if max < k {
            max = k;
        } else if min > k {
            min = k;
        }
        *len.add(i) = k as u8;
    }
    min
}

/// How many characters of the maps' names agree, of which `typed` are known to; at most `min`. The names (behind maps/)
/// are terminated by now.
///
/// # Safety
/// `files` has `count` > 0 file names of more than 5 characters.
#[no_mangle]
pub unsafe extern "C" fn xrs_maps_common(files: *const *const c_char, count: c_int, typed: c_int, min: c_int) -> c_int {
    // a pattern typed by the user can be longer than the name it found: the C then reads behind it
    let at = |i: usize, p: usize| bytes((*files.add(i)).add(5)).get(p).copied().unwrap_or(0);
    let mut p = typed;
    while p < min {
        let c = at(0, p as usize);
        if c == 0 || (1..count as usize).any(|i| at(i, p as usize) != c) {
            break;
        }
        p += 1;
    }
    p
}
