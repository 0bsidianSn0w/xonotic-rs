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

//! The view of the scene: setproperty and getproperty, clearscene, adddynamiclight, renderscene, between the screen and
//! the world, and where the engine would look from.

use super::vm::*;
use crate::clmain::view::scaling;
use crate::glstate::invert_full;
use crate::matrix::Matrix4x4;
use core::ffi::c_int;
use core::ptr::null_mut;

/// r_refdef_view_t: what is used of it here. The checks of its layout are in engine/xrs_clvm2.h.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct View {
    matrix: Matrix4x4,
    /// inverse_matrix to frustum
    unused1: [u32; 75],
    /// frustum_x, frustum_y: how far to the sides at distance 1
    frustum: [f32; 2],
    /// frustumcorner
    unused2: [u32; 12],
    useperspective: c_int,
    usevieworiginculling: c_int,
    /// ortho_x, ortho_y
    ortho: [f32; 2],
    /// x, y
    min: [c_int; 2],
    z: c_int,
    /// width, height
    size: [c_int; 2],
    /// depth to colorscale
    unused3: [u32; 63],
    clear: bool,
    isoverlay: bool,
    ismain: bool,
    showdebug: bool,
    cullface: [c_int; 2],
    quality: f32,
}
const _: () = {
    use core::mem::offset_of;
    assert!(size_of::<View>() == 724 && offset_of!(View, frustum) == 364 && offset_of!(View, useperspective) == 420);
    assert!(offset_of!(View, ortho) == 428 && offset_of!(View, min) == 436 && offset_of!(View, size) == 448);
    assert!(offset_of!(View, isoverlay) == 709 && offset_of!(View, ismain) == 710 && offset_of!(View, quality) == 720);
};

/// fog_density to fog_fadedepth of r_refdef_t
#[repr(C)]
pub struct Fog {
    density: f32,
    color: Vec3,
    alpha: f32,
    start: f32,
    end: f32,
    height: f32,
    fadedepth: f32,
}

/// the properties, VF_*
mod vf {
    use core::ffi::c_int;
    pub const MIN: c_int = 1;
    pub const MIN_X: c_int = 2;
    pub const MIN_Y: c_int = 3;
    pub const SIZE: c_int = 4;
    pub const SIZE_X: c_int = 5;
    pub const SIZE_Y: c_int = 6;
    pub const VIEWPORT: c_int = 7;
    pub const FOV: c_int = 8;
    pub const FOV_X: c_int = 9;
    pub const FOV_Y: c_int = 10;
    pub const ORIGIN: c_int = 11;
    pub const ORIGIN_X: c_int = 12;
    pub const ORIGIN_Z: c_int = 14;
    pub const ANGLES: c_int = 15;
    pub const ANGLES_X: c_int = 16;
    pub const ANGLES_Z: c_int = 18;
    pub const DRAWWORLD: c_int = 19;
    pub const DRAWENGINESBAR: c_int = 20;
    pub const DRAWCROSSHAIR: c_int = 21;
    pub const CL_VIEWANGLES: c_int = 33;
    pub const CL_VIEWANGLES_X: c_int = 34;
    pub const CL_VIEWANGLES_Z: c_int = 36;
    pub const PERSPECTIVE: c_int = 200;
    pub const CLEARSCREEN: c_int = 201;
    pub const FOG_DENSITY: c_int = 202;
    pub const FOG_COLOR: c_int = 203;
    pub const FOG_COLOR_R: c_int = 204;
    pub const FOG_COLOR_B: c_int = 206;
    pub const FOG_ALPHA: c_int = 207;
    pub const FOG_START: c_int = 208;
    pub const FOG_END: c_int = 209;
    pub const FOG_HEIGHT: c_int = 210;
    pub const FOG_FADEDEPTH: c_int = 211;
    pub const MAINVIEW: c_int = 400;
    pub const MINFPS_QUALITY: c_int = 401;
}

