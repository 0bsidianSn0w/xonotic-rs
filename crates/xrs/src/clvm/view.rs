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

//! The view of the scene: setproperty and getproperty, and points between the world and the screen.

use super::vm::*;
use crate::matrix::Matrix4x4;
use core::ffi::c_int;

// csprogs.h; X, Y and Z of a vector follow it
const VF_MIN: c_int = 1;
const VF_MIN_X: c_int = 2;
const VF_MIN_Y: c_int = 3;
const VF_SIZE: c_int = 4;
const VF_SIZE_X: c_int = 5;
const VF_SIZE_Y: c_int = 6;
const VF_VIEWPORT: c_int = 7;
const VF_FOV: c_int = 8;
const VF_FOVX: c_int = 9;
const VF_FOVY: c_int = 10;
const VF_ORIGIN: c_int = 11;
const VF_ORIGIN_X: c_int = 12;
const VF_ORIGIN_Z: c_int = 14;
const VF_ANGLES: c_int = 15;
const VF_ANGLES_X: c_int = 16;
const VF_ANGLES_Z: c_int = 18;
const VF_DRAWWORLD: c_int = 19;
const VF_DRAWENGINESBAR: c_int = 20;
const VF_DRAWCROSSHAIR: c_int = 21;
const VF_CL_VIEWANGLES: c_int = 33;
const VF_CL_VIEWANGLES_X: c_int = 34;
const VF_CL_VIEWANGLES_Z: c_int = 36;
const VF_PERSPECTIVE: c_int = 200;
const VF_CLEARSCREEN: c_int = 201;
const VF_FOG_DENSITY: c_int = 202;
const VF_FOG_COLOR: c_int = 203;
const VF_FOG_COLOR_R: c_int = 204;
const VF_FOG_COLOR_B: c_int = 206;
const VF_FOG_ALPHA: c_int = 207;
const VF_FOG_FADEDEPTH: c_int = 211;
const VF_MAINVIEW: c_int = 400;
const VF_MINFPS_QUALITY: c_int = 401;

// indices in Env::viewrect
const X: usize = 0;
const Y: usize = 1;
const WIDTH: usize = 3;
const HEIGHT: usize = 4;

/// from VF_FOG_ALPHA on, the place in Env::fog
#[inline(always)]
fn fog_index(property: c_int) -> usize {
    (property - VF_FOG_ALPHA) as usize + 4
}

/// #303 float(float property, ...) setproperty, #309 float(float property) getproperty (EXT_CSQC)
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_setview(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_R_SetView", 1, 3);
    let property = vm.float_int(PARM0);
    // sizes are in pixels, but with csqc_lowres the program sees those of the 2D screen
    let scaled = on(env().csqc_lowres) && (VF_MIN..=VF_VIEWPORT).contains(&property);
    if vm.argc() < 2 {
        if get(vm, property) && scaled {
            let scale = (*env().vid_conwidth).value / *env().vidwidth as f32;
            vm.return_vector(vm.vector(OFS_RETURN).map(|x| x * scale));
        }
        return;
    }
    if scaled {
        let scale = *env().vidwidth as f32 / (*env().vid_conwidth).value;
        for ofs in [PARM1, PARM2] {
            set3((*prog).globals.fp.add(ofs), vm.vector(ofs).map(|x| x * scale));
        }
    }
    set(vm, property);
}

