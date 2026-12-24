// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), Samual Lenks and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/cl_input.c (CL_AdjustAngles, CL_Input) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! CL_Input: buttons and mouse to view angles and the move of this frame (cl.viewangles, cl.cmd). The order matters:
//! `take` forgets a press, so the second pass over the turning keys only sees keys that are still down.

use super::buttons::{is_down, take};
use super::*;
use crate::cltrace::c_int as to_int;

/// CL_AdjustAngles: turning with keys, and angles into their range
unsafe fn adjust_angles(env: &Env) {
    let cl = env.client;
    let mut speed = (*cl).realframetime as f32;
    if is_down(env.in_speed) {
        speed = ((*cl).realframetime * env.cl_anglespeedkey().value as f64) as f32;
    }

    if !is_down(env.in_strafe) {
        let flip = if env.v_flipped().integer != 0 { -1.0 } else { 1.0 };
        (*cl).viewangles[YAW] -= speed * env.cl_yawspeed().value * take(env.in_right) * flip;
        (*cl).viewangles[YAW] += speed * env.cl_yawspeed().value * take(env.in_left) * flip;
    }
    if is_down(env.in_klook) {
        xrs_clinput_stop_pitch_drift();
        (*cl).viewangles[PITCH] -= speed * env.cl_pitchspeed().value * take(env.in_forward);
        (*cl).viewangles[PITCH] += speed * env.cl_pitchspeed().value * take(env.in_back);
    }

    let (up, down) = (take(env.in_lookup), take(env.in_lookdown));
    (*cl).viewangles[PITCH] -= speed * env.cl_pitchspeed().value * up;
    (*cl).viewangles[PITCH] += speed * env.cl_pitchspeed().value * down;
    if up != 0.0 || down != 0.0 {
        xrs_clinput_stop_pitch_drift();
    }

    let angles = &mut (*cl).viewangles;
    for i in [YAW, PITCH] {
        angles[i] = anglemod(angles[i]) as f32;
        if angles[i] >= 180.0 {
            angles[i] -= 360.0;
        }
    }
    angles[PITCH] = boundf(env.in_pitch_min().value, angles[PITCH], env.in_pitch_max().value);
    angles[ROLL] = boundf(-180.0, angles[ROLL], 180.0);
}

/// the movement keys
unsafe fn keyboard(env: &Env) {
    let cmd = &mut (*env.client).cmd;
    cmd.forwardmove = 0.0;
    cmd.sidemove = 0.0;
    cmd.upmove = 0.0;
    let sidespeed = env.cl_sidespeed().value;
    if is_down(env.in_strafe) {
        cmd.sidemove += sidespeed * take(env.in_right);
        cmd.sidemove -= sidespeed * take(env.in_left);
    }
    cmd.sidemove += sidespeed * take(env.in_moveright);
    cmd.sidemove -= sidespeed * take(env.in_moveleft);
    cmd.upmove += env.cl_upspeed().value * take(env.in_up);
    cmd.upmove -= env.cl_upspeed().value * take(env.in_down);
    if !is_down(env.in_klook) {
        cmd.forwardmove += env.cl_forwardspeed().value * take(env.in_forward);
        cmd.forwardmove -= env.cl_backspeed().value * take(env.in_back);
    }
    if is_down(env.in_speed) {
        let speed = env.cl_movespeedkey().value;
        cmd.forwardmove *= speed;
        cmd.sidemove *= speed;
        cmd.upmove *= speed;
    }
}

/// tells CSQC that the mouse moved
unsafe fn csqc_events(env: &Env) {
    if !env.csqc_loaded() || env.cl_csqc_generatemousemoveevents().integer == 0 {
        return;
    }
    if (*env.client).csqc_wantsmousemove {
        // where the pointer is, only if that changed (the old place is in whole pixels)
        let old = (*env.mouse).oldwindow;
        if old[0] as f32 != env.windowmouse_x() || old[1] as f32 != env.windowmouse_y() {
            let x = env.windowmouse_x() * env.vid_conwidth().value / env.vid_width() as f32;
            let y = env.windowmouse_y() * env.vid_conheight().value / env.vid_height() as f32;
            xrs_clinput_csqc_event(3, x, y);
            (*env.mouse).oldwindow = [to_int(env.windowmouse_x()), to_int(env.windowmouse_y())];
        }
    } else if *env.mouse_x != 0.0 || *env.mouse_y != 0.0 {
        xrs_clinput_csqc_event(2, *env.mouse_x, *env.mouse_y);
    }
}

