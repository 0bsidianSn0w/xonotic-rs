// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// for tests/cmdcvar_diff.rs: the whole of cmd.c and cvar.c, twice. cmdref_* is the original C (no XRS_RUST), cmdxrs_* the
// same files with XRS_RUST, which call the port; so the C side of the port is tested too. Both get the engine of
// cmdcvar_harness.c and the real string and token functions.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

/// names that aren't caught by a prefix below
const NAMES: &str = "host cls sv svs sys gamemode com_startupgamegroup cvars_all cvars_null cmd_local cmd_serverfromclient \
    cmd_userdefined_all cmd_userdefined_null cbuf_mempool host_stuffcmdsrun cvar_dummy_description tempmempool zonemempool \
    prvm_prog_list prvm_badvalue prvm_runawaycheck sv_cheats sv_disablenotify host_client host_isclient developer_extra com_token \
    com_token_len va dpsnprintf dpvsnprintf dp__strlcpy dp__strlcat dp_ustr2stp matchpattern_with_separator CRC_Block \
    CRC_Block_CaseInsensitive _Mem_Alloc _Mem_Free _Mem_strdup _Mem_AllocPool _Mem_FreePool _Thread_CreateMutex _Thread_LockMutex \
    _Thread_UnlockMutex xrs_cvar_alloc xrs_cvar_alloc_node xrs_cvar_alloc_list xrs_cvar_realloc xrs_cvar_free xrs_cvar_isautocvar \
    xrs_cbuf_alloc_node xrs_cbuf_realloc_text xrs_cvar_changed xrs_cmd_client_name xrs_cmd_tell_unknown xrs_cmd_alloc";
const PREFIXES: [&str; 11] = ["Cmd_", "Cvar_", "Cbuf_", "Con_", "COM_", "SV_", "CL_", "PRVM_", "FS_", "Sys_", "CRC_"];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let harness = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/cmdcvar_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let harness = std::fs::read_to_string(harness).unwrap();
    let (cmd, cvar, common, crc) = (read("cmd.c"), read("cvar.c"), read("common.c"), read("com_crc16.c"));
    read("cmd.h");
    read("cvar.h");

    let once = |s: String, a: &str, b: &str| {
        assert_eq!(s.matches(a).count(), 1, "{a}");
        s.replace(a, b)
    };
    // The original leaves the hash entry of a replaced cvar pointing at freed memory; the port moves it.
    let cvar = once(
        cvar,
        "			// get rid of old allocated cvar\n",
        "			for (cvar_hash_t *h = cvars->hashtable[CRC_Block((const unsigned char *)cvar->name, strlen(cvar->name))]; h; h = h->next)\n				if (h->cvar == cvar)\n					h->cvar = variable;\n",
    );
    // a loop that never ends is found sooner
    let cmd = once(cmd, "++i == 1000000", "++i == 1500");
    let cmd = once(cmd, "xrs_cbuf_execute(cbuf, 1000000)", "xrs_cbuf_execute(cbuf, 1500)");

    // the engine's own code around it, the same for both
    let mut support = String::from("#undef XRS_RUST\n#undef snprintf\n#undef vsnprintf\nint vsnprintf(char *s, size_t n, const char *f, va_list a);\nint snprintf(char *s, size_t n, const char *f, ...);\n");
    let i = crc.find("#ifndef XRS_RUST\n").unwrap();
    support += &crc[i..crc.find("// QuakeWorld\n").unwrap()];
    support += "#endif\nchar com_token[MAX_INPUTLINE];\nunsigned com_token_len;\n";
    for f in ["char *va(", "int dpsnprintf (", "int dpvsnprintf (", "char *dp_ustr2stp(", "size_t dp__strlcpy(", "size_t dp__strlcat(", "qbool COM_ParseToken_Console("] {
        support += &function(&common, f);
    }
    support += &function(&read("filematch.c"), "int matchpattern_with_separator(");

    for (prefix, name, xrs) in [("cmdref_", "xrs_c_cmdref", false), ("cmdxrs_", "xrs_c_cmdxrs", true)] {
        let side = if xrs { "#define XRS_RUST\n" } else { "" };
        let all = format!("{support}\n{side}{cmd}\n{cvar}\n#undef snprintf\n#undef vsnprintf\n#undef strdup\n{harness}");
        let mut names: std::collections::BTreeSet<&str> = NAMES.split_whitespace().collect();
        for n in all.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')) {
            let capitals = !n.contains(|ch: char| ch.is_ascii_lowercase());
            if PREFIXES.iter().any(|p| n.starts_with(p)) && !capitals {
                names.insert(n);
            }
        }
        let mut c = String::from("#include <stdlib.h>\n#include <string.h>\n#include <math.h>\n#include <stdio.h>\n#include <ctype.h>\n");
        c += side;
        for n in &names {
            c += &format!("#define {n} {prefix}{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"thread.h\"\n#include \"progsvm.h\"\n";
        // no function name and line in this warning, they differ
        c += "#undef dp_strlcat\n#define dp_strlcat(dst, src, dsize) dp__strlcat(dst, src, dsize, \"f\", 0)\n";
        c += &all;
        compile_engine_c(engine, out, name, &c);
    }
}