/// puts a property into the return value; false if there is none of that number
unsafe fn get(vm: Vm, property: c_int) -> bool {
    let (env, cl) = (env(), &*env().cl);
    let rect = &*env.viewrect;
    let two = |a: f32, b: f32| [a, b, 0.0];
    match property {
        VF_MIN => vm.return_vector(two(rect[X] as f32, rect[Y] as f32)),
        VF_MIN_X => vm.return_float(rect[X] as f32),
        VF_MIN_Y => vm.return_float(rect[Y] as f32),
        VF_SIZE => vm.return_vector(two(rect[WIDTH] as f32, rect[HEIGHT] as f32)),
        VF_SIZE_X => vm.return_float(rect[WIDTH] as f32),
        VF_SIZE_Y => vm.return_float(rect[HEIGHT] as f32),
        VF_VIEWPORT => warning!(vm, c"VM_CL_R_GetView : VF_VIEWPORT can't be retrieved, use VF_MIN/VF_SIZE instead\n"),
        VF_FOV => vm.return_vector(two((*env.ortho)[0], (*env.ortho)[1])),
        VF_FOVX | VF_FOVY => vm.return_float((*env.ortho)[(property - VF_FOVX) as usize]),
        VF_ORIGIN => vm.return_vector(cl.csqc_vieworigin),
        VF_ORIGIN_X..=VF_ORIGIN_Z => vm.return_float(cl.csqc_vieworigin[(property - VF_ORIGIN_X) as usize]),
        VF_ANGLES => vm.return_vector(cl.csqc_viewangles),
        VF_ANGLES_X..=VF_ANGLES_Z => vm.return_float(cl.csqc_viewangles[(property - VF_ANGLES_X) as usize]),
        VF_DRAWWORLD => vm.return_float(cl.csqc_vidvars.drawworld as u8 as f32),
        VF_DRAWENGINESBAR => vm.return_float(cl.csqc_vidvars.drawenginesbar as u8 as f32),
        VF_DRAWCROSSHAIR => vm.return_float(cl.csqc_vidvars.drawcrosshair as u8 as f32),
        VF_CL_VIEWANGLES => vm.return_vector(cl.viewangles),
        VF_CL_VIEWANGLES_X..=VF_CL_VIEWANGLES_Z => vm.return_float(cl.viewangles[(property - VF_CL_VIEWANGLES_X) as usize]),
        VF_PERSPECTIVE => vm.return_float(*env.useperspective as f32),
        VF_CLEARSCREEN => vm.return_float(*env.isoverlay as u8 as f32),
        VF_MAINVIEW => vm.return_float(*env.ismain as u8 as f32),
        VF_FOG_DENSITY => vm.return_float((*env.fog)[0]),
        VF_FOG_COLOR => vm.return_vector([(*env.fog)[1], (*env.fog)[2], (*env.fog)[3]]),
        // each in its own component of the return value
        VF_FOG_COLOR_R..=VF_FOG_COLOR_B => {
            let c = (property - VF_FOG_COLOR_R) as usize;
            *(*vm.0).globals.fp.add(OFS_RETURN + c) = (*env.fog)[1 + c];
        }
        VF_FOG_ALPHA..=VF_FOG_FADEDEPTH => vm.return_float((*env.fog)[fog_index(property)]),
        VF_MINFPS_QUALITY => vm.return_float(*env.quality),
        _ => {
            vm.return_float(0.0);
            warning!(vm, c"VM_CL_R_GetView : unknown parm %i\n", property);
            return false;
        }
    }
    true
}

