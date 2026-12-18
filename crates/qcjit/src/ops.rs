// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/pr_comp.h (the QuakeC opcode numbers) of DarkPlaces; the original
// copyright and licence above carry over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! QuakeC opcode numbers as DarkPlaces stores them in `mstatement_t.op` (engine/pr_comp.h `opcode_e`).
#![allow(dead_code)]

pub const DONE: i32 = 0;
pub const MUL_F: i32 = 1;
pub const MUL_V: i32 = 2;
pub const MUL_FV: i32 = 3;
pub const MUL_VF: i32 = 4;
pub const DIV_F: i32 = 5;
pub const ADD_F: i32 = 6;
pub const ADD_V: i32 = 7;
pub const SUB_F: i32 = 8;
pub const SUB_V: i32 = 9;
pub const EQ_F: i32 = 10;
pub const EQ_V: i32 = 11;
pub const EQ_S: i32 = 12;
pub const EQ_E: i32 = 13;
pub const EQ_FNC: i32 = 14;
pub const NE_F: i32 = 15;
pub const NE_V: i32 = 16;
pub const NE_S: i32 = 17;
pub const NE_E: i32 = 18;
pub const NE_FNC: i32 = 19;
pub const LE_F: i32 = 20;
pub const GE_F: i32 = 21;
pub const LT_F: i32 = 22;
pub const GT_F: i32 = 23;
pub const LOAD_F: i32 = 24;
pub const LOAD_V: i32 = 25;
pub const LOAD_S: i32 = 26;
pub const LOAD_ENT: i32 = 27;
pub const LOAD_FLD: i32 = 28;
pub const LOAD_FNC: i32 = 29;
pub const ADDRESS: i32 = 30;
pub const STORE_F: i32 = 31;
pub const STORE_V: i32 = 32;
pub const STORE_S: i32 = 33;
pub const STORE_ENT: i32 = 34;
pub const STORE_FLD: i32 = 35;
pub const STORE_FNC: i32 = 36;
pub const STOREP_F: i32 = 37;
pub const STOREP_V: i32 = 38;
pub const STOREP_S: i32 = 39;
pub const STOREP_ENT: i32 = 40;
pub const STOREP_FLD: i32 = 41;
pub const STOREP_FNC: i32 = 42;
pub const RETURN: i32 = 43;
pub const NOT_F: i32 = 44;
pub const NOT_V: i32 = 45;
pub const NOT_S: i32 = 46;
pub const NOT_ENT: i32 = 47;
pub const NOT_FNC: i32 = 48;
pub const IF: i32 = 49;
pub const IFNOT: i32 = 50;
pub const CALL0: i32 = 51;
pub const CALL8: i32 = 59;
pub const STATE: i32 = 60;
pub const GOTO: i32 = 61;
pub const AND_F: i32 = 62;
pub const OR_F: i32 = 63;
pub const BITAND_F: i32 = 64;
pub const BITOR_F: i32 = 65;
pub const STORE_I: i32 = 113;
pub const ADD_I: i32 = 116;
pub const ADD_FI: i32 = 117;
pub const ADD_IF: i32 = 118;
pub const SUB_I: i32 = 119;
pub const SUB_FI: i32 = 120;
pub const SUB_IF: i32 = 121;
pub const CONV_ITOF: i32 = 122;
pub const CONV_FTOI: i32 = 123;
pub const LOAD_I: i32 = 126;
pub const STOREP_I: i32 = 127;
pub const BITAND_I: i32 = 130;
pub const BITOR_I: i32 = 131;
pub const MUL_I: i32 = 132;
pub const DIV_I: i32 = 133;
pub const EQ_I: i32 = 134;
pub const NE_I: i32 = 135;
pub const NOT_I: i32 = 138;
pub const DIV_VF: i32 = 139;
pub const RSHIFT_I: i32 = 141;
pub const LSHIFT_I: i32 = 142;
pub const GLOBALADDRESS: i32 = 143;
pub const ADD_PIW: i32 = 144;
pub const LOADA_F: i32 = 145;
pub const LOADA_V: i32 = 146;
pub const LOADA_S: i32 = 147;
pub const LOADA_ENT: i32 = 148;
pub const LOADA_FLD: i32 = 149;
pub const LOADA_FNC: i32 = 150;
pub const LOADA_I: i32 = 151;
pub const STORE_P: i32 = 152;
pub const LOAD_P: i32 = 153;
pub const LOADP_F: i32 = 154;
pub const LOADP_V: i32 = 155;
pub const LOADP_S: i32 = 156;
pub const LOADP_ENT: i32 = 157;
pub const LOADP_FLD: i32 = 158;
pub const LOADP_FNC: i32 = 159;
pub const LOADP_I: i32 = 160;
pub const LE_I: i32 = 161;
pub const GE_I: i32 = 162;
pub const LT_I: i32 = 163;
pub const GT_I: i32 = 164;
pub const LE_IF: i32 = 165;
pub const GE_IF: i32 = 166;
pub const LT_IF: i32 = 167;
pub const GT_IF: i32 = 168;
pub const LE_FI: i32 = 169;
pub const GE_FI: i32 = 170;
pub const LT_FI: i32 = 171;
pub const GT_FI: i32 = 172;
pub const EQ_IF: i32 = 173;
pub const EQ_FI: i32 = 174;
pub const MUL_IF: i32 = 179;
pub const MUL_FI: i32 = 180;
pub const MUL_VI: i32 = 181;
pub const DIV_IF: i32 = 183;
pub const DIV_FI: i32 = 184;
pub const BITAND_IF: i32 = 185;
pub const BITOR_IF: i32 = 186;
pub const BITAND_FI: i32 = 187;
pub const BITOR_FI: i32 = 188;
pub const AND_I: i32 = 189;
pub const OR_I: i32 = 190;
pub const AND_IF: i32 = 191;
pub const OR_IF: i32 = 192;
pub const AND_FI: i32 = 193;
pub const OR_FI: i32 = 194;
pub const NE_IF: i32 = 195;
pub const NE_FI: i32 = 196;
pub const GSTOREP_I: i32 = 197;
pub const GSTOREP_F: i32 = 198;
pub const GSTOREP_ENT: i32 = 199;
pub const GSTOREP_FLD: i32 = 200;
pub const GSTOREP_S: i32 = 201;
pub const GSTOREP_FNC: i32 = 202;
pub const GSTOREP_V: i32 = 203;
pub const GLOAD_I: i32 = 205;
pub const GLOAD_F: i32 = 206;
pub const GLOAD_FLD: i32 = 207;
pub const GLOAD_ENT: i32 = 208;
pub const GLOAD_S: i32 = 209;
pub const GLOAD_FNC: i32 = 210;
pub const BOUNDCHECK: i32 = 211;
pub const GLOAD_V: i32 = 216;
pub const LE_U: i32 = 225;
pub const LT_U: i32 = 226;
pub const DIV_U: i32 = 227;
pub const RSHIFT_U: i32 = 228;

/// Base of the "pointer" address space QC uses for globals (prvm_exec.c PRVM_GLOBALSBASE).
pub const GLOBALSBASE: u32 = 0x8000_0000;
/// Jump count at which the interpreter reports a runaway loop.
pub const RUNAWAY_JUMPS: i32 = 10_000_000;
pub const OFS_RETURN: i32 = 1;
pub const OFS_PARM0: i32 = 4;
