// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Andreas Kirsch (Black), Rudolf Polzer (divVerent), David Knapp (Cloudwalk),
// Dale Weiler (graphitemaster) and bones_was_here
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/prvm_edict.c of DarkPlaces; the original copyright and licence above carry over to
// this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! Program files (progs.dat, csprogs.dat, menu.dat) to the program in memory.
//!
//! The result is the C's, byte for byte. Where the C would read past the end of the file, or keep an offset that
//! makes the interpreter or the engine access memory outside the globals or an entity's fields, loading fails with
//! an error instead: sections that don't fit in the file, defs and functions outside the globals or fields, and
//! negative operands of 32-bit statements.

use super::find::{build, table_bytes};
use super::strings::set_engine_string;
use super::types::*;
use crate::msg::crc::crc_block;
use crate::sys;
use core::ffi::{c_char, c_int, c_void};

const PROG_VERSION: i32 = 6;
const fn tag(a: &[u8; 4], b: &[u8; 4]) -> i32 {
    i32::from_le_bytes(*a) ^ i32::from_le_bytes(*b)
}
/// PROG_SECONDARYVERSION16, 32
pub const SECONDARY16: i32 = tag(b"1FTE", b"PROG");
pub const SECONDARY32: i32 = tag(b"1FTE", b"32B ");

/// what PRVM_Prog_Load raises, see PRVM_RaiseLoadError in prvm_edict.c
#[repr(i32)]
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LoadError {
    UnknownEngine = 1,
    Unsupported,
    Version,
    Strings,
    /// arg: which section
    Section,
    /// arg: function
    Function,
    /// arg: global def
    GlobalDef,
    /// arg: field def
    FieldDef,
    SaveGlobalField,
    EntityFields,
    /// arg of the next four: statement
    If,
    Goto,
    /// the message without the program's name
    Global3,
    Global,
    Empty,
    FallsOff,
}

/// prvm_required_field_t
#[repr(C)]
pub struct Required {
    pub type_: c_int,
    pub name: *const c_char,
}

/// mstatement_t (sys.rs has the opcode as an enum, which can't hold unknown ones)
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct Statement {
    pub op: u32,
    pub operand: [i32; 3],
}
const _: () = assert!(size_of::<Statement>() == size_of::<sys::mstatement_t>());

const OP_DONE: u32 = 0;
const OP_RETURN: u32 = 43;
const OP_IF: u32 = 49;
const OP_IFNOT: u32 = 50;
const OP_CALL0: u32 = 51;
const OP_GOTO: u32 = 61;
const OP_BOUNDCHECK: u32 = 211;
const NUMOPS: usize = 282;

/// the operands an opcode has
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Unknown,
    /// global, statement
    If,
    /// statement
    Goto,
    /// global, global, global
    Abc,
    /// Abc, and deprecated
    AbcOld,
    /// global, none, global
    AC,
    /// global, global, none
    AB,
    /// global
    A,
    /// A, but counts calls of the coverage builtin
    Call0,
}

static KINDS: [Kind; NUMOPS] = {
    let mut t = [Kind::Unknown; NUMOPS];
    // (first, last, kind); the opcodes of pr_comp.h
    let ranges: &[(usize, usize, Kind)] = &[
        (0, 0, Kind::A),
        (1, 30, Kind::Abc),    // MUL_F to ADDRESS
        (31, 36, Kind::AB),    // STORE_F to STORE_FNC
        (37, 42, Kind::Abc),   // STOREP_F to STOREP_FNC
        (43, 43, Kind::A),     // RETURN
        (44, 48, Kind::AC),    // NOT_F to NOT_FNC
        (49, 50, Kind::If),    // IF, IFNOT
        (51, 51, Kind::Call0), // CALL0
        (52, 59, Kind::A),     // CALL1 to CALL8
        (60, 60, Kind::AB),    // STATE
        (61, 61, Kind::Goto),  // GOTO
        (62, 65, Kind::Abc),   // AND_F to BITOR_F
        (113, 113, Kind::AB),  // STORE_I
        (116, 123, Kind::Abc), // ADD_I to CONV_FTOI
        (126, 127, Kind::Abc), // LOAD_I, STOREP_I
        (130, 135, Kind::Abc), // BITAND_I to NE_I
        (138, 139, Kind::Abc), // NOT_I, DIV_VF
        (141, 151, Kind::Abc), // RSHIFT_I to LOADA_I
        (152, 152, Kind::AB),  // STORE_P
        (153, 174, Kind::Abc), // LOAD_P to EQ_FI
        (179, 181, Kind::Abc), // MUL_IF to MUL_VI
        (183, 196, Kind::Abc), // DIV_IF to NE_FI
        (197, 203, Kind::AbcOld), // GSTOREP_I to GSTOREP_V
        (205, 210, Kind::AbcOld), // GLOAD_I to GLOAD_FNC
        (211, 211, Kind::Abc), // BOUNDCHECK
        (216, 216, Kind::AbcOld), // GLOAD_V
        (225, 228, Kind::Abc), // LE_U to RSHIFT_U
    ];
    let mut r = 0;
    while r < ranges.len() {
        let mut op = ranges[r].0;
        while op <= ranges[r].1 {
            t[op] = ranges[r].2;
            op += 1;
        }
        r += 1;
    }
    t
};

