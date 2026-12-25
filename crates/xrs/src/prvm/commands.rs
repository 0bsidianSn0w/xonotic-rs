// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), David Knapp (Cloudwalk),
// Dale Weiler (graphitemaster) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_edict.c and prvm_exec.c of DarkPlaces; the original copyright and licence above carry over to
// this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! The console commands prvm_* and sv_cmd, cl_cmd and menu_cmd. PRVM_Init (C) registers them.

use super::debug::{self, Point};
use super::engine::*;
use super::print::{print_fields, print_globals, xrs_prvm_printedict};
use super::profile::{call_profile, xrs_prvm_profile};
use super::trace::print_function;
use crate::progs::find::{xrs_progs_findfield, xrs_progs_findglobal};
use crate::progs::parse::xrs_progs_parseepair;
use crate::progs::strings::xrs_progs_settempstring;
use crate::progs::value::{xrs_progs_uglyvaluestring, xrs_progs_valuestring};
use crate::qcvm::PARM0;
use core::ffi::{c_char, c_int, c_void, CStr};
use core::ptr::{null, null_mut};

/// PRVM_ProgFromString: NULL if there is no program of that name
unsafe fn program_named(name: *const c_char) -> *mut Prog {
    match text(name) {
        b"server" => program(SERVER),
        b"client" => program(CLIENT),
        b"menu" if env().has_menu => program(MENU),
        _ => null_mut(),
    }
}

/// PRVM_FriendlyProgFromString: a loaded program, or None after a message
unsafe fn loaded_program(name: *const c_char) -> Option<*mut Prog> {
    let prog = program_named(name);
    if prog.is_null() {
        say!(c"%s: unknown program name\n", name);
        return None;
    }
    if !(*prog).loaded {
        say!(c"%s: program is not loaded\n", name);
        return None;
    }
    Some(prog)
}

/// The program that is the command's first argument. None after a message if it isn't loaded, or if the command has
/// less than `min` or more than `max` arguments (with its name).
unsafe fn arguments(cmd: &CmdState, min: c_int, max: c_int, usage: &CStr) -> Option<*mut Prog> {
    if cmd.argc < min || cmd.argc > max {
        Con_Printf(c"%s".as_ptr(), usage.as_ptr());
        return None;
    }
    loaded_program(cmd.argv(1))
}

/// an argument that may be left out: the last one
fn optional(cmd: &CmdState, i: usize) -> *const c_char {
    if cmd.argc as usize > i {
        cmd.argv(i)
    } else {
        null()
    }
}