/// CSQC_R_RecalcView: the view and the gun's place from cl.csqc_vieworigin and cl.csqc_viewangles
///
/// # Safety
/// Called by the engine or a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_recalcview() {
    let e = env();
    let cl = &*e.cl;
    let mut view = from_angles(cl.csqc_vieworigin, cl.csqc_viewangles, 1.0);
    let shear = (*e.yshearing).value;
    if shear > 0.0 {
        (e.shear)(&raw const view, &raw mut view, shear as f64);
    }
    (*e.view).matrix = view;
    *e.gun_nobob = view.concat(&scaling((*e.viewmodel_scale).value));
    *e.gun_withbob = view.concat(&*(&raw const cl.csqc_viewmodelmatrixfromengine).cast());
}

/// #300 void() clearscene
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_clearscene(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_R_ClearScene", 0);
    let e = env();
    *e.numentities = 0;
    *e.numlights = 0;
    // the view as the engine had it before the program's frame
    *e.view = *e.original_view;
    // R_BeginPolygon without a third parameter has to guess
    (*prog).polygonbegin_guess2d = false;
    let cl = &mut *e.cl;
    cl.csqc_vieworigin = cl.csqc_vieworiginfromengine;
    cl.csqc_viewangles = cl.csqc_viewanglesfromengine;
    cl.csqc_vidvars.drawworld = on(e.drawworld);
    cl.csqc_vidvars.drawenginesbar = false;
    cl.csqc_vidvars.drawcrosshair = false;
    xrs_clvm2_recalcview();
    // the polygons of the program and of effects in the scene, added again until it is drawn
    (e.scene_clear)();
}

/// #303 float(float property, ...) setproperty; #309 getproperty and getpropertyvec, which have only that parameter
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_setview(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_R_SetView", 1, 3);
    let property = vm.float_int(PARM0);
    // these are in pixels, which for the program may be larger
    let scaled = on(env().lowres) && matches!(property, vf::MIN..=vf::VIEWPORT);
    let width = *env().width as f32;
    if vm.argc() < 2 {
        if get(vm, property) && scaled {
            let scale = (*env().conwidth).value / width;
            vm.return_vector(vm.vector(OFS_RETURN).map(|x| x * scale));
        }
        return;
    }
    if scaled {
        let scale = width / (*env().conwidth).value;
        for parm in [PARM1, PARM2] {
            set3((*prog).globals.fp.add(parm), vm.vector(parm).map(|x| x * scale));
        }
    }
    vm.return_float(set(vm, property) as i32 as f32);
}

/// returns a property to the program; false if there is no such one
unsafe fn get(vm: Vm, property: c_int) -> bool {
    let (view, fog, cl) = (&*env().view, &*env().fog, &*env().cl);
    let flag = |b: bool| b as i32 as f32;
    let pair = |v: [c_int; 2]| [v[0] as f32, v[1] as f32, 0.0];
    let value = match property {
        vf::MIN => return vector(vm, pair(view.min)),
        vf::SIZE => return vector(vm, pair(view.size)),
        vf::FOV => return vector(vm, [view.ortho[0], view.ortho[1], 0.0]),
        vf::ORIGIN => return vector(vm, cl.csqc_vieworigin),
        vf::ANGLES => return vector(vm, cl.csqc_viewangles),
        vf::CL_VIEWANGLES => return vector(vm, cl.viewangles),
        vf::FOG_COLOR => return vector(vm, fog.color),
        // each to its own place in the vector
        vf::FOG_COLOR_R..=vf::FOG_COLOR_B => {
            let i = (property - vf::FOG_COLOR_R) as usize;
            *(*vm.0).globals.fp.add(OFS_RETURN + i) = fog.color[i];
            return true;
        }
        vf::VIEWPORT => {
            warning!(vm, c"VM_CL_R_GetView : VF_VIEWPORT can't be retrieved, use VF_MIN/VF_SIZE instead\n");
            return true;
        }
        vf::MIN_X | vf::MIN_Y => view.min[(property - vf::MIN_X) as usize] as f32,
        vf::SIZE_X | vf::SIZE_Y => view.size[(property - vf::SIZE_X) as usize] as f32,
        vf::FOV_X | vf::FOV_Y => view.ortho[(property - vf::FOV_X) as usize],
        vf::ORIGIN_X..=vf::ORIGIN_Z => cl.csqc_vieworigin[(property - vf::ORIGIN_X) as usize],
        vf::ANGLES_X..=vf::ANGLES_Z => cl.csqc_viewangles[(property - vf::ANGLES_X) as usize],
        vf::CL_VIEWANGLES_X..=vf::CL_VIEWANGLES_Z => cl.viewangles[(property - vf::CL_VIEWANGLES_X) as usize],
        vf::DRAWWORLD => flag(cl.csqc_vidvars.drawworld),
        vf::DRAWENGINESBAR => flag(cl.csqc_vidvars.drawenginesbar),
        vf::DRAWCROSSHAIR => flag(cl.csqc_vidvars.drawcrosshair),
        vf::PERSPECTIVE => view.useperspective as f32,
        vf::CLEARSCREEN => flag(view.isoverlay),
        vf::MAINVIEW => flag(view.ismain),
        vf::MINFPS_QUALITY => view.quality,
        vf::FOG_DENSITY => fog.density,
        vf::FOG_ALPHA => fog.alpha,
        vf::FOG_START => fog.start,
        vf::FOG_END => fog.end,
        vf::FOG_HEIGHT => fog.height,
        vf::FOG_FADEDEPTH => fog.fadedepth,
        _ => {
            vm.return_float(0.0);
            warning!(vm, c"VM_CL_R_GetView : unknown parm %i\n", property);
            return false;
        }
    };
    vm.return_float(value);
    true
}
#[inline(always)]
unsafe fn vector(vm: Vm, v: Vec3) -> bool {
    vm.return_vector(v);
    true
}

