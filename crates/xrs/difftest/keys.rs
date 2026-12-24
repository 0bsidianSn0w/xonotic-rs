// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// for tests/keys_diff.rs: the whole of keys.c, twice. keysref_* is the original C (no XRS_RUST), keysxrs_* the same file
// with XRS_RUST, which calls the port; so the C side of the port is tested too. Both get the engine of keys_harness.c.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

/// names that aren't caught by a prefix below
const NAMES: &str = "cl cls cmd_local cvars_all vid_conheight gamemode developer_insane cl_videoplaying zonemempool tempmempool va dpsnprintf \
    dpvsnprintf dp__strlcpy dp__strlcat dp_ustr2stp _Mem_Alloc _Mem_Free matchpattern_with_separator history keybindings chat_mode \
    chat_buffer chat_bufferpos";
const PREFIXES: [&str; 15] = ["Key_", "key_", "keys_", "history_", "Con_", "con_", "ConBuffer_", "Cbuf_", "Cmd_", "Cvar_", "CL_", "MR_", "FS_", "Sys_", "xrs_keys_"];

/// Where the original reads or writes outside its memory or divides by zero; each does here what the port does.
const PATCHES: [(usize, &str, &str); 6] = [
    // the end of the line pushed out of the buffer: no terminator
    (1, "				memcpy(line + linepos, cbd, i);\n", "				memcpy(line + linepos, cbd, i);\n				line[linesize - 1] = 0;\n"),
    // moves up to three bytes from behind the buffer
    (1, "linelen - linepos);\n		return linepos;", "min(linelen, MAX_INPUTLINE - u8_bytelen(line + linepos, 1)) - linepos);\n		return linepos;"),
    // the cursor in front of the prompt
    (1, "			while(--linepos)\n", "			linepos = max(linepos, 1);\n			while(--linepos)\n"),
    (1, "(int)strlen(key_line) - 1, 0);", "max((int)strlen(key_line) - 1, 0), 0);"),
    // key numbers in front of keybindings (from QuakeC)
    (1, "	if (keynum == -1 || keynum >= MAX_KEYS)", "	if (keynum == -1 || keynum >= MAX_KEYS || (bindmap == 0 && keynum < 0))"),
    (6, " / con_textsize.integer)", " / (con_textsize.integer ? con_textsize.integer : 1))"),
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let harness = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/keys_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let harness = std::fs::read_to_string(harness).unwrap();
    let (keys, common, console) = (read("keys.c"), read("common.c"), read("console.c"));
    read("keys.h");
    read("console.h");
    let (engine_part, test_part) = harness.split_once("//==== what the test calls").unwrap();

    // the engine's own code around it, the original for both
    let mut support = String::new();
    for f in ["int dpsnprintf (", "int dpvsnprintf (", "char *va(", "char *dp_ustr2stp(", "size_t dp__strlcpy(", "size_t dp__strlcat("] {
        support += &function(&common, f);
    }
    // The C's time grows exponentially with the number of stars in a pattern, and for many it doesn't end: those go to
    // the port, which tests/fsys_diff.rs compares with the C.
    support += "qbool xrs_matchpattern_with_separator(const char *in, const char *pattern, qbool caseinsensitive, const char *separators, qbool wildcard_least_one);\n";
    support += &function(&read("filematch.c"), "int matchpattern_with_separator(").replacen(
        "{\n",
        "{\n	int stars = 0;\n	for (const char *p = pattern; *p; p++)\n		stars += *p == '*';\n	if (stars > 4)\n		return xrs_matchpattern_with_separator(in, pattern, caseinsensitive, separators, wildcard_least_one);\n",
        1,
    );
    support += &function(&read("cmd.c"), "qbool Cmd_QuoteString(");
    for f in ["void ConBuffer_Init(", "void ConBuffer_Clear (", "void ConBuffer_Shutdown(", "void ConBuffer_FixTimes(", "void ConBuffer_DeleteLine(", "static char *ConBuffer_BytesLeft(", "void ConBuffer_AddLine(", "const char *ConBuffer_GetLine("] {
        support += &function(&console, f);
    }
    support += &function(&read("fs.c"), "int FS_VPrintf (").replace("FILEDESC_WRITE (file->handle, ", "keys_write(");
    support += &function(&read("sys_sdl.c"), "char *Sys_SDL_GetClipboardData (");

    for (prefix, name, xrs) in [("keysref_", "xrs_c_keysref", false), ("keysxrs_", "xrs_c_keysxrs", true)] {
        let mut keys = keys.clone();
        if !xrs {
            for (count, from, to) in PATCHES {
                assert_eq!(keys.matches(from).count(), count, "{from}");
                keys = keys.replace(from, to);
            }
        }
        let side = if xrs { "#define XRS_RUST\n" } else { "" };
        let all = format!("#undef XRS_RUST\n#undef snprintf\n#undef vsnprintf\n{engine_part}\n{support}\n{side}{keys}\n{test_part}");
        let mut names: std::collections::BTreeSet<&str> = NAMES.split_whitespace().collect();
        for n in all.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')) {
            if PREFIXES.iter().any(|p| n.starts_with(p)) {
                names.insert(n);
            }
        }
        let mut c = String::from("#include <stdlib.h>\n#include <string.h>\n#include <stdio.h>\n#include <stdarg.h>\n#include <ctype.h>\n#include <math.h>\n");
        c += side;
        for n in &names {
            c += &format!("#define {n} {prefix}{n}\n");
        }
        for n in ["u8_bytelen", "u8_charidx", "u8_prevbyte", "u8_getnchar_utf8_enabled", "u8_fromchar"] {
            c += &format!("#define {n} C_{n}\n");
        }
        c += "#include \"quakedef.h\"\n";
        // no function name and line in this warning, they differ
        c += "#undef dp_strlcpy\n#define dp_strlcpy(dst, src, dsize) dp__strlcpy(dst, src, dsize, \"Key_History\", 0)\n";
        c += &all;
        compile_engine_c(engine, out, name, &c);
    }
}
