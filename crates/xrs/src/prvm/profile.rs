// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), David Knapp (Cloudwalk),
// Dale Weiler (graphitemaster) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_exec.c of DarkPlaces; the original copyright and licence above carry over to
// this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! prvm_profile, prvm_childprofile and prvm_callprofile: which functions cost the most. Printing resets the counts.
//!
//! The C searches the function with the highest count again for each line; here they are sorted once.

use super::engine::*;
use core::ffi::c_int;

/// the functions with a count above 0, the highest first, and in their order in the program if it is the same
unsafe fn ranking(prog: *const Prog, count: impl Fn(&Function) -> f64) -> Vec<(f64, *mut Function)> {
    let functions = (0..(*prog).numfunctions.max(0) as usize).map(|i| (*prog).functions.add(i));
    let mut ranking: Vec<_> = functions.map(|f| (count(&*f), f)).filter(|r| r.0 > 0.0).collect();
    ranking.sort_by(|a, b| b.0.total_cmp(&a.0));
    ranking
}

/// PRVM_CallProfile: the time spent in functions the engine called
pub unsafe fn call_profile(prog: *mut Prog) {
    say!(c"%s Call Profile:\n", (*prog).name);
    let mut sum = 0.0;
    for (time, f) in ranking(prog, |f| f.totaltime) {
        sum += time;
        say!(c"%9.4f %s\n", time, get_string(prog, (*f).s_name));
        (*f).totaltime = 0.0;
    }
    let now = (env().dirtytime)();
    say!(c"Total time since last profile reset: %9.4f\n", now - (*prog).profiletime);
    say!(c"       - used by QC code of this VM: %9.4f\n", sum);
    (*prog).profiletime = now;
}

/// PRVM_Profile: the `lines` most expensive functions, by what they cost themselves or with all they call. The cost
/// is time if that is measured (prvm_timeprofiling), or a count of statements and calls.
///
/// # Safety
/// `prog` is a loaded program.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_profile(prog: *mut Prog, lines: c_int, mintime: f64, with_children: bool) {
    let timed = (*env().timeprofiling).integer != 0;
    // a statement counts as about 0.1 us
    let min = if timed { mintime } else { mintime * 10000000.0 };
    if timed {
        say!(c"%s Profile:\n[CallCount]      [Time] [BuiltinTm] [Statement] [BuiltinCt] [TimeTotal] [StmtTotal] [BltnTotal] [self]\n", (*prog).name);
    } else {
        say!(c"%s Profile:\n[CallCount] [Statement] [BuiltinCt] [StmtTotal] [BltnTotal] [self]\n", (*prog).name);
    }
    let cost = |f: &Function| match (timed, with_children) {
        (true, true) if f.first_statement < 0 => f.tprofile,
        (true, true) => f.tprofile_total,
        (true, false) => f.tprofile + f.tbprofile,
        (false, true) => f.profile_total + f.builtinsprofile_total + f.callcount,
        (false, false) => f.profile + f.builtinsprofile + f.callcount,
    };
    for (line, (cost, f)) in ranking(prog, cost).into_iter().enumerate() {
        let f = &mut *f;
        if (line as i64) < lines as i64 && cost > min {
            print_line(prog, f, timed);
        }
        f.profile = 0.0;
        f.tprofile = 0.0;
        f.tbprofile = 0.0;
        f.builtinsprofile = 0.0;
        f.profile_total = 0.0;
        f.tprofile_total = 0.0;
        f.builtinsprofile_total = 0.0;
        f.callcount = 0.0;
    }
}

unsafe fn print_line(prog: *mut Prog, f: &Function, timed: bool) {
    let name = get_string(prog, f.s_name);
    match (timed, f.first_statement < 0) {
        (true, true) => say!(c"%11.0f %11.6f ------------- builtin ------------- %11.6f ----------- builtin ----------- %s\n", f.callcount, f.tprofile, f.tprofile, name),
        (true, false) => {
            let own = if f.tprofile_total > 0.0 { f.tprofile * 100.0 / f.tprofile_total } else { -99.99 };
            say!(c"%11.0f %11.6f %11.6f %11.0f %11.0f %11.6f %11.0f %11.0f %6.2f%% %s\n", f.callcount, f.tprofile, f.tbprofile, f.profile, f.builtinsprofile, f.tprofile_total, f.profile_total, f.builtinsprofile_total, own, name);
        }
        (false, true) => say!(c"%11.0f ----------------------- builtin ----------------------- %s\n", f.callcount, name),
        (false, false) => {
            let own = (f.profile + f.builtinsprofile) * 100.0 / (f.profile_total + f.builtinsprofile_total);
            say!(c"%11.0f %11.0f %11.0f %11.0f %11.0f %6.2f%% %s\n", f.callcount, f.profile, f.builtinsprofile, f.profile_total, f.builtinsprofile_total, own, name);
        }
    }
}