/// sets a property to the second parameter; false if there is no such one
unsafe fn set(vm: Vm, property: c_int) -> bool {
    let e = env();
    let (view, fog, cl) = (&mut *e.view, &mut *e.fog, &mut *e.cl);
    let v = vm.vector(PARM1);
    let k = v[0];
    let pixels = |v: Vec3| [float_to_int(v[0]), float_to_int(v[1])];
    // how far to the side it goes with this angle
    let frustum = |angle: f32| (angle as f64 * core::f64::consts::PI / 360.0).tan() as f32;
    match property {
        // where on the screen: the 2D drawing depends on it
        vf::MIN..=vf::VIEWPORT => {
            match property {
                vf::MIN => view.min = pixels(v),
                vf::MIN_X | vf::MIN_Y => view.min[(property - vf::MIN_X) as usize] = float_to_int(k),
                vf::SIZE => view.size = pixels(v),
                vf::SIZE_X | vf::SIZE_Y => view.size[(property - vf::SIZE_X) as usize] = float_to_int(k),
                _ => {
                    view.min = pixels(v);
                    view.size = pixels(vm.vector(PARM2));
                }
            }
            (e.recalc_2d)();
        }
        vf::FOV => {
            view.frustum = [frustum(v[0]), frustum(v[1])];
            view.ortho = [v[0], v[1]];
        }
        vf::FOV_X | vf::FOV_Y => {
            let i = (property - vf::FOV_X) as usize;
            view.frustum[i] = frustum(k);
            view.ortho[i] = k;
        }
        // where from, and which way
        vf::ORIGIN..=vf::ANGLES_Z => {
            match property {
                vf::ORIGIN => cl.csqc_vieworigin = v,
                vf::ORIGIN_X..=vf::ORIGIN_Z => cl.csqc_vieworigin[(property - vf::ORIGIN_X) as usize] = k,
                vf::ANGLES => cl.csqc_viewangles = v,
                _ => cl.csqc_viewangles[(property - vf::ANGLES_X) as usize] = k,
            }
            xrs_clvm2_recalcview();
        }
        vf::DRAWWORLD => cl.csqc_vidvars.drawworld = k != 0.0 && on(e.drawworld),
        vf::DRAWENGINESBAR => cl.csqc_vidvars.drawenginesbar = k != 0.0,
        vf::DRAWCROSSHAIR => cl.csqc_vidvars.drawcrosshair = k != 0.0,
        vf::CL_VIEWANGLES => cl.viewangles = v,
        vf::CL_VIEWANGLES_X..=vf::CL_VIEWANGLES_Z => cl.viewangles[(property - vf::CL_VIEWANGLES_X) as usize] = k,
        vf::PERSPECTIVE => view.useperspective = (k != 0.0) as c_int,
        vf::CLEARSCREEN => view.isoverlay = k == 0.0,
        // can't be set
        vf::MAINVIEW => {}
        vf::MINFPS_QUALITY => view.quality = k,
        vf::FOG_DENSITY => fog.density = k,
        vf::FOG_COLOR => fog.color = v,
        vf::FOG_COLOR_R..=vf::FOG_COLOR_B => fog.color[(property - vf::FOG_COLOR_R) as usize] = k,
        vf::FOG_ALPHA => fog.alpha = k,
        vf::FOG_START => fog.start = k,
        vf::FOG_END => fog.end = k,
        vf::FOG_HEIGHT => fog.height = k,
        vf::FOG_FADEDEPTH => fog.fadedepth = k,
        _ => {
            vm.return_float(0.0);
            warning!(vm, c"VM_CL_R_SetView : unknown parm %i\n", property);
            return false;
        }
    }
    true
}

