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

//! DP_CSQC_SPAWNPARTICLE: particles as the particle_* globals say, or a set of them that was saved before, a theme.

use super::vm::*;
use core::cell::UnsafeCell;
use core::ffi::c_int;
use core::ptr::null_mut;

/// What of a particle a program can say: the particle_* globals, with alpha from 0 to 256 and colors as 0xRRGGBB.
#[derive(Clone, Copy, Default)]
struct Theme {
    /// for the slots of the themes: is this one in use?
    initialized: bool,
    qualityreduction: bool,
    /// ptype_t
    kind: u16,
    /// pblend_t
    blendmode: c_int,
    /// porientation_t
    orientation: c_int,
    color: [c_int; 2],
    tex: c_int,
    size: f32,
    sizeincrease: f32,
    alpha: f32,
    alphafade: f32,
    gravity: f32,
    bounce: f32,
    airfriction: f32,
    liquidfriction: f32,
    originjitter: f32,
    velocityjitter: f32,
    lifetime: f32,
    stretch: f32,
    staincolor: [c_int; 2],
    staintex: c_int,
    stainalpha: f32,
    stainsize: f32,
    delayspawn: f32,
    delaycollision: f32,
    angle: f32,
    spin: f32,
}

/// a color from three globals. Nothing keeps them from 0 to 255: the sum wraps.
fn pack(v: Vec3) -> c_int {
    let [r, g, b] = v.map(float_to_int);
    r.wrapping_shl(16).wrapping_add(g.wrapping_shl(8)).wrapping_add(b)
}
fn unpack(color: c_int) -> Vec3 {
    [16, 8, 0].map(|shift| (color >> shift & 0xFF) as f32)
}

impl Theme {
    /// VM_ResetParticleTheme: all but stainalpha and stainsize, which the C forgets
    fn reset(&mut self) {
        *self = Theme {
            initialized: true,
            // pt_static, PBLEND_ADD
            kind: 2,
            blendmode: 1,
            color: [0x808080, 0xFFFFFF],
            tex: 63,
            size: 2.0,
            alpha: 256.0,
            alphafade: 512.0,
            airfriction: 1.0,
            liquidfriction: 4.0,
            lifetime: 4.0,
            stretch: 1.0,
            staincolor: [-1; 2],
            staintex: -1,
            stainalpha: self.stainalpha,
            stainsize: self.stainsize,
            ..Theme::default()
        };
    }

    /// VM_CL_ParticleThemeToGlobals
    unsafe fn to_globals(&self, vm: Vm) {
        *global!(vm, particle_type) = self.kind as f32;
        *global!(vm, particle_blendmode) = self.blendmode as f32;
        *global!(vm, particle_orientation) = self.orientation as f32;
        set3(global!(vm, particle_color1), unpack(self.color[0]));
        set3(global!(vm, particle_color2), unpack(self.color[1]));
        *global!(vm, particle_tex) = self.tex as f32;
        *global!(vm, particle_size) = self.size;
        *global!(vm, particle_sizeincrease) = self.sizeincrease;
        *global!(vm, particle_alpha) = self.alpha / 256.0;
        *global!(vm, particle_alphafade) = self.alphafade / 256.0;
        *global!(vm, particle_time) = self.lifetime;
        *global!(vm, particle_gravity) = self.gravity;
        *global!(vm, particle_bounce) = self.bounce;
        *global!(vm, particle_airfriction) = self.airfriction;
        *global!(vm, particle_liquidfriction) = self.liquidfriction;
        *global!(vm, particle_originjitter) = self.originjitter;
        *global!(vm, particle_velocityjitter) = self.velocityjitter;
        *global!(vm, particle_qualityreduction) = self.qualityreduction as i32 as f32;
        *global!(vm, particle_stretch) = self.stretch;
        set3(global!(vm, particle_staincolor1), unpack(self.staincolor[0]));
        set3(global!(vm, particle_staincolor2), unpack(self.staincolor[1]));
        *global!(vm, particle_staintex) = self.staintex as f32;
        *global!(vm, particle_stainalpha) = self.stainalpha / 256.0;
        *global!(vm, particle_stainsize) = self.stainsize;
        *global!(vm, particle_delayspawn) = self.delayspawn;
        *global!(vm, particle_delaycollision) = self.delaycollision;
        *global!(vm, particle_angle) = self.angle;
        *global!(vm, particle_spin) = self.spin;
    }