fn i32_at(data: &[u8], at: usize) -> i32 {
    i32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

/// `n` records of N bytes at `ofs`, if they are in the file
fn records<const N: usize>(data: &[u8], ofs: i32, n: i32) -> Option<&[[u8; N]]> {
    let (ofs, n) = (ofs as u32 as usize, n as u32 as usize);
    if n > i32::MAX as usize {
        return None;
    }
    let bytes = data.get(ofs..)?.get(..n.checked_mul(N)?)?;
    Some(bytes.as_chunks::<N>().0)
}

fn u16_of(r: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([r[at], r[at + 1]])
}

fn def16(r: &[u8; 8]) -> Def {
    Def { type_: u16_of(r, 0) as u32, ofs: u16_of(r, 2) as u32, s_name: i32_at(r, 4) }
}
fn def32(r: &[u8; 12]) -> Def {
    Def { type_: i32_at(r, 0) as u32, ofs: i32_at(r, 4) as u32, s_name: i32_at(r, 8) }
}
fn statement16(r: &[u8; 8]) -> Statement {
    // the opcode is sign extended, the operands are not
    Statement { op: u16_of(r, 0) as i16 as u32, operand: [u16_of(r, 2) as i32, u16_of(r, 4) as i32, u16_of(r, 6) as i32] }
}
fn statement32(r: &[u8; 16]) -> Statement {
    Statement { op: i32_at(r, 0) as u32, operand: [i32_at(r, 4), i32_at(r, 8), i32_at(r, 12)] }
}

/// Whether a def stays inside `limit` words. A void def is only a marker (end_sys_globals) and may be at the end.
fn def_ok(d: &Def, limit: usize) -> bool {
    let ty = d.type_ & !DEF_SAVEGLOBAL;
    d.ofs as usize + if ty == EV_VOID { 0 } else { type_size(ty) } <= limit
}

/// whether calling the function (PRVM_EnterFunction) stays inside `limit` globals
fn function_ok(f: &Function, limit: usize) -> bool {
    if f.first_statement < 0 {
        return true; // a builtin has no locals
    }
    let Ok(locals) = usize::try_from(f.locals) else { return false };
    let numparms = f.numparms.max(0) as usize;
    if numparms > f.parm_size.len() {
        return false;
    }
    let sizes = &f.parm_size[..numparms];
    let parms: usize = sizes.iter().map(|&s| s as usize).sum();
    let used = locals.max(parms);
    // parameters come from OFS_PARM0 + i * 3
    let sources = sizes.iter().enumerate().all(|(i, &s)| s == 0 || 4 + i * 3 + s as usize <= limit);
    used == 0 || (f.parm_start >= 0 && f.parm_start as usize + used <= limit && sources)
}

struct Loader<'a> {
    prog: *mut Prog,
    filename: *const c_char,
    data: &'a [u8],
    /// what the error is about
    arg: i32,
}

type Load = Result<(), LoadError>;