/// `$name(cmd)` for the engine. `cmd` is the state of the command that runs.
macro_rules! commands {
    ($($(#[$doc:meta])* fn $name:ident($cmd:ident) $body:block)*) => {$(
        $(#[$doc])*
        ///
        /// # Safety
        /// `cmd` runs this command.
        #[no_mangle]
        pub unsafe extern "C" fn $name(cmd: *const CmdState) {
            let $cmd = &*cmd;
            $body
        }
    )*};
}

commands! {
    /// PRVM_ED_PrintEdicts_f
    fn xrs_prvm_edicts_f(cmd) {
        let Some(prog) = arguments(cmd, 2, 3, c"prvm_edicts <program name> <optional field name wildcard>\n") else { return };
        say!(c"%s: %i entities\n", (*prog).name, (*prog).num_edicts);
        for i in 0..(*prog).num_edicts {
            xrs_prvm_printedict(prog, edict_num(prog, i), optional(cmd, 2));
        }
    }

    /// PRVM_ED_PrintEdict_f
    fn xrs_prvm_edict_f(cmd) {
        let Some(prog) = arguments(cmd, 3, 4, c"prvm_edict <program name> <edict number> <optional field name wildcard>\n") else { return };
        let i = atoi(cmd.argv(2));
        if i >= (*prog).num_edicts {
            say!(c"Bad edict number\n");
            return;
        }
        xrs_prvm_printedict(prog, edict_num(prog, i), optional(cmd, 3));
    }

    /// PRVM_ED_Count_f
    fn xrs_prvm_edictcount_f(cmd) {
        let Some(prog) = arguments(cmd, 2, 2, c"prvm_count <program name>\n") else { return };
        callback!(prog, count_edicts);
    }

    /// PRVM_ED_EdictGet_f: a field to the console or a cvar
    fn xrs_prvm_edictget_f(cmd) {
        let Some(prog) = arguments(cmd, 4, 5, c"prvm_edictget <program name> <edict number> <field> [<cvar>]\n") else { return };
        let ed = edict_num(prog, atoi(cmd.argv(2)));
        let key = xrs_progs_findfield(prog, cmd.argv(3));
        if key.is_null() {
            say!(c"Key %s not found !\n", cmd.argv(3));
            return;
        }
        give_value(cmd, prog, key, (*ed).fields.ip, 4, c"prvm_edictget");
    }

    /// PRVM_ED_GlobalGet_f: a global to the console or a cvar
    fn xrs_prvm_globalget_f(cmd) {
        let Some(prog) = arguments(cmd, 3, 4, c"prvm_globalget <program name> <global> [<cvar>]\n") else { return };
        let Some(key) = global(prog, cmd) else { return };
        give_value(cmd, prog, key, (*prog).globals.ip, 3, c"prvm_globalget");
    }

    /// PRVM_ED_EdictSet_f
    fn xrs_prvm_edictset_f(cmd) {
        if cmd.argc == 4 {
            // no value: shows it
            xrs_prvm_edictget_f(cmd);
            return;
        }
        let Some(prog) = arguments(cmd, 5, 5, c"prvm_edictset <program name> <edict number> <field> <value>\n") else { return };
        let ed = edict_num(prog, atoi(cmd.argv(2)));
        let key = xrs_progs_findfield(prog, cmd.argv(3));
        if key.is_null() {
            say!(c"Key %s not found!\n", cmd.argv(3));
        } else {
            set_value(prog, ed, key, cmd.argv(4));
        }
    }

    /// PRVM_GlobalSet_f
    fn xrs_prvm_globalset_f(cmd) {
        let Some(prog) = arguments(cmd, 4, 4, c"prvm_globalset <program name> <global name> <value>\n") else { return };
        let Some(key) = global(prog, cmd) else { return };
        set_value(prog, null_mut(), key, cmd.argv(3));
    }

    /// PRVM_Global_f
    fn xrs_prvm_global_f(cmd) {
        let Some(prog) = arguments(cmd, 3, 3, c"prvm_global <program name> <global name>\n") else { return };
        let Some(key) = global(prog, cmd) else { return };
        let mut value = Buf::<LINE>::new();
        xrs_progs_valuestring(prog, (*key).type_, (*prog).globals.ip.add((*key).ofs as usize), value.ptr(), LINE);
        say!(c"%s: %s\n", cmd.argv(2), value.ptr());
    }

    /// PRVM_Fields_f
    fn xrs_prvm_fields_f(cmd) {
        let Some(prog) = arguments(cmd, 2, 2, c"prvm_fields <program name>\n") else { return };
        print_fields(prog);
    }

    /// PRVM_Globals_f
    fn xrs_prvm_globals_f(cmd) {
        let Some(prog) = arguments(cmd, 2, 3, c"prvm_globals <program name> <optional name wildcard>\n") else { return };
        print_globals(prog, optional(cmd, 2));
    }

    /// PRVM_PrintFunction_f
    fn xrs_prvm_printfunction_f(cmd) {
        let Some(prog) = arguments(cmd, 3, 3, c"usage: prvm_printfunction <program name> <function name>\n") else { return };
        print_function(prog, cmd.argv(2));
    }

    /// PRVM_CallProfile_f
    fn xrs_prvm_callprofile_f(cmd) {
        let Some(prog) = arguments(cmd, 2, 2, c"prvm_callprofile <program name>\n") else { return };
        call_profile(prog);
    }

    /// PRVM_Profile_f
    fn xrs_prvm_profile_f(cmd) {
        profile(cmd, false, c"prvm_profile <program name>\n");
    }

    /// PRVM_ChildProfile_f
    fn xrs_prvm_childprofile_f(cmd) {
        profile(cmd, true, c"prvm_childprofile <program name>\n");
    }

    /// PRVM_Breakpoint_f
    fn xrs_prvm_breakpoint_f(cmd) {
        point(cmd, 3, c"prvm_breakpoint <program name> <function name | statement>\n", |_| Point::Break);
    }

    /// PRVM_GlobalWatchpoint_f
    fn xrs_prvm_globalwatchpoint_f(cmd) {
        point(cmd, 3, c"prvm_globalwatchpoint <program name> <global name>\n", |_| Point::Global);
    }

    /// PRVM_EdictWatchpoint_f
    fn xrs_prvm_edictwatchpoint_f(cmd) {
        point(cmd, 4, c"prvm_edictwatchpoint <program name> <edict number> <field name>\n", |cmd| Point::Field(atoi(cmd.argv(2))));
    }

    /// sv_cmd
    fn xrs_prvm_sv_cmd_f(cmd) {
        game_command(cmd, c"server", c"sv_cmd");
    }

    /// cl_cmd
    fn xrs_prvm_cl_cmd_f(cmd) {
        game_command(cmd, c"client", c"cl_cmd");
    }

    /// menu_cmd
    fn xrs_prvm_menu_cmd_f(cmd) {
        game_command(cmd, c"menu", c"menu_cmd");
    }
}

/// the global that is the command's second argument, or None after a message
unsafe fn global(prog: *mut Prog, cmd: &CmdState) -> Option<*const Def> {
    let def = xrs_progs_findglobal(prog, cmd.argv(2));
    if def.is_null() {
        say!(c"No global '%s' in %s!\n", cmd.argv(2), cmd.argv(1));
        return None;
    }
    Some(def)
}

/// a value to the cvar that is argument `to`, or to the console without that
unsafe fn give_value(cmd: &CmdState, prog: *mut Prog, key: *const Def, values: *const c_int, to: usize, command: &CStr) {
    let mut value = Buf::<LINE>::new();
    xrs_progs_uglyvaluestring(prog, (*key).type_, values.add((*key).ofs as usize), value.ptr(), LINE);
    let name = optional(cmd, to);
    if name.is_null() {
        say!(c"%s\n", value.ptr());
        return;
    }
    let cvars = cmd.cvars as *mut c_void;
    let var = (env().findvar)(cvars, name, cmd.cvars_flagsmask);
    if var.is_null() || !(env().readonly)(var, command.as_ptr()) {
        (env().getvar)(cvars, name, value.ptr(), cmd.cvars_flagsmask, null());
    }
}

/// PRVM_ED_ParseEpair
unsafe fn set_value(prog: *mut Prog, ed: *mut Edict, key: *const Def, value: *const c_char) {
    let mut bad = 0;
    if xrs_progs_parseepair(prog, ed, key, value, true, &mut bad) < 0 {
        edict_num(prog, bad); // raises the error
    }
}

unsafe fn profile(cmd: &CmdState, with_children: bool, usage: &CStr) {
    if (*env().coverage).integer & 1 != 0 {
        say!(c"Collecting function coverage, cannot profile - sorry!\n");
        return;
    }
    let Some(prog) = arguments(cmd, 2, 3, usage) else { return };
    let lines = if cmd.argc == 3 { atoi(cmd.argv(2)) } else { 1 << 30 };
    xrs_prvm_profile(prog, lines, 0.0, with_children);
}

/// Sets a break- or watchpoint to the last of `argc` arguments, for a program that needn't be loaded yet; or clears
/// it if only the program is given.
unsafe fn point(cmd: &CmdState, argc: c_int, usage: &CStr, kind: unsafe fn(&CmdState) -> Point) {
    if cmd.argc == 2 {
        if let Some(prog) = loaded_program(cmd.argv(1)) {
            debug::clear(prog, kind(cmd));
        }
        return;
    }
    if cmd.argc != argc {
        Con_Printf(c"%s".as_ptr(), usage.as_ptr());
        return;
    }
    let prog = program_named(cmd.argv(1));
    if !prog.is_null() {
        debug::set(prog, kind(cmd), cmd.argv(argc as usize - 1));
    }
}

/// PRVM_GameCommand: the rest of the line to the program's function GameCommand
unsafe fn game_command(cmd: &CmdState, which: &CStr, command: &CStr) {
    if cmd.argc < 1 {
        say!(c"%s text...\n", command.as_ptr());
        return;
    }
    let Some(prog) = loaded_program(which.as_ptr()) else { return };
    let f = (*prog).funcoffsets.GameCommand;
    if f == 0 {
        say!(c"%s program do not support GameCommand!\n", which.as_ptr());
        return;
    }
    let args = if cmd.args.is_null() { c"".as_ptr() } else { cmd.args };
    let restore = (*prog).tempstringsbuf.cursize;
    let num = xrs_progs_settempstring(prog, args, strlen(args));
    if num < 0 {
        error!(prog, c"PRVM_SetTempString %s: ran out of tempstring memory!", (*prog).name);
    }
    *(*prog).globals.ip.add(PARM0) = num;
    if let Some(execute) = (*prog).ExecuteProgram {
        execute(prog, f as u32, c"QC function GameCommand is missing".as_ptr());
    }
    (*prog).tempstringsbuf.cursize = restore;
}