    /// VM_CL_ParticleThemeFromGlobals
    #[inline(always)]
    unsafe fn from_globals(vm: Vm) -> Theme {
        Theme {
            initialized: true,
            qualityreduction: *global!(vm, particle_qualityreduction) != 0.0,
            kind: float_to_int(*global!(vm, particle_type)) as u16,
            blendmode: float_to_int(*global!(vm, particle_blendmode)),
            orientation: float_to_int(*global!(vm, particle_orientation)),
            color: [pack(get3(global!(vm, particle_color1))), pack(get3(global!(vm, particle_color2)))],
            tex: float_to_int(*global!(vm, particle_tex)),
            size: *global!(vm, particle_size),
            sizeincrease: *global!(vm, particle_sizeincrease),
            alpha: *global!(vm, particle_alpha) * 256.0,
            alphafade: *global!(vm, particle_alphafade) * 256.0,
            gravity: *global!(vm, particle_gravity),
            bounce: *global!(vm, particle_bounce),
            airfriction: *global!(vm, particle_airfriction),
            liquidfriction: *global!(vm, particle_liquidfriction),
            originjitter: *global!(vm, particle_originjitter),
            velocityjitter: *global!(vm, particle_velocityjitter),
            lifetime: *global!(vm, particle_time),
            stretch: *global!(vm, particle_stretch),
            staincolor: [pack(get3(global!(vm, particle_staincolor1))), pack(get3(global!(vm, particle_staincolor2)))],
            staintex: float_to_int(*global!(vm, particle_staintex)),
            stainalpha: *global!(vm, particle_stainalpha) * 256.0,
            stainsize: *global!(vm, particle_stainsize),
            delayspawn: *global!(vm, particle_delayspawn),
            delaycollision: *global!(vm, particle_delaycollision),
            angle: *global!(vm, particle_angle),
            spin: *global!(vm, particle_spin),
        }
    }

    /// CL_NewParticle: where the second to appear is kept, or null if there is no more room
    #[inline(always)]
    #[rustfmt::skip]
    unsafe fn spawn(&self, org: Vec3, dir: Vec3) -> *mut f32 {
        let p = (env().new_particle)(
            org.as_ptr(), self.kind, self.color[0], self.color[1], self.tex, self.size, self.sizeincrease, self.alpha, self.alphafade, self.gravity, self.bounce,
            org[0], org[1], org[2], dir[0], dir[1], dir[2], self.airfriction, self.liquidfriction, self.originjitter, self.velocityjitter, self.qualityreduction,
            self.lifetime, self.stretch, self.blendmode, self.orientation, self.staincolor[0], self.staincolor[1], self.staintex, self.stainalpha, self.stainsize,
            self.angle, self.spin, null_mut(),
        );
        if p.is_null() { null_mut() } else { &raw mut (*p).delayedspawn }
    }
}

/// The themes (vmpartspawner). None before the program has asked for them; the first is that of resetparticle.
struct Themes(UnsafeCell<Vec<Theme>>);
// SAFETY: programs only run in the main thread
unsafe impl Sync for Themes {}
static THEMES: Themes = Themes(UnsafeCell::new(Vec::new()));

/// The themes, or None with a warning if there are none. Nothing here calls the program while it has them.
#[inline(always)]
unsafe fn themes(vm: Vm, func: &core::ffi::CStr) -> Option<&'static mut [Theme]> {
    let themes = &mut *THEMES.0.get();
    if themes.is_empty() {
        warning!(vm, c"%s: particle spawner not initialized\n", func.as_ptr());
        return None;
    }
    Some(themes)
}
/// the theme of a number from the program
fn slot(themes: &mut [Theme], num: c_int) -> Option<&mut Theme> {
    usize::try_from(num).ok().and_then(|i| themes.get_mut(i))
}

/// #522 float(float max_themes) initparticlespawner
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_initparticlespawner(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_InitParticleSpawner", 0, 1);
    // (without a parameter the C also takes what is there)
    let count = vm.float_int(PARM0).clamp(4, 2048) as usize;
    let themes = &mut *THEMES.0.get();
    themes.clear();
    themes.resize(count, Theme::default());
    themes[0].reset();
    vm.return_float(1.0);
}

/// #523 void() resetparticle: the globals as they are usually
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_resetparticle(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ResetParticle", 0);
    if let Some(themes) = themes(vm, c"VM_CL_ResetParticle") {
        themes[0].to_globals(vm);
    }
}