/// sets a property from the parameters; returns 1, or 0 if there is none of that number
unsafe fn set(vm: Vm, property: c_int) {
    let (env, cl) = (env(), env().cl);
    let f = vm.vector(PARM1);
    let k = f[0];
    let rect = env.viewrect;
    let fov = |i: usize, angle: f32| {
        (*env.frustum)[i] = (angle as f64 * core::f64::consts::PI / 360.0).tan() as f32;
        (*env.ortho)[i] = angle;
    };
    match property {
        VF_MIN..=VF_VIEWPORT => {
            let size = vm.vector(PARM2);
            let put = |i: usize, v: f32| (*rect)[i] = float_to_int(v);
            match property {
                VF_MIN => {
                    put(X, f[0]);
                    put(Y, f[1]);
                }
                VF_MIN_X => put(X, k),
                VF_MIN_Y => put(Y, k),
                VF_SIZE => {
                    put(WIDTH, f[0]);
                    put(HEIGHT, f[1]);
                }
                VF_SIZE_X => put(WIDTH, k),
                VF_SIZE_Y => put(HEIGHT, k),
                _ => {
                    put(X, f[0]);
                    put(Y, f[1]);
                    put(WIDTH, size[0]);
                    put(HEIGHT, size[1]);
                }
            }
            (env.recalc_draw)();
        }
        VF_FOV => {
            fov(0, f[0]);
            fov(1, f[1]);
        }
        VF_FOVX => fov(0, k),
        VF_FOVY => fov(1, k),
        VF_ORIGIN => {
            (*cl).csqc_vieworigin = f;
            (env.recalc_view)();
        }
        VF_ORIGIN_X..=VF_ORIGIN_Z => {
            (*cl).csqc_vieworigin[(property - VF_ORIGIN_X) as usize] = k;
            (env.recalc_view)();
        }
        VF_ANGLES => {
            (*cl).csqc_viewangles = f;
            (env.recalc_view)();
        }
        VF_ANGLES_X..=VF_ANGLES_Z => {
            (*cl).csqc_viewangles[(property - VF_ANGLES_X) as usize] = k;
            (env.recalc_view)();
        }
        VF_DRAWWORLD => (*cl).csqc_vidvars.drawworld = k != 0.0 && on(env.r_drawworld),
        VF_DRAWENGINESBAR => (*cl).csqc_vidvars.drawenginesbar = k != 0.0,
        VF_DRAWCROSSHAIR => (*cl).csqc_vidvars.drawcrosshair = k != 0.0,
        VF_CL_VIEWANGLES => (*cl).viewangles = f,
        VF_CL_VIEWANGLES_X..=VF_CL_VIEWANGLES_Z => (*cl).viewangles[(property - VF_CL_VIEWANGLES_X) as usize] = k,
        VF_PERSPECTIVE => *env.useperspective = (k != 0.0) as c_int,
        VF_CLEARSCREEN => *env.isoverlay = k == 0.0,
        // which view is the main one is not for the program to say
        VF_MAINVIEW => {}
        VF_FOG_DENSITY => (*env.fog)[0] = k,
        VF_FOG_COLOR => {
            (*env.fog)[1] = f[0];
            (*env.fog)[2] = f[1];
            (*env.fog)[3] = f[2];
        }
        VF_FOG_COLOR_R..=VF_FOG_COLOR_B => (*env.fog)[1 + (property - VF_FOG_COLOR_R) as usize] = k,
        VF_FOG_ALPHA..=VF_FOG_FADEDEPTH => (*env.fog)[fog_index(property)] = k,
        VF_MINFPS_QUALITY => *env.quality = k,
        _ => {
            vm.return_float(0.0);
            warning!(vm, c"VM_CL_R_SetView : unknown parm %i\n", property);
            return;
        }
    }
    vm.return_float(1.0);
}

/// #310 vector (vector v) cs_unproject (EXT_CSQC): from the 2D screen and a distance to the world
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_unproject(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_unproject", 1);
    let f = vm.vector(PARM0);
    let side = |v: f32, size: c_int, frustum: f32| ((-1.0 + 2.0 * (v / size as f32) as f64) * f[2] as f64 * -frustum as f64) as f32;
    let mut left = side(f[0], (*env().vid_conwidth).integer, (*env().frustum)[0]);
    let up = side(f[1], (*env().vid_conheight).integer, (*env().frustum)[1]);
    if on(env().v_flipped) {
        left = -left;
    }
    vm.return_vector((*env().viewmatrix).transform(&[f[2], left, up]));
}

/// #311 vector (vector v) cs_project (EXT_CSQC): from the world to the 2D screen, and the distance
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm_project(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_project", 1);
    let mut inverse = Matrix4x4::IDENTITY;
    (env().invert_full)((&raw mut inverse).cast(), env().viewmatrix.cast());
    let mut v = inverse.transform(&vm.vector(PARM0));
    if on(env().v_flipped) {
        v[1] = -v[1];
    }
    let side = |size: c_int, v1: f32, frustum: f32| (size as f64 * (0.5 * (1.0 + (v1 / v[0] / -frustum) as f64))) as f32;
    let x = side((*env().vid_conwidth).integer, v[1], (*env().frustum)[0]);
    let y = side((*env().vid_conheight).integer, v[2], (*env().frustum)[1]);
    vm.return_vector([x, y, v[0]]);
}
