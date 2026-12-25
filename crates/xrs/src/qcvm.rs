// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), VorteX, [515] and
// bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/progsvm.h and prvm_cmds.h of DarkPlaces; the original copyright and licence above
// carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! What the builtins of all QuakeC programs share (clvm, vmcmds, svvm): access to a program's globals and parameters, the
//! fields of its edicts, and its errors.

pub(crate) use crate::cltrace::c_int as float_to_int;
use crate::matrix::Matrix4x4;
use crate::sys::{cvar_s, framegroupblend_t, model_t, prvm_edict_t, prvm_prog_s, skeleton_t};
use core::ffi::{c_char, c_int, CStr};

pub type Prog = prvm_prog_s;
pub type Vec3 = [f32; 3];

pub const OFS_RETURN: usize = 1;
pub const PARM0: usize = 4;
pub const PARM1: usize = 7;
pub const PARM2: usize = 10;
pub const PARM3: usize = 13;
pub const PARM4: usize = 16;
pub const PARM5: usize = 19;
pub const PARM6: usize = 22;
pub const PARM7: usize = 25;
pub const MAX_EDICTS: usize = 32768;

/// A program while one of its builtins runs. All of its functions read or write where the program's offsets say, so
/// they are unsafe: the program is loaded.
#[derive(Clone, Copy)]
pub struct Vm(pub *mut Prog);

/// a pointer to a field of an edict (PRVM_clientedictfloat and the like): `field!(vm, ed, origin)`
macro_rules! field {
    ($vm:expr, $ed:expr, $name:ident) => {
        (*$ed).fields.fp.offset((*$vm.0).fieldoffsets.$name as isize)
    };
}
/// a pointer to a named global (PRVM_clientglobalfloat and the like)
macro_rules! global {
    ($vm:expr, $name:ident) => {
        (*$vm.0).globals.fp.offset((*$vm.0).globaloffsets.$name as isize)
    };
}
/// PRVM_EDICT_NUM: the edict of a number from the program, which may be bad. For modules with a `Host`.
macro_rules! edict {
    ($vm:expr, $num:expr) => {
        $vm.edict_num($num, concat!(file!(), "\0"), line!())
    };
}
/// VM_SAFEPARMCOUNT, VM_SAFEPARMCOUNTRANGE
macro_rules! parms {
    ($vm:expr, $name:literal, $n:literal) => {
        if (*$vm.0).argc != $n {
            $vm.error()(concat!($name, " wrong parameter count %i (", $n, " expected ) !\0").as_ptr() as *const core::ffi::c_char, (*$vm.0).argc);
        }
    };
    ($vm:expr, $name:literal, $min:literal, $max:literal) => {
        if (*$vm.0).argc < $min || (*$vm.0).argc > $max {
            $vm.error()(concat!($name, " wrong parameter count %i (", $min, " to ", $max, " expected ) !\0").as_ptr() as *const core::ffi::c_char, (*$vm.0).argc);
        }
    };
}
/// VM_Warning, from the engine's table of the module it is used in
macro_rules! warning {
    ($vm:expr, $text:literal $(, $arg:expr)*) => {
        (env().warning)($vm.0, $text.as_ptr() $(, $arg)*)
    };
}
pub(crate) use {edict, field, global, parms, warning};

