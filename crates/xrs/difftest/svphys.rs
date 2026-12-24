// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/svphys_diff.rs. The server's physics are compiled whole, twice: as the original C (svphys_C_*)
// and with XRS_RUST as the engine's callers of the Rust (svphys_R_*). Each has its own copies of what they work on
// (area grid, collision, math, phys.c) and svphys_driver.c behind it, which stands in for the rest of the engine.
use crate::difftest::{compile_engine_c, function};
use std::collections::BTreeSet;
use std::path::Path;

/// compiled whole
const FILES: [&str; 7] = ["mathlib.c", "matrixlib.c", "collision.c", "world.c", "phys.c", "sv_phys.c", "sv_move.c"];
/// single functions of other files
const FUNCTIONS: [(&str, &str); 8] = [
    ("model_brush.c", "void Collision_ClipTrace_Box("),
    ("model_brush.c", "void Collision_ClipTrace_Point("),
    ("sv_main.c", "model_t *SV_GetModelByIndex("),
    ("sv_main.c", "model_t *SV_GetModelFromEdict("),
    ("prvm_cmds.c", "void VM_changeyaw ("),
    ("prvm_cmds.c", "void VM_SetTraceGlobals("),
    ("model_brush.c", "int Mod_Q1BSP_NativeContentsFromSuperContents("),
    ("model_brush.c", "int Mod_Q1BSP_SuperContentsFromNativeContents("),
];

/// where the C reads what isn't there
const PATCHES: [(&str, &str); 3] = [
    // SV_WalkMove leaves this uninitialised if SV_FlyMove doesn't set it, and uses it for the wall friction
    ("start_origin, start_velocity, stepnormal,", "start_origin, start_velocity, stepnormal = {0, 0, 0},"),
    // SV_PushMove reads the size of a NULL model; now it is like an invalid index
    ("if (index < 1 || index >= MAX_MODELS)\n", "if (index < 1 || index >= MAX_MODELS || !SV_GetModelByIndex(index))\n"),
    // SV_Physics_Toss reads the solid of a NULL entity, if the fraction of the trace is a NaN
    ("if (PRVM_serveredictfloat(((prvm_edict_t *)trace.ent), solid) == SOLID_BSP)", "if (trace.ent && PRVM_serveredictfloat(((prvm_edict_t *)trace.ent), solid) == SOLID_BSP)"),
];

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// the last word of `s`
fn last_word(s: &str) -> &str {
    let s = s.trim_end();
    &s[s.rfind(|c| !is_name(c)).map_or(0, |i| i + 1)..]
}

/// the functions and variables that a source file defines for others: they start in column 0
fn defined(src: &str, names: &mut BTreeSet<String>) {
    for line in src.lines() {
        let line = line.split("//").next().unwrap().trim_end();
        let first = line.split(|c| !is_name(c)).next().unwrap();
        if first.is_empty() || ["static", "typedef", "extern", "return", "struct", "enum", "union", "else", "goto", "defined", "_Static_assert"].contains(&first) {
            continue;
        }
        let declaration = line.split(['=', '[']).next().unwrap();
        let mut add = |name: &str| {
            if !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name != first && name != "test" {
                names.insert(name.into());
            }
        };
        if let Some(i) = declaration.find('(') {
            if !line.ends_with(';') && !line.ends_with(',') && line[..i].trim().contains([' ', '*']) {
                add(last_word(&line[..i]));
            }
        } else if line.contains([';', '=']) && declaration.contains([' ', '\t']) {
            for part in declaration.trim_end_matches(';').split(',') {
                add(last_word(part));
            }
        }
    }
}

pub fn build(engine: &Path, out: &Path) {
    let read = |file: &str| {
        let path = engine.join(file);
        println!("cargo:rerun-if-changed={}", path.display());
        std::fs::read_to_string(path).unwrap()
    };
    for header in ["server.h", "world.h", "progs.h", "progsvm.h", "collision.h", "mathlib.h", "matrixlib.h", "prvm_cmds.h", "phys.h"] {
        read(header);
    }
    let path = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/svphys_driver.c");
    println!("cargo:rerun-if-changed={}", path.display());
    let driver = std::fs::read_to_string(path).unwrap();

    let functions: String = FUNCTIONS.iter().map(|(file, signature)| function(&read(file), signature)).collect();
    let mut names = BTreeSet::new();
    for file in FILES {
        defined(&read(file), &mut names);
    }
    defined(&functions, &mut names);
    defined(&driver, &mut names);
    names.remove("T");

    for (side, define) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        let mut c = String::from(define);
        for n in &names {
            c += &format!("#define {n} svphys_{side}_{n}\n");
        }
        c += "#include \"quakedef.h\"\n#include \"prvm_cmds.h\"\n#include \"collision.h\"\n";
        for file in FILES {
            if file == "sv_phys.c" && side == "C" {
                let mut src = read(file);
                for (from, to) in PATCHES {
                    assert_eq!(src.matches(from).count(), 1, "{from}");
                    src = src.replace(from, to);
                }
                c += &src;
            } else {
                c += &format!("#include \"{file}\"\n");
            }
        }
        c += "void xrs_collision_cliptrace_box(trace_t *, const float *, const float *, const float *, const float *, const float *, const float *, int, int, int, int, int, const texture_t *, float);\n\
              void xrs_collision_cliptrace_point(trace_t *, const float *, const float *, const float *, int, int, int, int);\n";
        c += &functions;
        c += &format!("#define T(name) svphys_{side}_test_##name\n");
        c += &driver;
        compile_engine_c(engine, out, &format!("xrs_c_svphys_{side}"), &c);
    }
}
