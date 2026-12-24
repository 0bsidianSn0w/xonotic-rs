// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! From keys and mouse to the move the server gets, and the prediction of what that move does (replaces the working
//! parts of engine/cl_input.c). Everything here is exact: the same bytes at the same frames, and the same floats.
//! That includes what looks odd in the C (each place says so); nothing is delayed, smoothed or done in another order.
//!
//! One frame: `input::xrs_cl_input` turns buttons and mouse into angles and a move, `send::xrs_cl_send_move` puts the
//! move at the head of the history and sends a packet if it is time, `replay::xrs_cl_movement_replay` predicts where
//! the player is from the last position the server sent and all moves it hasn't answered yet.
//!
//! Traces, QuakeC, the mouse device, the connection and cvars stay in the engine. The console commands (+forward and so
//! on, bestweapon) are C as well: they only look at their arguments and call `buttons`.
//!
//! The engine may leave a trace by longjmp (Host_Error), so nothing here has a destructor. Callbacks may change `cl` and
//! cvars, so both are always read through pointers at the moment the C reads them.

/// which keys hold a button down, and what happened to it in this frame
pub mod buttons;
/// CL_Input: angles and movement of a frame
pub mod input;
/// acceleration and filtering of mouse movement
mod mouse;
/// where the server's physics settings come from
pub mod movevars;
/// moving a box through the world: ground, water, steps, walls
pub mod mover;
/// what a move is on the wire, in every protocol
mod packet;
/// how velocity changes: walking, jumping, air control, swimming
mod physics;
/// the mouse pointer in the world (PRYDON_CLIENTCURSOR)
mod prydon;
/// prediction from the moves that the server hasn't answered
pub mod replay;
/// the history of moves, and when a packet is due
pub mod send;

use crate::msg::Protocol;
use crate::netchan::channel::NetConn;
use crate::sys::{client_state_t, cvar_t, gamemode_t, matrix4x4_t, prvm_edict_s, sizebuf_t, trace_t};
use buttons::Button;
use core::ffi::c_int;

/// CL_MAX_USERCMDS: length of the history of moves
const MAX_MOVES: usize = 128;
/// SIGNONS: cls.signon once the client is in the game
const SIGNONS: c_int = 4;
const PITCH: usize = 0;
const YAW: usize = 1;
const ROLL: usize = 2;

extern "C" {
    // cl_input.c, only there for this port
    fn xrs_clinput_devices();
    fn xrs_clinput_stop_pitch_drift();
    fn xrs_clinput_csqc_event(kind: c_int, x: f32, y: f32);
    fn xrs_clinput_trace_cursor();
    fn xrs_clinput_can_send() -> bool;
    fn xrs_clinput_ack_sent(framenum: c_int);
    fn xrs_clinput_send(buf: *mut sizebuf_t, rate: c_int);
}

/// xrs_clinput_mouse_t: what CL_Input keeps between frames
#[repr(C)]
pub struct Mouse {
    old: [f32; 2],
    averagespeed: f32,
    oldwindow: [c_int; 2],
}

/// cl_downloadack_t
#[repr(C)]
pub struct DownloadAck {
    start: c_int,
    size: c_int,
}

/// CL_TraceBox: start, mins, maxs, end, MOVE_*, the edict to ignore, the contents to hit and to skip, the materials to skip,
/// how much further to look, then whether to hit brush models and players of the network, which of those was hit, and
/// whether to hit QuakeC's entities
type TraceBox = unsafe extern "C" fn(*const f32, *const f32, *const f32, *const f32, c_int, *mut prvm_edict_s, c_int, c_int, c_int, f32, bool, bool, *mut c_int, bool) -> trace_t;
/// CL_TraceLine: the same without a box, and whether to find the surface
type TraceLine = unsafe extern "C" fn(*const f32, *const f32, c_int, *mut prvm_edict_s, c_int, c_int, c_int, f32, bool, bool, *mut c_int, bool, bool) -> trace_t;
/// CL_TracePoint: the same at one point
type TracePoint = unsafe extern "C" fn(*const f32, c_int, *mut prvm_edict_s, c_int, c_int, c_int, bool, bool, *mut c_int, bool) -> trace_t;

