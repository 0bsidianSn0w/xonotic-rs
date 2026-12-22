// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/msg_diff.rs: com_msg.c and com_crc16.c whole, and the SZ_ and COM_ParseToken_ functions of
// common.c. Everything exported gets the prefix C_, com_token too.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    let common = read("common.c");
    let msg = read("com_msg.c");
    let crc = read("com_crc16.c");
    read("common.h");

    let mut body = String::from("char com_token[MAX_INPUTLINE];\nunsigned com_token_len;\n");
    for f in ["void SZ_Clear (", "unsigned char *SZ_GetSpace (", "void SZ_Write ("] {
        body += &function(&common, f);
    }
    // from the end of the include on: the notice and the include of the engine's own file are not needed
    body += "void MSG_BeginReading(sizebuf_t *sb);\n";
    body += msg.split_once("#include \"quakedef.h\"\n").unwrap().1;
    body += crc.split_once("#include \"darkplaces.h\"\n").unwrap().1;
    body += &span(&common, "qbool COM_ParseToken_Simple(", "qbool COM_ParseToken_Console(").replace("qbool COM_ParseToken_Console(", "");
    body += &function(&common, "qbool COM_ParseToken_Console(");

    let mut c = String::from(
        "#include \"quakedef.h\"\n\
         // counted instead of leaving: the test compares how often each version got here\n\
         int C_msg_errors, C_msg_prints;\n\
         #define Host_Error(...) (C_msg_errors++)\n\
         #define Con_Print(s) (C_msg_prints++)\n",
    );
    // every function the sources define, and the two globals (not the macros of common.h that read one value)
    let macros = ["MSG_ReadChar", "MSG_ReadByte", "MSG_ReadByte_opt", "MSG_ReadShort", "MSG_ReadLong", "MSG_ReadFloat"];
    for n in body.split(|ch: char| !(ch.is_ascii_alphanumeric() || ch == '_')).collect::<std::collections::BTreeSet<_>>() {
        if ["SZ_", "MSG_", "Buff", "Store", "CRC_Block", "COM_", "com_token"].iter().any(|p| n.starts_with(p)) && !macros.contains(&n) {
            c += &format!("#undef {n}\n#define {n} C_{n}\n");
        }
    }
    c += &body;
    compile_engine_c(engine, out, "xrs_c_msg", &c);
}
