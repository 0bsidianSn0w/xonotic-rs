// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// for tests/console_diff.rs: the whole of console.c, twice. conref_* is the original C (no XRS_RUST), conxrs_* the same file
// with XRS_RUST, which calls the port; so the C side of the port is tested too. Both get the engine of
// console_harness.c. The original measures and wraps text with the original C of build.rs.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

/// names that aren't caught by a prefix below
const NAMES: &str = "con cl cls sys host vid gamemode dp_fonts com_token com_token_len engineversion tempmempool zonemempool developer \
    developer_extra timestamps timeformat r_textcontrast r_textbrightness r_draw2d_force r_font_size_snapping r_font_kerning \
    r_font_disable_incmaps xrs_font_generation logfile logqueue logq_ind logq_size crt_log_file va dpsnprintf dpvsnprintf dp__strlcpy \
    dp__strlcat dp_ustr2stp _Mem_Alloc _Mem_Free _Thread_CreateMutex _Thread_DestroyMutex _Thread_LockMutex _Thread_UnlockMutex \
    Thread_HasThreads GetMapList COM_ParseToken_Simple COM_ParseToken_Console COM_Wordwrap S_LocalSound LHNETADDRESS_FromString \
    BuffLittleLong BuffBigLong StoreBigLong";
const PREFIXES: [&str; 20] = ["Con_", "ConBuffer_", "con_", "condump_", "Log_", "log_", "rcon_", "Sys_", "sys_", "key_", "chat_", "vid_", "scr_", "NetConn_", "FS_", "Cvar_", "Cmd_", "Draw_", "DrawQ_", "stringlist"];
/// macros and keys that a prefix would catch
const KEEP: [&str; 5] = ["key_message", "key_game", "key_console", "Cmd_Argc", "Cmd_Argv"];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let harness = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/console_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let harness = std::fs::read_to_string(harness).unwrap();
    let (console, common) = (read("console.c"), read("common.c"));
    read("console.h");
    let (engine_part, test_part) = harness.split_once("//==== what the test calls").unwrap();

    // the engine's own code around it, the same for both; its warnings name the caller and the line, which differ here
    let mut support = String::new();
    for f in ["int dpsnprintf (", "int dpvsnprintf (", "char *va(", "char *dp_ustr2stp(", "size_t dp__strlcpy(", "size_t dp__strlcat(", "qbool COM_ParseToken_Simple(", "qbool COM_ParseToken_Console("] {
        support += &function(&common, f).replace("func, line, (unsigned", "\"f\", 0, (unsigned").replace("__func__", "\"f\"");
    }
    let msg = read("com_msg.c");
    for f in ["int BuffLittleLong (", "int BuffBigLong (", "void StoreBigLong ("] {
        support += &function(&msg, f);
    }
    let all = format!("#undef snprintf\n#undef vsnprintf\n{engine_part}\n{support}\n{console}\n{test_part}");

    for (prefix, name, xrs) in [("conref_", "xrs_c_conref", false), ("conxrs_", "xrs_c_conxrs", true)] {
        let mut c = String::from("#include <stdlib.h>\n#include <string.h>\n#include <stdio.h>\n#include <stdarg.h>\n#include <time.h>\n#include <unistd.h>\n");
        if xrs {
            c += "#define XRS_RUST\n";
        }
        let mut names: std::collections::BTreeSet<&str> = NAMES.split_whitespace().collect();
        for n in all.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')) {
            if PREFIXES.iter().any(|p| n.starts_with(p)) && !KEEP.contains(&n) && !n.ends_with("_t") && !n.ends_with("_s") {
                names.insert(n);
            }
        }
        for n in &names {
            c += &format!("#define {n} {prefix}{n}\n");
        }
        if !xrs {
            c += "#define u8_getchar_utf8_enabled C_u8_getchar_utf8_enabled\n#define u8_encodech C_u8_encodech\n";
        }
        c += "#include \"quakedef.h\"\n#include \"thread.h\"\n#include \"ft2.h\"\n#include \"cl_screen.h\"\n#include \"keys.h\"\n";
        c += &all;
        compile_engine_c(engine, out, name, &c);
    }
}
