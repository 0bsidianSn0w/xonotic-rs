// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/csqc_diff.rs: the parts of csprogs.c and mvm_cmds.c that csqc.rs and menuvm.rs replace,
// compiled twice from the same source: as the original C (C_*) and with XRS_RUST (R_*), so the glue and the tables of
// engine functions are tested too. Each side has a client, program and server list of its own (`cl` is csq_cl[side]).
// The engine functions they call are stubs that log their arguments. csqc_driver.c gives both the same input and
// compares all that they leave.
use super::clvm::{defined, regions};
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

/// (the C, what the reference has instead): each of these uses memory that isn't there
const FIXES: &[(&str, &str)] = &[
    // a text of no characters: the C reads the byte before it
    ("\t\tif(msg[msg_len - 1] != '\\n' && msg[msg_len - 1] != '\\r')\n", "\t\tif(!msg_len || (msg[msg_len - 1] != '\\n' && msg[msg_len - 1] != '\\r'))\n"),
    // a line that doesn't fit behind what is there: the C counts all of it and reads what follows the buffer
    ("\t\tcl.csqc_printtextbuf_len += msg_len;\n\t\tCL_VM_Parse_Print(", "\t\tcl.csqc_printtextbuf_len = min(cl.csqc_printtextbuf_len + msg_len, MAX_INPUTLINE);\n\t\tCL_VM_Parse_Print("),
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    println!("cargo:rerun-if-changed=difftest/csqc_driver.c");
    println!("cargo:rerun-if-changed=difftest/csqc_stubs.c");
    let (matrixlib, mathlib, csprogs, menu) = (read("matrixlib.c"), read("mathlib.c"), read("csprogs.c"), read("mvm_cmds.c"));

    // what both sides use: the real C, as functions of other names
    let mut shared = String::new();
    for f in ["void Matrix4x4_Concat (", "void Matrix4x4_FromVectors(", "void Matrix4x4_ToVectors(", "void Matrix4x4_OriginFromMatrix (", "int Matrix4x4_Invert_Full (", "void Matrix4x4_TransformPositivePlane("] {
        shared += &function(&matrixlib, f);
    }
    // (up to the unused rest)
    shared += &span(&mathlib, "void AnglesFromVectors (", "angles[ROLL] += 360;\n");
    shared += "}\n";
    let mut c = String::from(include_str!("csqc_stubs.c"));
    for (n, head) in defined(&shared) {
        c += &format!("#undef {n}\n#define {n} csq_{n}\n{head};\n");
    }
    c += &shared;

    // (clvm.rs has the others)
    let mut body: String = regions(&csprogs).into_iter().filter(|r| !r.contains("xrs_csqc_setglobals(frametime)") && !r.contains("xrs_csqc_readentities()")).collect();
    body += &regions(&menu).concat();
    for (from, to) in FIXES {
        assert_eq!(body.matches(from).count(), 1, "{from}");
        body = body.replace(from, to);
    }
    let driver = include_str!("csqc_driver.c");
    let functions = defined(&body);
    // those the driver calls: the others may be in one side only
    let called: Vec<_> = functions.keys().filter(|n| driver.contains(&format!("CALL({n},")) || n.strip_prefix("VM_M_").is_some_and(|b| driver.contains(&format!("B({b},")))).collect();
    for (side, def) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        c += &format!("#undef XRS_RUST\n{def}#undef SIDE\n#define SIDE {}\n", (side == "R") as i32);
        for (n, head) in &functions {
            c += &format!("#define {n} {side}_{n}\n{head};\n");
        }
        c += &body;
        // the driver's name for each, whatever the port calls it
        let table = called.iter().map(|n| format!("(void *){n}")).collect::<Vec<_>>().join(", ");
        c += &format!("static void *const csq_{side}_table[] = {{{table}}};\n");
        for n in functions.keys() {
            c += &format!("#undef {n}\n");
        }
    }
    c += &format!("#undef SIDE\n#define SIDE csq_side\nenum {{ {} }};\n", called.iter().map(|n| format!("F_{n}")).collect::<Vec<_>>().join(", "));
    c += driver;
    compile_engine_c(engine, out, "xrs_c_csqc", &c);
}