/// MAX_DLIGHTS
const MAX_LIGHTS: c_int = 256;
/// MAX_LIGHTSTYLES
const MAX_STYLES: c_int = 256;

/// #305 void(vector org, float radius, vector lightcolours[, float style, string cubemapname, float pflags]) adddynamiclight
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_adddynamiclight(prog: *mut Prog) {
    let e = env();
    let start = (e.dirtytime)();
    let vm = Vm(prog);
    parms!(vm, "VM_CL_R_AddDynamicLight", 3, 8);
    let slot = *e.numlights;
    if slot >= MAX_LIGHTS {
        return;
    }
    let radius = vm.float(PARM1);
    let mut color = vm.vector(PARM2);
    let mut style = -1;
    if vm.argc() >= 4 {
        style = vm.float_int(PARM3);
        if style >= MAX_STYLES {
            (e.dprintf)(c"VM_CL_R_AddDynamicLight: out of bounds lightstyle index %i\n".as_ptr(), style);
            style = -1;
        }
    }
    let cubemap = if vm.argc() >= 5 { vm.string(PARM4) } else { core::ptr::null() };
    // PFLAGS_NOSHADOW 1, PFLAGS_CORONA 2, PFLAGS_FULLDYNAMIC 128
    let flags = if vm.argc() >= 6 { vm.float_int(PARM5) } else { 2 | 128 };
    let corona = (flags & 2 != 0) as i32 as f32;
    let shadow = (flags & 1 == 0) as c_int;

    // (left is v_right times -radius, not -v_right times radius: the sign of what is not a number)
    let axis = |v: *const f32, r: f32| get3(v).map(|x| x * r);
    let mut matrix = from_columns([axis(global!(vm, v_forward), radius), axis(global!(vm, v_right), -radius), axis(global!(vm, v_up), radius)], vm.vector(PARM0));
    let light = e.templights.offset(slot as isize);
    (e.light_update)(light, 0, &mut matrix, color.as_mut_ptr(), style, cubemap, shadow, corona, 0.25, 0.0, 1.0, 1.0, LIGHTFLAGS);
    *e.lights.offset(slot as isize) = light;
    *e.numlights = slot + 1;
    vm.dont_count(start);
}

/// #304 void() renderscene
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_renderscene(prog: *mut Prog) {
    let e = env();
    let vm = Vm(prog);
    let main = (*e.view).ismain;
    let start = (e.dirtytime)();
    parms!(vm, "VM_CL_R_RenderScene", 0);
    if main {
        *e.main_view = *e.view;
    }
    // now all of the scene's polygons are known
    (e.scene_finalize)();
    // the view may be the program's own, so what is held in the hand moves with it
    (e.update_view_entities)();
    (e.update_shading)();
    let View { min: [x, y], size: [width, height], .. } = *e.view;
    (e.render_view)(0, null_mut(), null_mut(), x, y, width, height);
    vm.dont_count(start);
    // R_BeginPolygon without a third parameter has to guess
    (*prog).polygonbegin_guess2d = false;
    if main {
        // no other view is the main one
        (*e.view).ismain = false;
        (*e.original_view).ismain = false;
    }
}

