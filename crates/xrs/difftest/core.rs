// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// for tests/core_diff.rs: the whole of fs.c, filematch.c and wad.c, twice. coreref_* is the original C (no XRS_RUST),
// corexrs_* the same files with XRS_RUST, which call the port; so the C side of the port is tested too. Both get the
// engine of core_harness.c and the real string, message and array functions.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

/// names that aren't caught by a prefix below
const NAMES: &str = "cls sv sys gamemode com_startupgamegroup com_modname com_token com_token_len gamedirname1 gamedirname2 \
    gamescreenshotname gameuserdirname con_linewidth image_width image_height registered cmd_local tempmempool zonemempool \
    developer_extra developer_loading developer_loadfile scr_screenshot_name cvar_fs_gamedir va dpsnprintf dpvsnprintf dp__strlcpy \
    dp__strlcat dp_ustr2stp matchpattern matchpattern_with_separator listdirectory stringlistinit stringlistfreecontents \
    stringlistappend stringlistsort BuffBigLong BuffLittleLong BuffLittleShort BuffBigShort qFOLDERID_SavedGames Con_Print";
const PREFIXES: [&str; 18] = [
    "Cmd_", "Cvar_", "Cbuf_", "COM_", "CL_", "FS_", "Sys_", "CRC_", "W_", "Host_", "S_", "SZ_", "MSG_", "Mem_ExpandableArray_", "_Mem_", "_Thread_", "Thread_Has", "Core_",
];
/// the functions of fs.c that the Rust calls
fn callback(n: &str) -> bool {
    n.starts_with("xrs_fs_") && ["_fd_", "_mkdir", "_lock", "_zlib_ready", "_inflateinit", "_inflateend", "_inflatestream", "_deflateinit", "_deflatestream", "_deflateend", "_poolalloc"].iter().any(|p| n[6..].starts_with(p))
}
/// those that difftest/fsys.rs has for both tests
const SHARED: [&str; 4] = ["xrs_fs_alloc", "xrs_fs_free", "xrs_fs_inflate", "xrs_fs_inflatereset"];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let harness = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/core_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let harness = std::fs::read_to_string(harness).unwrap();
    let (fs, filematch, wad) = (read("fs.c"), read("filematch.c"), read("wad.c"));
    let (common, msg, crc, zone) = (read("common.c"), read("com_msg.c"), read("com_crc16.c"), read("zone.c"));
    read("fs.h");
    read("wad.h");

    let once = |s: &str, a: &str, b: &str| {
        assert_eq!(s.matches(a).count(), 1, "{a}");
        s.replace(a, b)
    };
    // A stream that has ended and gives nothing more makes the C's FS_Read loop for ever: note that and stop it.
    let fs_ref = once(
        &fs,
        "#define qz_inflate inflate\n",
        "int Core_hang;\n\
         static int core_inflate(z_stream *s, int flush) { unsigned i = s->avail_in, o = s->avail_out; int r = inflate(s, flush);\n\
           if (r == Z_STREAM_END && i == s->avail_in && o == s->avail_out) { Core_hang = 1; return Z_DATA_ERROR; } return r; }\n\
         #define qz_inflate core_inflate\n",
    );

    // the engine's own code around them, the same for both
    let mut support = String::from("#undef XRS_RUST\n#undef snprintf\n#undef vsnprintf\nint vsnprintf(char *s, size_t n, const char *f, va_list a);\nint snprintf(char *s, size_t n, const char *f, ...);\n");
    let i = crc.find("#ifndef XRS_RUST\n").unwrap();
    support += &crc[i..crc.find("// QuakeWorld\n").unwrap()];
    support += "#endif\nchar com_token[MAX_INPUTLINE];\nunsigned com_token_len;\n";
    for f in ["char *va(", "int dpsnprintf (", "int dpvsnprintf (", "char *dp_ustr2stp(", "size_t dp__strlcpy(", "size_t dp__strlcat(", "qbool COM_ParseToken_Console(", "void SZ_Clear (", "unsigned char *SZ_GetSpace (", "void SZ_Write ("] {
        // the line of a warning is not the same in both
        support += &function(&common, f).replace("func, line,", "func, 0,");
    }
    for f in ["int BuffBigLong (", "int BuffLittleLong (", "short BuffLittleShort (", "void MSG_InitReadBuffer (", "void MSG_BeginReading(", "int MSG_ReadLittleLong (", "size_t MSG_ReadBytes ("] {
        support += &function(&msg, f);
    }
    for f in ["void Mem_ExpandableArray_NewArray(", "void Mem_ExpandableArray_FreeArray(", "void *Mem_ExpandableArray_AllocRecord(", "size_t Mem_ExpandableArray_IndexRange(", "void *Mem_ExpandableArray_RecordAtIndex("] {
        support += &function(&zone, f);
    }

    for (prefix, name, xrs) in [("coreref_", "xrs_c_coreref", false), ("corexrs_", "xrs_c_corexrs", true)] {
        let side = if xrs { "#define XRS_RUST\n" } else { "" };
        let all = format!("{support}\n{side}{}\n{filematch}\n{wad}\n#undef snprintf\n#undef vsnprintf\n#undef strcpy\n{harness}", if xrs { &fs } else { &fs_ref });
        let mut names: std::collections::BTreeSet<&str> = NAMES.split_whitespace().collect();
        for n in all.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')) {
            let capitals = !n.contains(|ch: char| ch.is_ascii_lowercase());
            if (PREFIXES.iter().any(|p| n.starts_with(p)) || n.starts_with("fs_") || callback(n) || SHARED.contains(&n)) && !capitals && n != "fs_offset_t" {
                names.insert(n);
            }
        }
        let mut c = String::from(
            "#include <stdlib.h>\n#include <string.h>\n#include <math.h>\n#include <stdio.h>\n#include <ctype.h>\n#include <limits.h>\n#include <fcntl.h>\n\
             #include <sys/stat.h>\n#include <unistd.h>\n#include <dirent.h>\n#include <pwd.h>\n#include <zlib.h>\n#define LINK_TO_ZLIB\n",
        );
        c += side;
        for n in &names {
            c += &format!("#define {n} {prefix}{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"thread.h\"\n";
        c += &all;
        compile_engine_c(engine, out, name, &c);
    }
}