impl Vm {
    /// PRVM_G_FLOAT
    #[inline(always)]
    pub unsafe fn float(self, ofs: usize) -> f32 {
        *(*self.0).globals.fp.add(ofs)
    }
    /// (int)PRVM_G_FLOAT
    #[inline(always)]
    pub unsafe fn float_int(self, ofs: usize) -> c_int {
        float_to_int(self.float(ofs))
    }
    #[inline(always)]
    pub unsafe fn int(self, ofs: usize) -> c_int {
        *(*self.0).globals.ip.add(ofs)
    }
    #[inline(always)]
    pub unsafe fn vector(self, ofs: usize) -> Vec3 {
        get3((*self.0).globals.fp.add(ofs))
    }
    #[inline(always)]
    pub unsafe fn return_float(self, v: f32) {
        *(*self.0).globals.fp.add(OFS_RETURN) = v;
    }
    #[inline(always)]
    pub unsafe fn return_int(self, v: c_int) {
        *(*self.0).globals.ip.add(OFS_RETURN) = v;
    }
    #[inline(always)]
    pub unsafe fn return_vector(self, v: Vec3) {
        set3((*self.0).globals.fp.add(OFS_RETURN), v);
    }
    #[inline(always)]
    pub unsafe fn argc(self) -> c_int {
        (*self.0).argc
    }
    /// prog->error_cmd, which does not return
    #[inline(always)]
    pub unsafe fn error(self) -> unsafe extern "C" fn(*const c_char, ...) -> ! {
        match (*self.0).error_cmd {
            Some(f) => f,
            // every program has one
            None => std::process::abort(),
        }
    }
    /// PRVM_NUM_FOR_EDICT
    #[inline(always)]
    pub unsafe fn num_for(self, ed: *const prvm_edict_t) -> c_int {
        ed.offset_from((*self.0).edicts) as c_int
    }
    /// calls a function of the program with an edict as `self`, which it then has as before
    #[inline(always)]
    pub unsafe fn call_with_self(self, ed: *mut prvm_edict_t, function: c_int, error: &'static CStr) {
        let before = *global!(self, self_).cast::<c_int>();
        *global!(self, self_).cast::<c_int>() = self.num_for(ed);
        self.execute(function, error);
        *global!(self, self_).cast::<c_int>() = before;
    }
    /// prog->ExecuteProgram
    #[inline(always)]
    pub unsafe fn execute(self, function: c_int, error: &'static CStr) {
        if let Some(f) = (*self.0).ExecuteProgram {
            f(self.0, function as u32, error.as_ptr());
        }
    }
    /// v_forward, v_right and v_up as the columns of a matrix that go forward, left and up
    #[inline(always)]
    pub unsafe fn directions(self) -> [Vec3; 3] {
        [get3(global!(self, v_forward)), get3(global!(self, v_right)).map(|x| -x), get3(global!(self, v_up))]
    }
    /// v_forward, v_right and v_up from a matrix; its origin
    #[inline(always)]
    pub unsafe fn set_directions(self, m: &Matrix4x4) -> Vec3 {
        let [forward, left, up, origin] = columns(m);
        set3(global!(self, v_forward), forward);
        set3(global!(self, v_right), left.map(|x| -x));
        set3(global!(self, v_up), up);
        origin
    }
}

/// # Safety
/// `p` points to three floats
#[inline(always)]
pub unsafe fn get3(p: *const f32) -> Vec3 {
    [*p, *p.add(1), *p.add(2)]
}
/// # Safety
/// `p` points to three floats
#[inline(always)]
pub unsafe fn set3(p: *mut f32, v: Vec3) {
    *p = v[0];
    *p.add(1) = v[1];
    *p.add(2) = v[2];
}

/// Matrix4x4_ToVectors: forward, left, up, origin
#[inline(always)]
pub fn columns(m: &Matrix4x4) -> [Vec3; 4] {
    core::array::from_fn(|c| [m.m[0][c], m.m[1][c], m.m[2][c]])
}
/// Matrix4x4_FromVectors
#[inline(always)]
pub fn from_columns([x, y, z]: [Vec3; 3], t: Vec3) -> Matrix4x4 {
    let row = |i: usize| [x[i], y[i], z[i], t[i]];
    Matrix4x4 { m: [row(0), row(1), row(2), [0.0, 0.0, 0.0, 1.0]] }
}

/// reads the cache line at `p` ahead of time; `p` may be anything
#[inline(always)]
pub fn prefetch<T>(p: *const T) {
    #[cfg(target_arch = "x86_64")]
    // SAFETY: a hint, which can't fault
    unsafe {
        core::arch::x86_64::_mm_prefetch::<{ core::arch::x86_64::_MM_HINT_T0 }>(p as *const i8)
    };
    #[cfg(not(target_arch = "x86_64"))]
    let _ = p;
}

