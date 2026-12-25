// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/glstate_diff.rs. gl_backend.c and gl_textures.c are compiled whole, twice: as the original C
// (glstate_C_*) and with XRS_RUST as the engine's callers of the Rust (glstate_R_*), each with glstate_driver.c
// behind them. glstate_harness.c is the GL and the rest of the engine for both.
use super::shadow::defined;
use crate::difftest::{compile_engine_c, function};
use std::collections::BTreeSet;
use std::path::Path;

/// what the harness defines for both sides
const SHARED: &str = "vid cls tempmempool r_main_mempool developer developer_extra gl_maxframelatency scr_screenshot_jpeg scr_screenshot_png gl_version \
    Con_Print Con_Printf Con_DPrintf Log_Printf Sys_Error Host_Error _Mem_Alloc _Mem_Free _Mem_AllocPool _Mem_FreePool \
    Mem_ExpandableArray_NewArray Mem_ExpandableArray_FreeArray Mem_ExpandableArray_AllocRecord Mem_ExpandableArray_FreeRecord \
    Mem_ExpandableArray_IndexRange Mem_ExpandableArray_RecordAtIndex dp__strlcpy Cvar_SetValueQuick Cvar_RegisterVariable Cmd_AddCommand \
    JPEG_OpenLibrary JPEG_CloseLibrary PNG_OpenLibrary CL_KeepaliveMessage R_EntityMatrix BuffLittleLong StoreLittleLong FS_LoadFile FS_WriteFile \
    dpsnprintf dpvsnprintf";
/// what the driver defines for its side
const SIDE: &str = "R_RegisterModule r_refdef r_texture_white R_BufferData_Store";

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    let here = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest");
    let own = |f: &str| {
        println!("cargo:rerun-if-changed={}", here.join(f).display());
        std::fs::read_to_string(here.join(f)).unwrap()
    };
    let (backend, textures, image) = (read("gl_backend.c"), read("gl_textures.c"), read("image.c"));
    for h in ["gl_backend.h", "r_textures.h", "render.h", "glquake.h", "vid.h", "zone.h", "matrixlib.h", "image.h", "xrs_glstate.h", "cap.h", "r_stats.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(h).display());
    }
    // (the second driver is for tests/backend_diff.rs)
    let (header, harness, driver) = (own("glstate_harness.h"), own("glstate_harness.c"), own("glstate_driver.c") + &own("backend_driver.c"));

    // the engine functions they call, original
    let mut shared = ["matrixlib.c", "mathlib.c"].map(read).concat();
    for line in image.lines().filter(|l| l.contains(" image_linearfromsrgb[") && l.ends_with(';') && l.starts_with(char::is_alphabetic) || l.starts_with("#define LERPBYTE")) {
        shared += line;
        shared += "\n";
    }
    for f in ["void Image_CopyMux(", "void Image_Copy8bitBGRA(", "void Image_MakeLinearColorsFromsRGB(", "static void Image_Resample32LerpLine (", "static void Image_Resample32Lerp(", "static void Image_Resample32Nolerp(", "void Image_Resample32(", "void Image_MipReduce32("] {
        shared += &function(&image, f);
    }

    let mut names: BTreeSet<String> = SHARED.split_whitespace().map(String::from).collect();
    defined(&shared, &mut names);
    let pointers = read("glquake.h");
    let gl: BTreeSet<String> = (backend.clone() + &textures).split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).filter(|w| w.starts_with("qgl") && pointers.contains(&format!("*{w})"))).map(String::from).collect();
    names.extend(gl.iter().cloned());
    let mut renames = String::new();
    for n in &names {
        renames += &format!("#define {n} glstate_{n}\n");
    }
    let engine_headers = "#include \"quakedef.h\"\n#include \"image.h\"\n#include \"jpeg.h\"\n#include \"image_png.h\"\n#include \"r_shadow.h\"\n";

    // qgl pointers
    let mut pointers = String::new();
    let mut choose = String::from("void glstate_usegl(int fake)\n{\n\tbookkeeping = fake;\n");
    for n in &gl {
        pointers += &format!("typeof({n}) {n};\n");
        if harness.contains(&format!(" fake_{n}(")) {
            let null = if n.starts_with("qglGen") { "null_gen" } else { "nothing" };
            choose += &format!("\t{n} = fake ? fake_{n} : (typeof({n})){null};\n");
        }
    }
    choose += "}\n";
    choose += "void glstate_optional(int have)\n{\n";
    for n in ["qglBlendFuncSeparate", "qglBufferStorage", "qglMapBufferRange"] {
        choose += &format!("\t{n} = have ? fake_{n} : NULL;\n");
    }
    choose += "}\n";
    let c = [renames.as_str(), engine_headers, &header, &pointers, &harness, &shared, &choose].concat();
    compile_engine_c(engine, out, "xrs_c_glstate_harness", &c);

    let mut names: BTreeSet<String> = SIDE.split_whitespace().map(String::from).collect();
    defined(&backend, &mut names);
    defined(&textures, &mut names);
    for (side, define) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        let mut c = String::from(define) + &renames;
        for n in &names {
            c += &format!("#undef {n}\n#define {n} glstate_{side}_{n}\n");
        }
        c += engine_headers;
        c += &header;
        c += "#include \"gl_backend.c\"\n#include \"gl_textures.c\"\n";
        c += &format!("#define T(name) glstate_{side}_test_##name\n");
        c += &driver;
        compile_engine_c(engine, out, &format!("xrs_c_glstate_{side}"), &c);
    }
}
