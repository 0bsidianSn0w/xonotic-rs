// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/meshbuild_diff.rs: all of curves.c, and the mesh building functions of model_shared.c
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    println!("cargo:rerun-if-changed={}", engine.join("curves.h").display());
    println!("cargo:rerun-if-changed={}", engine.join("mathlib.h").display());
    let ms = read("model_shared.c");
    let mut c = String::from("#include \"quakedef.h\"\n");
    // prints go to a log that the test compares, allocations to malloc
    c += "#include <stdarg.h>\n#include <stdio.h>\n#include <stdlib.h>\n#undef vsnprintf\n\
          static char mb_log[65536]; static size_t mb_loglen;\n\
          static void C_mb_print(const char *f, ...) { va_list a; va_start(a, f); mb_loglen += vsnprintf(mb_log + mb_loglen, sizeof(mb_log) - mb_loglen, f, a); va_end(a); if (mb_loglen >= sizeof(mb_log)) abort(); }\n\
          size_t C_mb_log_take(char *out) { size_t n = mb_loglen; memcpy(out, mb_log, n); mb_loglen = 0; return n; }\n\
          #define Con_Printf C_mb_print\n#define Con_DPrintf C_mb_print\n#define Con_Print C_mb_print\n\
          #undef Mem_Alloc\n#define Mem_Alloc(pool, size) calloc(1, (size) + 1)\n#undef Mem_Free\n#define Mem_Free free\n";
    for f in ["Q3PatchDimForTess", "Q3PatchTesselateFloat", "Q3PatchTesselationOnX", "Q3PatchTesselationOnY", "Q3PatchAdjustTesselation", "Q3PatchTriangleElements"] {
        c += &format!("#define {f} C_{f}\n");
    }
    c += &read("curves.c");
    for (before, name) in [
        ("int ", "Mod_BuildVertexRemapTableFromElements("),
        ("qbool ", "Mod_ValidateElements("),
        ("void ", "Mod_BuildNormals("),
        ("void ", "Mod_BuildTextureVectorsFromNormals("),
        ("int ", "Mod_RemoveDegenerateTriangles("),
        ("static void ", "Mod_Mesh_MakeSortedSurfaces("),
        ("static void ", "Mod_Mesh_ComputeBounds("),
        ("void ", "Mod_Mesh_Validate("),
    ] {
        let signature = format!("{before}{name}");
        let exported = format!("{}C_{name}", before.trim_start_matches("static "));
        c += &function(&ms, &signature).replacen(&signature, &exported, 1);
    }
    // the engine's side of the port, for the messages it prints (R_)
    let report = ms.find("typedef struct xrs_elementreport_s").expect("xrs_elementreport_s");
    c += &ms[report..ms[report..].find("#endif").unwrap() + report];
    for (before, name) in [("qbool ", "Mod_ValidateElements("), ("void ", "Mod_Mesh_Validate(")] {
        let signature = format!("{before}{name}");
        c += &function(&ms, &signature).replacen(&signature, &format!("{before}R_{name}"), 1).replace("#ifdef XRS_RUST", "#if 1");
    }
    compile_engine_c(engine, out, "xrs_c_meshbuild", &c);
}