/// mouse movement to angles, or to movement with +strafe, lookstrafe or without mouse look
unsafe fn look(env: &Env) {
    let cl = env.client;
    let (x, y) = (*env.mouse_x, *env.mouse_y);
    let sensitivity = env.sensitivity().value * (*cl).sensitivityscale;
    if is_down(env.in_strafe) {
        xrs_clinput_stop_pitch_drift();
        (*cl).cmd.sidemove += env.m_side().value * x * sensitivity;
        let forward = env.m_forward().value * y * sensitivity;
        if env.noclip_anglehack() {
            (*cl).cmd.upmove -= forward;
        } else {
            (*cl).cmd.forwardmove -= forward;
        }
    } else if is_down(env.in_mlook) || env.freelook().integer != 0 {
        xrs_clinput_stop_pitch_drift();
        if env.lookstrafe().integer != 0 {
            (*cl).cmd.sidemove += env.m_side().value * x * sensitivity;
        } else {
            (*cl).viewangles[YAW] -= env.m_yaw().value * x * sensitivity * (*cl).viewzoom;
        }
        (*cl).viewangles[PITCH] += env.m_pitch().value * y * sensitivity * (*cl).viewzoom;
    } else {
        (*cl).viewangles[YAW] -= env.m_yaw().value * x * sensitivity * (*cl).viewzoom;
        (*cl).cmd.forwardmove -= env.m_forward().value * y * sensitivity;
    }
}

/// cl_movecliptokeyboard: moves only in the eight directions that keys give, at any speed (2) or full speed (else)
unsafe fn clip_to_keyboard(env: &Env) {
    let cmd = &mut (*env.client).cmd;
    let speedkey = if is_down(env.in_speed) { env.cl_movespeedkey().value } else { 1.0 };
    if env.cl_movecliptokeyboard().integer == 2 {
        let (x, y) = (cmd.forwardmove.abs(), cmd.sidemove.abs());
        if x == 0.0 || y == 0.0 || x == y {
            return;
        }
        let wishspeed = ((x * x + y * y) as f64).sqrt() as f32;
        let along = |v: f32, speed: f64| (if v > 0.0 { speed } else { -speed }) as f32;
        if x >= 2.0 * y {
            cmd.forwardmove = along(cmd.forwardmove, wishspeed as f64);
            cmd.sidemove = 0.0;
        } else if y >= 2.0 * x {
            cmd.forwardmove = 0.0;
            cmd.sidemove = along(cmd.sidemove, wishspeed as f64);
        } else {
            let diagonal = core::f64::consts::FRAC_1_SQRT_2 * wishspeed as f64;
            cmd.forwardmove = along(cmd.forwardmove, diagonal);
            cmd.sidemove = along(cmd.sidemove, diagonal);
        }
    } else {
        // more than half the speed counts as pressed
        let digital = |v: f32, plus: f32, minus: f32| {
            let (plus, minus) = (plus * speedkey, -minus * speedkey);
            if v as f64 >= plus as f64 * 0.5 {
                plus
            } else if v as f64 <= minus as f64 * 0.5 {
                minus
            } else {
                0.0
            }
        };
        let side = env.cl_sidespeed().value;
        cmd.sidemove = digital(cmd.sidemove, side, side);
        cmd.forwardmove = digital(cmd.forwardmove, env.cl_forwardspeed().value, env.cl_backspeed().value);
    }
}

/// CL_Input
///
/// # Safety
/// `env` holds the addresses of the engine's globals.
#[no_mangle]
pub unsafe extern "C" fn xrs_cl_input(env: *const Env) {
    let env = &*env;
    let cl = env.client;
    // before the move too, so that it doesn't start with bad angles
    adjust_angles(env);
    if env.v_flipped().integer != 0 {
        (*cl).viewangles[YAW] = -(*cl).viewangles[YAW];
    }
    keyboard(env);
    // IN_Move: the mouse and controllers, which may add to the move
    xrs_clinput_devices();
    csqc_events(env);
    if env.m_accelerate().value > 0.0 {
        mouse::accelerate(env);
    }
    mouse::filter(env);

    if env.key_consoleactive() == 0 && env.key_dest() == 0 && !(*cl).csqc_wantsmousemove && env.cl_prydoncursor().integer <= 0 {
        look(env);
    } else {
        // the mouse moves a pointer; no pitch drift while CSQC has it
        xrs_clinput_stop_pitch_drift();
        (*cl).cmd.cursor_screen[0] = (env.windowmouse_x() as f64 * 2.0 / env.vid_width() as f64 - 1.0) as f32;
        (*cl).cmd.cursor_screen[1] = (env.windowmouse_y() as f64 * 2.0 / env.vid_height() as f64 - 1.0) as f32;
    }

    if env.v_flipped().integer != 0 {
        (*cl).viewangles[YAW] = -(*cl).viewangles[YAW];
        (*cl).cmd.sidemove = -(*cl).cmd.sidemove;
    }
    // after the move, so that nothing is drawn with bad angles
    adjust_angles(env);
    if env.cl_movecliptokeyboard().integer != 0 {
        clip_to_keyboard(env);
    }
}
