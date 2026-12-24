// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (KeyDown, KeyUp, CL_KeyState) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! A button is held by up to two keys at once and is up when both are. Its state is 1 while down, plus 2 if it went down
//! and 4 if it went up since the last frame, so a press shorter than a frame isn't lost.

use super::Env;
use core::ffi::c_int;

/// kbutton_t
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    /// the keys that hold it, 0 for none
    down: [c_int; 2],
    state: c_int,
}

const DOWN: c_int = 1;
const WENT_DOWN: c_int = 2;
const WENT_UP: c_int = 4;

impl Button {
    /// false if two other keys hold it already
    fn press(&mut self, k: c_int) -> bool {
        if k == self.down[0] || k == self.down[1] {
            return true; // key repeat
        }
        if self.down[0] == 0 {
            self.down[0] = k;
        } else if self.down[1] == 0 {
            self.down[1] = k;
        } else {
            return false;
        }
        if self.state & DOWN == 0 {
            self.state |= DOWN | WENT_DOWN;
        }
        true
    }

    fn release(&mut self, k: c_int) {
        if self.down[0] == k {
            self.down[0] = 0;
        } else if self.down[1] == k {
            self.down[1] = 0;
        } else {
            return; // it wasn't pressed here (the menu had it)
        }
        if self.down != [0, 0] || self.state & DOWN == 0 {
            return;
        }
        self.state = self.state & !DOWN | WENT_UP;
    }

    /// CL_KeyState: how much of the frame it was held, as a guess from what happened. Forgets what happened.
    fn take(&mut self) -> f32 {
        // indexed by the bits: down is 1, went down 2, went up 4 (2 and 5 can't happen)
        const HELD: [f32; 8] = [0.0, 1.0, 0.0, 0.5, 0.0, 0.0, 0.25, 0.75];
        let held = HELD[(self.state & 7) as usize];
        self.state &= DOWN;
        held
    }
}

/// CL_KeyState of a button of the engine
///
/// # Safety
/// `b` is one of the engine's buttons.
#[inline(always)]
pub(super) unsafe fn take(b: *mut Button) -> f32 {
    (*b).take()
}

/// whether it is down now
///
/// # Safety
/// `b` is one of the engine's buttons.
#[inline(always)]
pub(super) unsafe fn is_down(b: *const Button) -> bool {
    (*b).state & DOWN != 0
}

impl Env {
    /// The buttons that servers know about, with their bits in usercmd_t.buttons
    fn sent(&self) -> [(*mut Button, c_int); 17] {
        [
            (self.in_attack, 1),
            (self.in_jump, 2),
            (self.in_button3, 4),
            (self.in_button4, 8),
            (self.in_button5, 16),
            (self.in_button6, 32),
            (self.in_button7, 64),
            (self.in_button8, 128),
            (self.in_use, 256),
            // 512 and 1024 are the chat and cursor bits (send.rs)
            (self.in_button9, 2048),
            (self.in_button10, 4096),
            (self.in_button11, 8192),
            (self.in_button12, 16384),
            (self.in_button13, 32768),
            (self.in_button14, 65536),
            (self.in_button15, 131072),
            (self.in_button16, 262144),
        ]
    }

    /// The bits of the buttons that are down or were since the last packet
    ///
    /// # Safety
    /// The buttons are the engine's.
    pub(super) unsafe fn button_bits(&self) -> c_int {
        self.sent().iter().map(|&(b, bit)| if (*b).state & (DOWN | WENT_DOWN) != 0 { bit } else { 0 }).sum()
    }

    /// Forgets presses once they are sent
    ///
    /// # Safety
    /// The buttons are the engine's.
    pub(super) unsafe fn clear_clicks(&self) {
        for (b, _) in self.sent() {
            (*b).state &= !WENT_DOWN;
        }
    }
}

/// KeyDown, with the key's number (-1 when typed in the console). False if two other keys hold the button already.
///
/// # Safety
/// `b` is a valid button.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_key_down(b: *mut Button, k: c_int) -> bool {
    (*b).press(k)
}

/// KeyUp of the key with this number
///
/// # Safety
/// `b` is a valid button.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_key_up(b: *mut Button, k: c_int) {
    (*b).release(k)
}

/// KeyUp typed in the console: releases every key
///
/// # Safety
/// `b` is a valid button.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_key_unstick(b: *mut Button) {
    *b = Button { down: [0, 0], state: WENT_UP };
}

/// CL_KeyState
///
/// # Safety
/// `b` is a valid button.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_key_state(b: *mut Button) -> f32 {
    (*b).take()
}
