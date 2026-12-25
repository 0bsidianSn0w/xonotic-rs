// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/clvm_cmds.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the server sent: stats, players, and the messages for the program itself (ReadByte and so on).

use super::vm::*;
use crate::msg::buffer::take;
use crate::msg::read::{short, xrs_msg_read_angle, xrs_msg_read_bytes, xrs_msg_read_coord, xrs_msg_read_string};
use crate::sys::{scoreboard_t, sizebuf_t};
use core::ffi::{c_char, c_int, c_uint, CStr};
use core::ptr::null_mut;

/// MAX_CL_STATS
const MAX_STATS: c_int = 256;

/// one of cl.stats, by its number
#[inline(always)]
unsafe fn stat(i: c_int) -> *const c_int {
    (&raw const (*env().cl).stats).cast::<c_int>().offset(i as isize)
}

/// #330 float(float stnum) getstatf: the stat is a float
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_getstatf(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_getstatf", 1);
    let i = vm.float_int(PARM0);
    if !(0..MAX_STATS).contains(&i) {
        vm.return_float(0.0);
        warning!(vm, c"VM_CL_getstatf: index>=MAX_CL_STATS or index<0\n");
        return;
    }
    vm.return_int(*stat(i));
}

/// #331 float(float stnum[, float firstbit[, float bitcount]]) getstati: the stat is a whole number, or some bits of one
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_getstati(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_getstati", 1, 3);
    let i = vm.float_int(PARM0);
    if !(0..MAX_STATS).contains(&i) {
        vm.return_float(0.0);
        warning!(vm, c"VM_CL_getstati: index(%i) is >=MAX_CL_STATS(%i) or <0\n", i, MAX_STATS);
        return;
    }
    let mut value = *stat(i);
    if vm.argc() > 1 {
        let first = vm.float_int(PARM1);
        let count = if vm.argc() > 2 { vm.float_int(PARM2) } else { 1 };
        if count < 32 {
            // (numbers outside 0..31 are taken modulo 32, as the processor does for the C)
            value = value.wrapping_shr(first as u32) & 1i32.wrapping_shl(count as u32).wrapping_sub(1);
        }
    }
    vm.return_float(value as f32);
}

/// #332 string(float firststnum) getstats: four stats are the bytes of a text
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_getstats(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_getstats", 1);
    let i = vm.float_int(PARM0);
    if !(0..=MAX_STATS - 4).contains(&i) {
        vm.return_int(0);
        warning!(vm, c"VM_CL_getstats: index>MAX_CL_STATS-4 or index<0\n");
        return;
    }
    let mut text = [0u8; 17];
    text[..16].copy_from_slice(&*stat(i).cast::<[u8; 16]>());
    // (the C copies a 17th byte, which is the next stat's, and has a terminator in its place if it isn't one)
    let next = if i < MAX_STATS - 4 { *stat(i + 4).cast::<u8>() } else { 0 };
    let len = match text.iter().position(|&c| c == 0) {
        Some(len) if len < 16 || next == 0 => len,
        _ => {
            text[16] = next;
            let mut cut = [0; 17];
            strlcpy(cut.as_mut_ptr(), text.as_ptr().cast(), cut.len(), c"VM_CL_getstats")
        }
    };
    text[16] = 0;
    vm.return_int(vm.tempstring(text.as_ptr().cast(), len));
}

/// `v` in decimal, as "%i" writes it, with a terminator: the text and where it starts
#[inline(always)]
fn decimal(v: c_int, buffer: &mut [u8; 12]) -> &[u8] {
    let mut at = buffer.len() - 1;
    buffer[at] = 0;
    let mut left = v.unsigned_abs();
    loop {
        at -= 1;
        buffer[at] = b'0' + (left % 10) as u8;
        left /= 10;
        if left == 0 {
            break;
        }
    }
    if v < 0 {
        at -= 1;
        buffer[at] = b'-';
    }
    &buffer[at..]
}

/// #348 string(float playernum, string keyname) getplayerkeyvalue: negative numbers are by rank, -1 is the first
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_getplayerkey(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_getplayerkey", 2);
    let mut i = vm.float_int(PARM0);
    let key = CStr::from_ptr(vm.string(PARM1)).to_bytes();
    vm.return_int(0);
    let e = env();
    (e.sort_frags)();
    if i < 0 {
        i = (e.sorted_player)(!i);
    }
    let cl = e.cl;
    if i < 0 || i >= (*cl).maxclients || (*cl).scores.is_null() {
        return;
    }
    let player: *const scoreboard_t = (*cl).scores.offset(i as isize);
    let is = |name: &[u8]| key.eq_ignore_ascii_case(name);
    let number = if is(b"name") {
        let name: *const c_char = (&raw const (*player).name).cast();
        let len = (&*name.cast::<[u8; 128]>()).iter().position(|&c| c == 0);
        match len {
            Some(0) => {}
            Some(len) => vm.return_int(vm.tempstring(name, len)),
            None => {
                let mut cut = [0; 128];
                let len = strlcpy(cut.as_mut_ptr(), name, cut.len(), c"VM_CL_getplayerkey");
                vm.return_int(vm.tempstring(cut.as_ptr(), len));
            }
        }
        return;
    } else if is(b"frags") {
        (*player).frags
    } else if is(b"ping") {
        (*player).qw_ping
    } else if is(b"pl") {
        (*player).qw_packetloss
    } else if is(b"movementloss") {
        (*player).qw_movementloss
    } else if is(b"entertime") {
        let mut text = [0; 128];
        let len = (e.snprintf)(text.as_mut_ptr(), text.len(), c"%f".as_ptr(), (*player).qw_entertime as f64);
        vm.return_int(vm.tempstring(text.as_ptr(), len as usize));
        return;
    } else if is(b"colors") {
        (*player).colors
    } else if is(b"topcolor") {
        (*player).colors & 0xf0
    } else if is(b"bottomcolor") {
        ((*player).colors & 15) << 4
    } else if is(b"viewentity") {
        i + 1
    } else {
        return;
    };
    let mut buffer = [0; 12];
    let text = decimal(number, &mut buffer);
    vm.return_int(vm.tempstring(text.as_ptr().cast(), text.len() - 1));
}

