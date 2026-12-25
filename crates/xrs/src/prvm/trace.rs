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

//! Statements and call stacks as text: disassembly, stack traces, crash reports and coverage messages.

use super::engine::*;
use super::print::xrs_prvm_globalstring;
use crate::progs::find::xrs_progs_findfunction;
use crate::progs::load::Statement;
use crate::progs::types::strlcpy;
use core::ffi::{c_char, c_int, CStr};

const OP_IF: u32 = 49;
const OP_IFNOT: u32 = 50;
const OP_GOTO: u32 = 61;

/// The names of the opcodes the interpreter has, with a colour for what they do; empty for the others.
#[rustfmt::skip]
static OPNAMES: [&CStr; 229] = [
    c"^5DONE", c"MUL_F", c"MUL_V", c"MUL_FV", c"MUL_VF", c"DIV_F", c"ADD_F", c"ADD_V", c"SUB_F", c"SUB_V",
    c"^2EQ_F", c"^2EQ_V", c"^2EQ_S", c"^2EQ_E", c"^2EQ_FNC", c"^2NE_F", c"^2NE_V", c"^2NE_S", c"^2NE_E",
    c"^2NE_FNC", c"^2LE_F", c"^2GE_F", c"^2LT_F", c"^2GT_F", c"^6LOAD_F", c"^6LOAD_V", c"^6LOAD_S", c"^6LOAD_ENT",
    c"^6LOAD_FLD", c"^6LOAD_FNC", c"^1ADDRESS", c"STORE_F", c"STORE_V", c"STORE_S", c"STORE_ENT", c"STORE_FLD",
    c"STORE_FNC", c"^1STOREP_F", c"^1STOREP_V", c"^1STOREP_S", c"^1STOREP_ENT", c"^1STOREP_FLD", c"^1STOREP_FNC",
    c"^5RETURN", c"^2NOT_F", c"^2NOT_V", c"^2NOT_S", c"^2NOT_ENT", c"^2NOT_FNC", c"^5IF", c"^5IFNOT", c"^3CALL0",
    c"^3CALL1", c"^3CALL2", c"^3CALL3", c"^3CALL4", c"^3CALL5", c"^3CALL6", c"^3CALL7", c"^3CALL8", c"^1STATE",
    c"^5GOTO", c"^2AND_F", c"^2OR_F", c"BITAND_F", c"BITOR_F", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"",
    c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"",
    c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"", c"STORE_I", c"", c"", c"ADD_I",
    c"ADD_FI", c"ADD_IF", c"SUB_I", c"SUB_FI", c"SUB_IF", c"CONV_ITOF", c"CONV_FTOI", c"", c"", c"^6LOAD_I",
    c"^1STOREP_I", c"", c"", c"BITAND_I", c"BITOR_I", c"MUL_I", c"DIV_I", c"EQ_I", c"NE_I", c"", c"", c"NOT_I",
    c"DIV_VF", c"", c"RSHIFT_I", c"LSHIFT_I", c"GLOBALADDRESS", c"ADD_PIW", c"LOADA_F", c"LOADA_V", c"LOADA_S",
    c"LOADA_ENT", c"LOADA_FLD", c"LOADA_FNC", c"LOADA_I", c"STORE_P", c"^6FIELD_P", c"LOADP_F", c"LOADP_V",
    c"LOADP_S", c"LOADP_ENT", c"LOADP_FLD", c"LOADP_FNC", c"LOADP_I", c"LE_I", c"GE_I", c"LT_I", c"GT_I", c"LE_IF",
    c"GE_IF", c"LT_IF", c"GT_IF", c"LE_FI", c"GE_FI", c"LT_FI", c"GT_FI", c"EQ_IF", c"EQ_FI", c"", c"", c"", c"",
    c"MUL_IF", c"MUL_FI", c"MUL_VI", c"", c"DIV_IF", c"DIV_FI", c"BITAND_IF", c"BITOR_IF", c"BITAND_FI",
    c"BITOR_FI", c"AND_I", c"OR_I", c"AND_IF", c"OR_IF", c"AND_FI", c"OR_FI", c"NE_IF", c"NE_FI", c"GSTOREP_I",
    c"GSTOREP_F", c"GSTOREP_ENT", c"GSTOREP_FLD", c"GSTOREP_S", c"GSTOREP_FNC", c"GSTOREP_V", c"GADDRESS",
    c"GLOAD_I", c"GLOAD_F", c"GLOAD_FLD", c"GLOAD_ENT", c"GLOAD_S", c"GLOAD_FNC", c"BOUNDCHECK", c"", c"", c"", c"",
    c"GLOAD_V", c"", c"", c"", c"", c"", c"", c"", c"", c"^2LE_U", c"^2LT_U", c"DIV_U", c"RSHIFT_U",
];