impl Loader<'_> {
    fn header(&self, i: usize) -> i32 {
        i32_at(self.data, i * 4)
    }

    fn fail(&mut self, arg: usize, e: LoadError) -> Load {
        self.arg = arg as i32;
        Err(e)
    }

    /// copies and checks the defs of a table that already has its memory
    unsafe fn defs<const N: usize>(&mut self, out: *mut Def, records: &[[u8; N]], read: impl Fn(&[u8; N]) -> Def, limit: usize, fields: bool) -> Load {
        for (i, r) in records.iter().enumerate() {
            let d = read(r);
            *out.add(i) = d;
            if fields && d.type_ & DEF_SAVEGLOBAL != 0 {
                return self.fail(i, LoadError::SaveGlobalField);
            }
            if !def_ok(&d, limit) {
                return self.fail(i, if fields { LoadError::FieldDef } else { LoadError::GlobalDef });
            }
        }
        Ok(())
    }

    /// converts the statements, checks their operands
    unsafe fn statements<const N: usize>(&mut self, records: &[[u8; N]], read: impl Fn(&[u8; N]) -> Statement) -> Load {
        let prog = self.prog;
        let func = c"PRVM_Prog_Load".as_ptr();
        let name = (*prog).name;
        let out = (*prog).statements as *mut Statement;
        let numstatements = records.len() as i32;
        let numglobals = (*prog).progs_numglobals as u32;
        let numfunctions = (*prog).progs_numfunctions;
        // the C compares signed numbers: a negative operand got through
        let global = |o: i32| (o as u32) < numglobals;
        let mut deprecated = false;
        for (i, r) in records.iter().enumerate() {
            let Statement { op, operand: [a, b, c] } = read(r);
            let kind = if (op as usize) < NUMOPS { KINDS[op as usize] } else { Kind::Unknown };
            let operand = match kind {
                Kind::Abc | Kind::AbcOld => {
                    if !(global(a) && global(b) && global(c)) {
                        return self.fail(i, LoadError::Global3);
                    }
                    if kind == Kind::AbcOld && !deprecated {
                        sys::Con_Printf(c"^3WARNING: %s: %s uses deprecated OP_G* instructions, which are unlikely to be used correctly. Proceed at your own risk.\n".as_ptr(), name, self.filename);
                        deprecated = true;
                    }
                    [a, b, c]
                }
                Kind::AB => {
                    if !(global(a) && global(b)) {
                        return self.fail(i, LoadError::Global);
                    }
                    if c != 0 {
                        sys::Con_DPrintf(c"%s: unexpected offset on binary opcode in %s\n".as_ptr(), func, name);
                    }
                    [a, b, -1]
                }
                Kind::AC => {
                    if !(global(a) && global(c)) {
                        return self.fail(i, LoadError::Global);
                    }
                    if b != 0 {
                        sys::Con_DPrintf(c"%s: unexpected offset on binary opcode in %s\n".as_ptr(), func, name);
                    }
                    [a, -1, c]
                }
                Kind::A | Kind::Call0 => {
                    if !global(a) {
                        return self.fail(i, LoadError::Global);
                    }
                    if kind == Kind::Call0 {
                        let f = *(*prog).globals.ip.add(a as usize);
                        if f >= 0 && f < numfunctions && (*(*prog).functions.add(f as usize)).first_statement == -642 {
                            (*prog).numexplicitcoveragestatements += 1;
                        }
                    }
                    if b != 0 || c != 0 {
                        sys::Con_DPrintf(c"%s: unexpected offset on call opcode in %s. Hexen2 format is not supported\n".as_ptr(), func, name);
                    }
                    [a, -1, -1]
                }
                Kind::If => {
                    let b = b as i16 as i32;
                    let to = i as i64 + b as i64;
                    if !global(a) || to < 0 || to >= numstatements as i64 {
                        return self.fail(i, LoadError::If);
                    }
                    if c != 0 {
                        sys::Con_DPrintf(c"%s: unexpected offset on binary opcode in %s\n".as_ptr(), func, name);
                    }
                    [a, b, -1]
                }
                Kind::Goto => {
                    let a = a as i16 as i32;
                    let to = i as i64 + a as i64;
                    if to < 0 || to >= numstatements as i64 {
                        return self.fail(i, LoadError::Goto);
                    }
                    if b != 0 || c != 0 {
                        sys::Con_DPrintf(c"%s: unexpected offset on unary opcode in %s\n".as_ptr(), func, name);
                    }
                    [a, -1, -1]
                }
                Kind::Unknown => {
                    sys::Con_DPrintf(c"%s: unknown opcode %d at statement %d in %s\n".as_ptr(), func, op as c_int, i as c_int, name);
                    // something well defined: a check that always fails
                    *out.add(i) = Statement { op: OP_BOUNDCHECK, operand: [0, op as i32, op as i32] };
                    continue;
                }
            };
            *out.add(i) = Statement { op, operand };
        }
        Ok(())
    }

    unsafe fn load(&mut self, fields: &[Required], globals: &[Required]) -> Load {
        let prog = self.prog;
        let data = self.data;
        (*prog).filecrc = crc_block(data);
        (*prog).progs_version = self.header(0);
        (*prog).progs_crc = self.header(1);
        let mut wide = false;
        if (*prog).progs_version == 7 {
            // the extended header: 15 values of the old one, then 8 more
            let extended = |i: usize| if data.len() >= 92 { self.header(15 + i) } else { 0 };
            let secondary = extended(7);
            if secondary != SECONDARY16 && secondary != SECONDARY32 {
                return Err(LoadError::UnknownEngine);
            }
            sys::Con_Printf(c"^3WARNING: %s: %s targets FTEQW, for which support is incomplete. Proceed at your own risk.\n".as_ptr(), (*prog).name, self.filename);
            // numbodylessfuncs, numtypes, blockscompressed
            if extended(3) != 0 || extended(5) != 0 || extended(6) != 0 {
                return Err(LoadError::Unsupported);
            }
            wide = secondary == SECONDARY32;
        } else if (*prog).progs_version != PROG_VERSION {
            return Err(LoadError::Version);
        }

        let [ofs_statements, numstatements, ofs_globaldefs, numglobaldefs, ofs_fielddefs, numfielddefs, ofs_functions, numfunctions, ofs_strings, numstrings, ofs_globals, numglobals, entityfields] = core::array::from_fn(|i| self.header(2 + i));
        (*prog).progs_numstatements = numstatements;
        (*prog).progs_numglobaldefs = numglobaldefs;
        (*prog).progs_numfielddefs = numfielddefs;
        (*prog).progs_numfunctions = numfunctions;
        (*prog).progs_numstrings = numstrings;
        (*prog).progs_numglobals = numglobals;
        (*prog).progs_entityfields = entityfields;
        (*prog).numstatements = numstatements;
        (*prog).numglobaldefs = numglobaldefs;
        (*prog).numfielddefs = numfielddefs;
        (*prog).numfunctions = numfunctions;
        (*prog).numstrings = numstrings;
        (*prog).numglobals = numglobals;
        (*prog).entityfields = entityfields;

        // everything has to be in the file before any memory is allocated for it
        let Some(strings) = records::<1>(data, ofs_strings, numstrings) else { return Err(LoadError::Strings) };
        macro_rules! section {
            ($which:expr, $size:expr, $ofs:expr, $n:expr) => {
                match records::<$size>(data, $ofs, $n) {
                    Some(r) => r,
                    None => return self.fail($which, LoadError::Section),
                }
            };
        }
        let functions = section!(0, 36, ofs_functions, numfunctions);
        let (globaldefs16, globaldefs32, fielddefs16, fielddefs32, statements16, statements32);
        if wide {
            (globaldefs16, fielddefs16, statements16) = (&[][..], &[][..], &[][..]);
            globaldefs32 = section!(1, 12, ofs_globaldefs, numglobaldefs);
            fielddefs32 = section!(2, 12, ofs_fielddefs, numfielddefs);
            statements32 = section!(4, 16, ofs_statements, numstatements);
        } else {
            (globaldefs32, fielddefs32, statements32) = (&[][..], &[][..], &[][..]);
            globaldefs16 = section!(1, 8, ofs_globaldefs, numglobaldefs);
            fielddefs16 = section!(2, 8, ofs_fielddefs, numfielddefs);
            statements16 = section!(4, 8, ofs_statements, numstatements);
        }
        let inglobals = section!(3, 4, ofs_globals, numglobals);
        let words = |r: &[Required]| r.iter().map(|r| if r.type_ as u32 == EV_VECTOR { 3 } else { 1 }).sum::<usize>();
        let fieldwords = words(fields);
        if entityfields < 0 || entityfields as usize + fieldwords == 0 || entityfields as usize + fieldwords > i32::MAX as usize {
            return Err(LoadError::EntityFields);
        }

        // one byte more than the C: the last string may lack its terminator
        (*prog).strings = alloc(prog, strings.len() + 1) as *mut c_char;
        core::ptr::copy_nonoverlapping(strings.as_ptr() as *const u8, (*prog).strings as *mut u8, strings.len());
        (*prog).stringssize = numstrings;
        (*prog).numknownstrings = 0;
        (*prog).maxknownstrings = 0;
        (*prog).knownstrings = core::ptr::null_mut();
        (*prog).knownstrings_flags = core::ptr::null_mut();

        // the tables have room for the engine's defs and for the name index
        let maxglobaldefs = numglobaldefs as usize + globals.len();
        let maxfielddefs = numfielddefs as usize + fields.len();
        let globalwords = numglobals as usize + words(globals) + GLOBALS_SLACK;
        (*prog).globaldefs = alloc(prog, table_bytes::<Def>(maxglobaldefs)) as *mut Def;
        (*prog).globals.ip = alloc(prog, globalwords * 4) as *mut i32;
        (*prog).fielddefs = alloc(prog, table_bytes::<Def>(maxfielddefs)) as *mut Def;
        (*prog).statements = alloc(prog, numstatements as usize * size_of::<Statement>()) as *mut sys::mstatement_t;
        (*prog).statement_profile = alloc(prog, numstatements as usize * 8) as *mut f64;
        (*prog).explicit_profile = alloc(prog, numstatements as usize * 8) as *mut f64;
        (*prog).functions = alloc(prog, table_bytes::<Function>(numfunctions as usize)) as *mut Function;

        for (i, r) in functions.iter().enumerate() {
            let f = &mut *(*prog).functions.add(i);
            f.first_statement = i32_at(r, 0);
            f.parm_start = i32_at(r, 4);
            f.locals = i32_at(r, 8);
            f.s_name = i32_at(r, 16);
            f.s_file = i32_at(r, 20);
            f.numparms = i32_at(r, 24);
            f.parm_size.copy_from_slice(&r[28..36]);
            if f.first_statement >= numstatements || !function_ok(f, globalwords) {
                return self.fail(i, LoadError::Function);
            }
        }

        if wide {
            self.defs((*prog).globaldefs, globaldefs32, def32, globalwords, false)?;
        } else {
            self.defs((*prog).globaldefs, globaldefs16, def16, globalwords, false)?;
        }
        for r in globals {
            let d = Def { type_: r.type_ as u32, ofs: (*prog).numglobals as u32, s_name: set_engine_string(prog, r.name) };
            *(*prog).globaldefs.add((*prog).numglobaldefs as usize) = d;
            (*prog).numglobals += if d.type_ == EV_VECTOR { 3 } else { 1 };
            (*prog).numglobaldefs += 1;
        }

        let fieldlimit = entityfields as usize + fieldwords;
        if wide {
            self.defs((*prog).fielddefs, fielddefs32, def32, fieldlimit, true)?;
        } else {
            self.defs((*prog).fielddefs, fielddefs16, def16, fieldlimit, true)?;
        }
        for r in fields {
            let d = Def { type_: r.type_ as u32, ofs: (*prog).entityfields as u32, s_name: set_engine_string(prog, r.name) };
            *(*prog).fielddefs.add((*prog).numfielddefs as usize) = d;
            (*prog).entityfields += if d.type_ == EV_VECTOR { 3 } else { 1 };
            (*prog).numfielddefs += 1;
        }

        // the C tells integers from floats here, which only matters where they grow to 64 bits
        for (i, g) in inglobals.iter().enumerate() {
            *(*prog).globals.ip.add(i) = i32::from_le_bytes(*g);
        }

        if wide {
            self.statements(statements32, statement32)?;
        } else {
            self.statements(statements16, statement16)?;
        }
        if numstatements < 1 {
            return Err(LoadError::Empty);
        }
        if !matches!((*((*prog).statements as *const Statement).add(numstatements as usize - 1)).op, OP_RETURN | OP_GOTO | OP_DONE) {
            return Err(LoadError::FallsOff);
        }

        build(prog, (*prog).globaldefs, (*prog).numglobaldefs as usize);
        build(prog, (*prog).fielddefs, (*prog).numfielddefs as usize);
        build(prog, (*prog).functions, (*prog).numfunctions as usize);
        Ok(())
    }
}