/// a builtin without parameters that returns the next number of the message
macro_rules! read {
    ($($doc:literal $name:ident $c:literal $read:expr;)*) => {$(
        #[doc = $doc]
        ///
        /// # Safety
        /// Called as a builtin.
        #[no_mangle]
        pub unsafe extern "C" fn $name(prog: *mut Prog) {
            let vm = Vm(prog);
            parms!(vm, $c, 0);
            let read: unsafe fn(&mut sizebuf_t) -> f32 = $read;
            vm.return_float(read(&mut *env().message));
        }
    )*};
}
read! {
    "#360 float() ReadByte: this and the others are -1 after the end of the message" xrs_clvm2_readbyte "VM_CL_ReadByte" |m| take(m).map_or(-1, |[b]| b as c_int) as f32;
    "#361 float() ReadChar" xrs_clvm2_readchar "VM_CL_ReadChar" |m| take(m).map_or(-1, i8::from_le_bytes) as f32;
    "#362 float() ReadShort" xrs_clvm2_readshort "VM_CL_ReadShort" |m| short(m) as f32;
    "#363 float() ReadLong" xrs_clvm2_readlong "VM_CL_ReadLong" |m| take(m).map_or(-1, i32::from_le_bytes) as f32;
    "#364 float() ReadCoord" xrs_clvm2_readcoord "VM_CL_ReadCoord" |m| xrs_msg_read_coord(m, *env().protocol);
    "#365 float() ReadAngle" xrs_clvm2_readangle "VM_CL_ReadAngle" |m| xrs_msg_read_angle(m, *env().protocol);
    "#367 float() ReadFloat" xrs_clvm2_readfloat "VM_CL_ReadFloat" |m| take(m).map_or(-1.0, f32::from_le_bytes);
}

/// #366 string() ReadString
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_readstring(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ReadString", 0);
    let m = &mut *env().message;
    let left = m.cursize.wrapping_sub(m.readcount).max(0) as usize;
    if left > 0 {
        // straight from the message, if it ends there and isn't too long
        let text = m.data.add(m.readcount as usize) as *const c_char;
        let len = strnlen(text, left.min(TEXT));
        if len < left.min(TEXT) {
            m.readcount += len as c_int + 1;
            vm.return_int(vm.tempstring(text, len));
            return;
        }
    }
    let buffer = env().readstring;
    let len = xrs_msg_read_string(m, buffer, TEXT);
    vm.return_int(vm.tempstring(buffer, len));
}
extern "C" {
    fn strnlen(s: *const c_char, max: usize) -> usize;
}

// CACHEPICFLAG_*, TEXTYPE_BGRA, TEXF_CLAMP
const NOTPERSISTENT: c_uint = 1;
const FAILONMISSING: c_uint = 256;
const BGRA: c_int = 3;
const CLAMP: c_int = 32;

/// #501 string() ReadPicture: the name of a picture, which comes along as a small JPEG for those who don't have it
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_readpicture(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ReadPicture", 0);
    let e = env();
    let m = &mut *e.message;
    let name = e.readstring;
    let len = xrs_msg_read_string(m, name, TEXT);
    let size = short(m) as u16 as c_int;
    let pic = (e.cachepic)(name, NOTPERSISTENT | FAILONMISSING);
    if size > 0 {
        let left = m.cursize.wrapping_sub(m.readcount).max(0);
        if (e.pic_loaded)(pic) && !on(e.readpicture_force) {
            m.readcount += size.min(left);
            m.badread |= size > left;
        } else {
            let data = if size <= left && !m.badread {
                m.readcount += size;
                (e.load_jpeg)(m.data.add((m.readcount - size) as usize), size, null_mut())
            } else {
                // cut off: the rest is zeros
                let mut jpeg = vec![0; size as usize];
                xrs_msg_read_bytes(m, size as usize, jpeg.as_mut_ptr());
                (e.load_jpeg)(jpeg.as_ptr(), size, null_mut())
            };
            // (without a picture in it the C stops the engine, as it frees nothing)
            if !data.is_null() {
                (e.newpic)(name, *e.image_width, *e.image_height, data, BGRA, CLAMP);
                (e.free)(data);
            }
        }
    }
    vm.return_int(vm.tempstring(name, len));
}