/// the source line and column of a statement; 0 if they aren't known
unsafe fn line_of(numbers: *const c_int, prog: *const Prog, statement: c_int) -> c_int {
    if numbers.is_null() || statement < 0 || statement >= (*prog).progs_numstatements {
        0
    } else {
        *numbers.add(statement as usize)
    }
}

/// PRVM_PrintStatement
///
/// # Safety
/// `n` is a statement of the loaded program `prog`, which has an xfunction.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_printstatement(prog: *mut Prog, n: c_int) {
    let s = *(*prog).statements.cast::<Statement>().add(n as usize);
    let mut buf = Buf::<LINE>::new();
    say!(c"s%i: ", n);
    if !(*prog).statement_linenums.is_null() {
        let file = get_string(prog, (*(*prog).xfunction).s_file);
        let line = line_of((*prog).statement_linenums, prog, n);
        if (*prog).statement_columnnums.is_null() {
            say!(c"%s:%i: ", file, line);
        } else {
            say!(c"%s:%i:%i: ", file, line, line_of((*prog).statement_columnnums, prog, n));
        }
    }
    if (*env().statementprofiling).integer != 0 {
        say!(c"%7.0f ", *(*prog).statement_profile.add(n as usize));
    }
    let mut name = OPNAMES.get(s.op as usize).map_or(c"", |n| n).as_ptr();
    if *name == 0 {
        print_to!(buf, c"OPCODE_%u", s.op);
        name = buf.ptr();
    }
    say!(c"%s ", name);
    // the colour has no width
    let width = strlen(name) - if *name == b'^' as c_char { 2 } else { 0 };
    for _ in width..10 {
        say!(c" ");
    }

    let mut global = |ofs: c_int, format: &CStr| {
        if ofs >= 0 {
            xrs_prvm_globalstring(prog, ofs, true, buf.ptr(), LINE);
            Con_Printf(format.as_ptr(), buf.ptr());
        }
    };
    let [a, b, c] = s.operand;
    if s.op == OP_GOTO {
        say!(c"statement %i", n + a);
    } else {
        global(a, c"%s");
    }
    if s.op == OP_IF || s.op == OP_IFNOT {
        say!(c", statement %i", n + b);
    } else {
        global(b, c", %s");
    }
    global(c, c", %s");
    say!(c"\n");
}

/// PRVM_PrintFunctionStatements: a function's disassembly
pub unsafe fn print_function(prog: *mut Prog, name: *const c_char) {
    let func = xrs_progs_findfunction(prog, name);
    if func.is_null() {
        say!(c"%s progs: no function named %s\n", (*prog).name, name);
        return;
    }
    let first = (*func).first_statement;
    if first < 0 {
        say!(c"%s progs: function %s is builtin #%i\n", (*prog).name, name, first.wrapping_neg());
        return;
    }
    // it ends where the next one starts
    let starts = (0..(*prog).numfunctions as usize).map(|i| (*(*prog).functions.add(i)).first_statement);
    let end = starts.filter(|&s| s > first).fold((*prog).numstatements, c_int::min);
    let (start, locals) = ((*func).parm_start, (*func).locals);
    say!(c"%s progs: disassembly of function %s (statements %i-%i, locals %i-%i):\n", (*prog).name, name, first, end, start, start.wrapping_add(locals).wrapping_sub(1));
    (*prog).xfunction = func;
    let keep_profile = (*env().coverage).integer & 4 != 0;
    for i in first..end {
        xrs_prvm_printstatement(prog, i);
        if !keep_profile {
            *(*prog).statement_profile.add(i as usize) = 0.0;
        }
    }
    if keep_profile {
        say!(c"Collecting statement coverage, not flushing statement profile.\n");
    }
}