/// #310 vector(vector v) cs_unproject: from the screen, z is the distance, to the world
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_unproject(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_unproject", 1);
    let e = env();
    let view = &*e.view;
    let f = vm.vector(PARM0);
    let side = |f: f32, screen: c_int, depth: f32, frustum: f32| ((-1.0 + 2.0 * (f / screen as f32) as f64) * depth as f64 * -frustum as f64) as f32;
    let mut left = side(f[0], (*e.conwidth).integer, f[2], view.frustum[0]);
    let up = side(f[1], (*e.conheight).integer, f[2], view.frustum[1]);
    if on(e.flipped) {
        left = -left;
    }
    vm.return_vector(view.matrix.transform(&[f[2], left, up]));
}

/// #311 vector(vector v) cs_project: from the world to the screen, z is the distance
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_project(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_project", 1);
    let e = env();
    let view = &*e.view;
    let [depth, mut left, up] = invert_full(&view.matrix).transform(&vm.vector(PARM0));
    if on(e.flipped) {
        left = -left;
    }
    // -1..1 to 0..1 to the size of 2D drawing, which is within the view too
    let place = |v: f32, screen: c_int, frustum: f32| (screen as f64 * (0.5 * (1.0 + (v / depth / -frustum) as f64))) as f32;
    vm.return_vector([place(left, (*e.conwidth).integer, view.frustum[0]), place(up, (*e.conheight).integer, view.frustum[1]), depth]);
}

/// #344 vector() getmousepos
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_getmousepos(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_getmousepos", 0);
    let e = env();
    // (key_dest 0 is key_game)
    if *e.consoleactive != 0 || *e.key_dest != 0 {
        vm.return_vector([0.0; 3]);
        return;
    }
    let [x, y] = if (*e.cl).csqc_wantsmousemove { e.windowmouse } else { e.mouse };
    vm.return_vector([*x * (*e.conwidth).integer as f32 / *e.width as f32, *y * (*e.conheight).integer as f32 / *e.height as f32, 0.0]);
}

/// #351 void(vector origin, vector forward, vector right, vector up) SetListener: where it hears from in this frame
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_setlistener(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_setlistener", 4);
    let cl = env().cl;
    *(&raw mut (*cl).csqc_listenermatrix).cast() = from_columns([vm.vector(PARM1), vm.vector(PARM2).map(|x| -x), vm.vector(PARM3)], vm.vector(PARM0));
    (*cl).csqc_usecsqclistener = true;
}

/// #640 void(entity e, float refdefflags) V_CalcRefdef: the view the engine would have as this player
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_calcrefdef(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_V_CalcRefdef", 2);
    let e = env();
    let ent = edict!(vm, vm.int(PARM0));
    let flags = vm.float_int(PARM1);
    let mut matrix = Matrix4x4::IDENTITY;
    (e.tag_matrix)(prog, &mut matrix, ent, 0, null_mut());

    let cl = e.cl;
    let angles = (*cl).csqc_viewangles;
    let velocity = get3(field!(vm, ent, velocity));
    // PMF_ONGROUND
    let onground = float_to_int(*field!(vm, ent, pmove_flags)) & 8 != 0;
    let viewheight = *field!(vm, ent, view_ofs).add(2);
    // REFDEFFLAG_TELEPORTED, _JUMPING, _DEAD, _INTERMISSION
    let flag = |bit: c_int| flags & bit != 0;
    (*cl).intermission = flag(8) as c_int;
    (e.calcrefdef)(&matrix, angles.as_ptr(), flag(1), onground, flag(2), viewheight, flag(4), velocity.as_ptr());

    (*cl).csqc_vieworigin = (*cl).csqc_vieworiginfromengine;
    (*cl).csqc_viewangles = (*cl).csqc_viewanglesfromengine;
    xrs_clvm2_recalcview();
}