/// cvar->integer != 0
///
/// # Safety
/// a cvar of the engine
#[inline(always)]
pub unsafe fn on(cvar: *const cvar_s) -> bool {
    (*cvar).integer != 0
}

/// VM_GenerateFrameGroupBlend: which animations an edict has, and how much of each
#[inline(always)]
pub unsafe fn framegroupblend(vm: Vm, ed: *const prvm_edict_t) -> [framegroupblend_t; 4] {
    let lerp = [*field!(vm, ed, lerpfrac), *field!(vm, ed, lerpfrac3), *field!(vm, ed, lerpfrac4)];
    let g = |frame: *const f32, start: *const f32, lerp: f32| framegroupblend_t { frame: float_to_int(*frame), lerp, start: *start as f64 };
    [
        // what the others leave
        g(field!(vm, ed, frame), field!(vm, ed, frame1time), 1.0 - lerp[0] - lerp[1] - lerp[2]),
        g(field!(vm, ed, frame2), field!(vm, ed, frame2time), lerp[0]),
        g(field!(vm, ed, frame3), field!(vm, ed, frame3time), lerp[1]),
        g(field!(vm, ed, frame4), field!(vm, ed, frame4time), lerp[2]),
    ]
}

/// Has VM_UpdateEdictSkeleton nothing to do? Nearly no edict has a skeleton of the game's or changes its model.
#[inline(always)]
pub unsafe fn skeleton_is_current(vm: Vm, ed: *mut prvm_edict_t, model: *const model_t) -> bool {
    let skeleton: *const skeleton_t = &raw const (*(*ed).priv_.server).skeleton;
    (*skeleton).model == model && (*skeleton).relativetransforms.is_null() && (model.is_null() || (*model).num_bones == 0 || float_to_int(*field!(vm, ed, skeletonindex)) <= 0)
}

/// Matrix4x4_CreateFromQuakeEntity for any scale: for angles that are 0 the C stores 0 and not 0 * scale, which is
/// something else if the scale is negative or not a number.
#[inline]
pub fn from_angles(origin: Vec3, angles: Vec3, scale: f32) -> Matrix4x4 {
    let mut m = Matrix4x4::from_quake_entity(origin, angles, scale);
    if angles[2] == 0.0 {
        m.m[2][1] = 0.0;
        if angles[0] == 0.0 {
            m.m[0][2] = 0.0;
            m.m[1][2] = 0.0;
            m.m[2][0] = 0.0;
            if angles[1] == 0.0 {
                m.m[0][1] = 0.0;
                m.m[1][0] = 0.0;
            }
        }
    }
    m
}

/// findradius: links the edicts nearer to `org` than the root of `radius2` through a field, returns the last
#[inline(always)]
pub unsafe fn chain_near(vm: Vm, touched: &[*mut prvm_edict_t], chainfield: isize, org: Vec3, radius2: f32, solid_only: bool, to_box: bool) -> c_int {
    let mut chain = 0;
    for (i, &ed) in touched.iter().enumerate() {
        if let Some(&next) = touched.get(i + 2) {
            prefetch(field!(vm, next, origin));
            prefetch(field!(vm, next, mins));
        }
        if solid_only && *field!(vm, ed, solid) == 0.0 {
            continue;
        }
        let (o, mins, maxs) = (get3(field!(vm, ed, origin)), get3(field!(vm, ed, mins)), get3(field!(vm, ed, maxs)));
        let d: Vec3 = core::array::from_fn(|i| {
            let d = org[i] - o[i];
            if to_box {
                // to the nearest point of the box
                d - if d >= mins[i] { if d < maxs[i] { d } else { maxs[i] } } else { mins[i] }
            } else {
                // to its middle
                d + -0.5 * mins[i] + -0.5 * maxs[i]
            }
        });
        if d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < radius2 {
            *(*ed).fields.ip.offset(chainfield) = chain;
            chain = vm.num_for(ed);
        }
    }
    chain
}