/// puts the running function on top of the stack, where the traces read it
unsafe fn complete_stack(prog: *mut Prog) {
    let top = &mut (*prog).stack[(*prog).depth as usize];
    top.s = (*prog).xstatement;
    top.f = (*prog).xfunction;
}

/// PRVM_StackTrace
///
/// # Safety
/// `prog` is a loaded program.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_stacktrace(prog: *mut Prog) {
    complete_stack(prog);
    for i in (1..=(*prog).depth).rev() {
        let f = (*prog).stack[i as usize].f;
        let s = (*prog).stack[i as usize].s;
        if f.is_null() {
            say!(c"<NULL FUNCTION>\n");
            continue;
        }
        let (file, name) = (get_string(prog, (*f).s_file), get_string(prog, (*f).s_name));
        let at = s.wrapping_sub((*f).first_statement);
        let line = line_of((*prog).statement_linenums, prog, s);
        if (*prog).statement_linenums.is_null() {
            say!(c"%12s : %s : statement %i\n", file, name, at);
        } else if (*prog).statement_columnnums.is_null() {
            say!(c"%12s:%i : %s : statement %i\n", file, line, name, at);
        } else {
            say!(c"%12s:%i:%i : %s : statement %i\n", file, line, line_of((*prog).statement_columnnums, prog, s), name, at);
        }
    }
}

/// PRVM_ShortStackTrace: as much of the call stack as fits in `buf`, in one line
///
/// # Safety
/// `prog` is NULL or a loaded program, `buf` has `size` bytes, not 0.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_shortstacktrace(prog: *mut Prog, buf: *mut c_char, size: usize) {
    let print = progs_env().snprintf;
    if prog.is_null() {
        strlcpy(c"PRVM_ShortStackTrace", line!(), buf, c"<NO PROG>".as_ptr(), size);
        return;
    }
    let mut len = print(buf, size, c"(%s) ".as_ptr(), (*prog).name).max(0) as usize;
    complete_stack(prog);
    let mut entry = Buf::<1024>::new();
    for i in (1..=(*prog).depth).rev() {
        let f = (*prog).stack[i as usize].f;
        if f.is_null() {
            print_to!(entry, c"<NULL> ");
        } else {
            let at = (*prog).stack[i as usize].s.wrapping_sub((*f).first_statement);
            print_to!(entry, c"%s:%s(%i) ", get_string(prog, (*f).s_file), get_string(prog, (*f).s_name), at);
        }
        let n = strlen(entry.ptr());
        let room = size - len;
        core::ptr::copy_nonoverlapping(entry.ptr(), buf.add(len), n.min(room - 1));
        *buf.add(len + n.min(room - 1)) = 0;
        if n >= room {
            say!(c"^3%s: src string unterminated or truncated to %lu bytes: \"%s\"\n", c"dp_stpecpy".as_ptr(), (room - 1) as core::ffi::c_ulong, buf.add(len));
            return;
        }
        len += n;
    }
}