macro_rules! env {
    (cvars { $($cvar:ident)* } buttons { $($button:ident)* } globals { $($global:ident: $t:ty,)* }) => {
        /// xrs_clinput_env_t: where the engine keeps what this port works on. All of it are addresses of globals.
        #[repr(C)]
        pub struct Env {
            $($cvar: *const cvar_t,)*
            $($button: *mut Button,)*
            $($global: $t,)*
        }

        impl Env {
            $(#[inline(always)]
            fn $cvar(&self) -> &cvar_t {
                // SAFETY: a cvar of the engine; the reference is dropped before anything can change it
                unsafe { &*self.$cvar }
            })*
        }
    };
}

env! {
    cvars {
        cl_upspeed cl_forwardspeed cl_backspeed cl_sidespeed cl_movespeedkey cl_movecliptokeyboard
        cl_yawspeed cl_pitchspeed cl_anglespeedkey
        cl_movement cl_movement_replay cl_movement_nettimeout cl_movement_minping cl_movement_track_canjump
        cl_movement_maxspeed cl_movement_maxairspeed cl_movement_stopspeed cl_movement_friction
        cl_movement_wallfriction cl_movement_waterfriction cl_movement_edgefriction cl_movement_stepheight
        cl_movement_accelerate cl_movement_airaccelerate cl_movement_wateraccelerate cl_movement_jumpvelocity
        cl_movement_airaccel_qw cl_movement_airaccel_sideways_friction cl_nopred
        in_pitch_min in_pitch_max
        m_filter m_accelerate m_accelerate_minspeed m_accelerate_maxspeed m_accelerate_filter
        m_accelerate_power_offset m_accelerate_power m_accelerate_power_senscap m_accelerate_power_strength
        m_accelerate_natural_strength m_accelerate_natural_accelsenscap m_accelerate_natural_offset
        cl_netfps cl_netrepeatinput cl_netimmediatebuttons cl_nodelta cl_csqc_generatemousemoveevents
        v_flipped vid_conwidth vid_conheight sensitivity lookstrafe freelook
        m_pitch m_yaw m_forward m_side cl_prydoncursor cl_prydoncursor_notrace
        sv_gravity host_timescale cl_rate developer_networkentities collision_extendmovelength
    }
    buttons {
        in_klook in_mlook in_left in_right in_forward in_back in_lookup in_lookdown
        in_moveleft in_moveright in_strafe in_speed in_up in_down
        in_attack in_jump in_use in_button3 in_button4 in_button5 in_button6 in_button7 in_button8
        in_button9 in_button10 in_button11 in_button12 in_button13 in_button14 in_button15 in_button16
    }
    globals {
        client: *mut client_state_t,
        mouse: *mut Mouse,
        mouse_x: *mut f32,
        mouse_y: *mut f32,
        windowmouse_x: *const f32,
        windowmouse_y: *const f32,
        vid_width: *const c_int,
        vid_height: *const c_int,
        vid_activewindow: *const bool,
        key_dest: *const c_int,
        key_consoleactive: *const c_int,
        noclip_anglehack: *const bool,
        csqc_loaded: *const bool,
        ignoremousemoves: *mut c_int,
        impulse: *mut c_int,
        view_matrix: *const matrix4x4_t,
        frustum_x: *const f32,
        frustum_y: *const f32,
        realtime: *const f64,
        gamemode: *const gamemode_t,
        state: *const c_int,
        demorecording: *const bool,
        demoplayback: *const bool,
        protocol: *const Protocol,
        signon: *const c_int,
        netcon: *const *mut NetConn,
        downloadack: *mut [DownloadAck; 4],
        servermovesequence: *const u32,
        proquake_servermod: *const c_int,
        trace_box: TraceBox,
        trace_line: TraceLine,
        trace_point: TracePoint,
    }
}