const _: () = assert!(matches!(KINDS[OP_IF as usize], Kind::If) && matches!(KINDS[OP_IFNOT as usize], Kind::If) && matches!(KINDS[OP_CALL0 as usize], Kind::Call0));

unsafe fn required<'a>(r: *const Required, n: c_int) -> &'a [Required] {
    if r.is_null() || n <= 0 {
        &[]
    } else {
        core::slice::from_raw_parts(r, n as usize)
    }
}

/// The part of PRVM_Prog_Load from the file's CRC to the check of the last statement. Returns 0 or a LoadError,
/// with the number of what is wrong in `arg`.
///
/// # Safety
/// `prog` is reset and has its pool and name, `data` has `size` bytes, at least the 60 of a header.
#[no_mangle]
pub unsafe extern "C" fn xrs_progs_load(prog: *mut Prog, filename: *const c_char, data: *const c_void, size: usize, numfields: c_int, fields: *const Required, numglobals: c_int, globals: *const Required, arg: *mut c_int) -> c_int {
    let mut l = Loader { prog, filename, data: core::slice::from_raw_parts(data as *const u8, size), arg: 0 };
    let r = l.load(required(fields, numfields), required(globals, numglobals));
    *arg = l.arg;
    match r {
        Ok(()) => 0,
        Err(e) => e as c_int,
    }
}