/// PRVM_PrintState: the last statements before the one a program is at (or a caller `stack_index` above), and the
/// call stack
///
/// # Safety
/// `prog` is a loaded program.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_printstate(prog: *mut Prog, stack_index: c_int) {
    let mut at = ((*prog).xfunction, (*prog).xstatement);
    if stack_index > 0 && stack_index <= (*prog).depth {
        let entry = &(*prog).stack[((*prog).depth - stack_index) as usize];
        at = (entry.f, entry.s);
    }
    if !(*prog).statestring.is_null() {
        say!(c"Caller-provided information: %s\n", (*prog).statestring);
    }
    let (func, statement) = at;
    if !func.is_null() {
        // a builtin has no statements: its first_statement is negative
        let first = (*func).first_statement.max(0);
        for i in statement.saturating_sub(7).max(first)..=statement.min((*prog).numstatements - 1) {
            xrs_prvm_printstatement(prog, i);
        }
    }
    xrs_prvm_stacktrace(prog);
}

/// PRVM_Crash without the reset of the program, which is returned if one crashed
///
/// # Safety
/// The engine is initialised.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_crash() -> *mut Prog {
    let running = |which: &usize| {
        let prog = program(*which);
        (*prog).loaded && (*prog).depth > 0
    };
    let Some(which) = (0..PROGRAMS).find(running) else { return core::ptr::null_mut() };
    let prog = program(which);
    say!(c"QuakeC crash report for %s:\n", (*prog).name);
    xrs_prvm_printstate(prog, 0);
    // it won't be asked to shut down
    match which {
        SERVER => (*prog).funcoffsets.SV_Shutdown = 0,
        CLIENT => (*prog).funcoffsets.CSQC_Shutdown = 0,
        _ => {}
    }
    if (*env().errordump).integer != 0 && which != MENU {
        let mut name = Buf::<1024>::new();
        print_to!(name, c"crash-%s.dmp", (*prog).name);
        (env().savegame)(prog, name.ptr());
    }
    prog
}

/// PRVM_WhereAmI
unsafe fn where_is(buf: &mut Buf<128>, prog: *mut Prog, func: *const Function, statement: c_int) {
    let (file, name) = (get_string(prog, (*func).s_file), get_string(prog, (*func).s_name));
    let at = statement.wrapping_sub((*func).first_statement);
    let line = line_of((*prog).statement_linenums, prog, statement);
    if (*prog).statement_linenums.is_null() {
        print_to!(buf, c"%s(%s, %i)", file, name, at);
    } else if (*prog).statement_columnnums.is_null() {
        print_to!(buf, c"%s:%i(%s, %i)", file, line, name, at);
    } else {
        print_to!(buf, c"%s:%i:%i(%s, %i)", file, line, line_of((*prog).statement_columnnums, prog, statement), name, at);
    }
}

/// PRVM_FunctionCoverageEvent
///
/// # Safety
/// `func` is a function of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_functioncoverage(prog: *mut Prog, func: *const Function) {
    (*prog).functions_covered += 1;
    let percent = (*prog).functions_covered as f64 * 100.0 / (*prog).numfunctions as f64;
    say!(c"prvm_coverage: %s just called %s for the first time. Coverage: %.2f%%.\n", (*prog).name, get_string(prog, (*func).s_name), percent);
}

/// PRVM_ExplicitCoverageEvent (the builtin coverage()), PRVM_StatementCoverageEvent
///
/// # Safety
/// `func` is a function of the loaded program `prog`.
#[no_mangle]
pub unsafe extern "C" fn xrs_prvm_statementcoverage(prog: *mut Prog, func: *const Function, statement: c_int, explicit: bool) {
    let mut at = Buf::<128>::new();
    where_is(&mut at, prog, func, statement);
    if explicit {
        (*prog).explicit_covered += 1;
        let percent = (*prog).explicit_covered as f64 * 100.0 / (*prog).numexplicitcoveragestatements as f64;
        say!(c"prvm_coverage: %s just executed a coverage() statement at %s for the first time. Coverage: %.2f%%.\n", (*prog).name, at.ptr(), percent);
    } else {
        (*prog).statements_covered += 1;
        let percent = (*prog).statements_covered as f64 * 100.0 / (*prog).numstatements as f64;
        say!(c"prvm_coverage: %s just executed a statement at %s for the first time. Coverage: %.2f%%.\n", (*prog).name, at.ptr(), percent);
    }
}