/// #524 void(float themenum) particletheme: the globals from a theme
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_particletheme(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ParticleTheme", 1);
    let Some(themes) = themes(vm, c"VM_CL_ParticleTheme") else { return };
    let num = vm.float_int(PARM0);
    let mut from = 0;
    match slot(themes, num) {
        Some(theme) if theme.initialized => from = num as usize,
        Some(_) => warning!(vm, c"VM_CL_ParticleTheme: theme #%i not exists\n", num),
        None => warning!(vm, c"VM_CL_ParticleTheme: bad theme number %i\n", num),
    }
    themes[from].to_globals(vm);
}

/// #525 float() saveparticletheme, void(float themenum) updateparticletheme: a theme from the globals
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_particlethemesave(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ParticleThemeSave", 0, 1);
    let Some(themes) = themes(vm, c"VM_CL_ParticleThemeSave") else { return };
    if vm.argc() < 1 {
        match themes.iter().position(|t| !t.initialized) {
            Some(i) => {
                themes[i] = Theme::from_globals(vm);
                vm.return_float(i as f32);
            }
            None => {
                if themes.len() == 2048 {
                    warning!(vm, c"VM_CL_ParticleThemeSave: no free theme slots\n");
                } else {
                    warning!(vm, c"VM_CL_ParticleThemeSave: no free theme slots, try initparticlespawner() with highter max_themes\n");
                }
                vm.return_float(-1.0);
            }
        }
        return;
    }
    let num = vm.float_int(PARM0);
    match slot(themes, num) {
        Some(theme) => *theme = Theme::from_globals(vm),
        None => warning!(vm, c"VM_CL_ParticleThemeSave: bad theme number %i\n", num),
    }
}

/// #526 void(float themenum) freeparticletheme
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_particlethemefree(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_ParticleThemeFree", 1);
    let Some(themes) = themes(vm, c"VM_CL_ParticleThemeFree") else { return };
    let num = vm.float_int(PARM0);
    match slot(themes, num) {
        Some(theme) if num > 0 => {
            if theme.initialized {
                theme.reset();
                theme.initialized = false;
            } else {
                warning!(vm, c"VM_CL_ParticleThemeFree: theme #%i already freed\n", num);
                themes[0].to_globals(vm);
            }
        }
        _ => warning!(vm, c"VM_CL_ParticleThemeFree: bad theme number %i\n", num),
    }
}

/// The theme a particle is asked for: number `ofs` if there are that many parameters, else the globals. None, with a
/// warning and 0 as the result, if that isn't one. (A free one is not an error: it is as it was left.)
#[inline(always)]
unsafe fn asked_for(vm: Vm, func: &core::ffi::CStr, parms: c_int, ofs: usize) -> Option<Theme> {
    let Some(themes) = themes(vm, func) else {
        vm.return_float(0.0);
        return None;
    };
    if vm.argc() < parms {
        return Some(Theme::from_globals(vm));
    }
    let num = vm.float_int(ofs);
    match slot(themes, num) {
        Some(theme) if num > 0 => Some(*theme),
        _ => {
            warning!(vm, c"%s: bad theme number %i\n", func.as_ptr(), num);
            vm.return_float(0.0);
            None
        }
    }
}

/// #527 float(vector org, vector vel[, float theme]) spawnparticle: 1, or 0 if there is no more room
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_spawnparticle(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_SpawnParticle", 2, 3);
    let Some(theme) = asked_for(vm, c"VM_CL_SpawnParticle", 3, PARM2) else { return };
    let appears = theme.spawn(vm.vector(PARM0), vm.vector(PARM1));
    if appears.is_null() {
        vm.return_float(0.0);
        return;
    }
    if theme.delayspawn != 0.0 {
        *appears = ((*env().cl).time + theme.delayspawn as f64) as f32;
    }
    vm.return_float(1.0);
}

/// #528 float(vector org, vector vel, float delay, float collisiondelay[, float theme]) delayedparticle: always 0
///
/// # Safety
/// Called as a builtin.
#[no_mangle]
pub unsafe extern "C" fn xrs_clvm2_spawnparticledelayed(prog: *mut Prog) {
    let vm = Vm(prog);
    parms!(vm, "VM_CL_SpawnParticleDelayed", 4, 5);
    let Some(theme) = asked_for(vm, c"VM_CL_SpawnParticleDelayed", 5, PARM4) else { return };
    let appears = theme.spawn(vm.vector(PARM0), vm.vector(PARM1));
    if !appears.is_null() {
        *appears = ((*env().cl).time + vm.float(PARM2) as f64) as f32;
    }
    vm.return_float(0.0);
}