macro_rules! getters {
    ($($name:ident: $t:ty),*) => {
        $(#[inline(always)]
        fn $name(&self) -> $t {
            // SAFETY: the address of a global of the engine
            unsafe { *self.$name }
        })*
    };
}

impl Env {
    getters!(windowmouse_x: f32, windowmouse_y: f32, vid_width: c_int, vid_height: c_int, vid_activewindow: bool);
    getters!(key_dest: c_int, key_consoleactive: c_int, noclip_anglehack: bool, csqc_loaded: bool);
    getters!(frustum_x: f32, frustum_y: f32, realtime: f64, gamemode: gamemode_t);
    getters!(state: c_int, demorecording: bool, demoplayback: bool, protocol: Protocol, signon: c_int);
    getters!(netcon: *mut NetConn, servermovesequence: u32, proquake_servermod: c_int);
}

const _: () = {
    assert!(size_of::<Env>() == (65 + 31 + 32) * size_of::<usize>());
    assert!(core::mem::offset_of!(Env, in_klook) == 65 * size_of::<usize>());
    assert!(core::mem::offset_of!(Env, client) == (65 + 31) * size_of::<usize>());
    assert!(size_of::<Mouse>() == 20 && size_of::<DownloadAck>() == 8);
};

// The C's min, max and bound: what they do with NaN and -0 is part of the result. A condition with two types gives the
// wider one, so callers convert first and use the double versions where one side is double.
macro_rules! limits {
    ($min:ident $max:ident $bound:ident $t:ty) => {
        #[inline(always)]
        fn $min(a: $t, b: $t) -> $t {
            if a < b {
                a
            } else {
                b
            }
        }
        #[inline(always)]
        fn $max(a: $t, b: $t) -> $t {
            if a > b {
                a
            } else {
                b
            }
        }
        #[inline(always)]
        fn $bound(min: $t, num: $t, max: $t) -> $t {
            if num >= min {
                if num < max {
                    num
                } else {
                    max
                }
            } else {
                min
            }
        }
    };
}
limits!(minf maxf boundf f32);
limits!(mind maxd boundd f64);

/// ANGLEMOD: into 0..360, in double
#[inline(always)]
fn anglemod(a: f32) -> f64 {
    a as f64 - 360.0 * (a as f64 / 360.0).floor()
}

type Vec3 = [f32; 3];

/// DotProduct
#[inline(always)]
fn dot(a: &Vec3, b: &Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// VectorMA with a float scale
#[inline(always)]
fn ma(a: &Vec3, scale: f32, b: &Vec3) -> Vec3 {
    [a[0] + scale * b[0], a[1] + scale * b[1], a[2] + scale * b[2]]
}

/// VectorScale with a float scale
#[inline(always)]
fn scaled(a: &Vec3, scale: f32) -> Vec3 {
    [a[0] * scale, a[1] * scale, a[2] * scale]
}

/// VectorLength: the sum is float, its root double
#[inline(always)]
fn length(a: &Vec3) -> f32 {
    (dot(a, a) as f64).sqrt() as f32
}

/// VectorNormalizeLength
#[inline(always)]
fn normalize_length(v: &mut Vec3) -> f32 {
    let length = length(v);
    if length != 0.0 {
        *v = scaled(v, 1.0 / length);
    }
    length
}

/// VectorNormalize2: unlike `normalize_length` it divides in double
#[inline(always)]
fn normalized(v: &Vec3) -> Vec3 {
    let mut ilength = dot(v, v);
    if ilength != 0.0 {
        ilength = (1.0 / (ilength as f64).sqrt()) as f32;
    }
    scaled(v, ilength)
}
