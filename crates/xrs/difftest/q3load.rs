// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/q3load_diff.rs: everything Mod_Q3BSP_Load of model_brush.c does (without entities, shaders and
// the renderer), in the surroundings that q3load.c gives it. Compiled twice: C_q3load is the original C, R_q3load has
// the engine's side of the port, which calls the Rust.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    for f in ["curves.h", "mathlib.h", "image.h", "model_brush.h", "model_shared.h", "model_q3bsp.h", "collision.h", "bih.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
    }
    let harness_file = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/q3load.c");
    println!("cargo:rerun-if-changed={}", harness_file.display());
    let harness = std::fs::read_to_string(harness_file).unwrap();
    let (mb, ms, collision, polygon, zone, image, matrix, common) =
        (read("model_brush.c"), read("model_shared.c"), read("collision.c"), read("polygon.c"), read("zone.c"), read("image.c"), read("matrixlib.c"), read("com_msg.c"));

    // functions that the loaders call: always the C, as static functions with names of their own
    let mut helpers = String::from("static unsigned char image_srgbfromlinear_lightmap[256];\n");
    let mut add = |src: &str, signature: &str, name: &str| {
        helpers += &format!("#define {name} X(q3l_{name})\n");
        helpers += &function(src, signature);
    };
    for f in ["NewArray", "FreeArray", "AllocRecord", "IndexRange", "RecordAtIndex"] {
        let start = zone.find(&format!("Mem_ExpandableArray_{f}(")).unwrap();
        let line = zone[..start].rfind('\n').unwrap() + 1;
        let signature = &zone[line..start + 20 + f.len() + 1];
        add(&zone, signature, &format!("Mem_ExpandableArray_{f}"));
    }
    add(&common, "float BuffLittleFloat (", "BuffLittleFloat");
    add(&common, "int BuffLittleLong (", "BuffLittleLong");
    let mathlib = read("mathlib.c");
    add(&mathlib, "unsigned int CeilPowerOf2(", "CeilPowerOf2");
    add(&mathlib, "void PlaneClassify(", "PlaneClassify");
    add(&mathlib, "void BoxFromPoints(", "BoxFromPoints");
    add(&polygon, "void PolygonD_QuadForPlane(", "PolygonD_QuadForPlane");
    add(&polygon, "void PolygonD_Divide(", "PolygonD_Divide");
    add(&ms, "void Mod_AllocSurfMesh(", "Mod_AllocSurfMesh");
    add(&ms, "void Mod_SnapVertices(", "Mod_SnapVertices");
    add(&ms, "int Mod_RemoveDegenerateTriangles(", "Mod_RemoveDegenerateTriangles");
    add(&ms, "void Mod_BuildTextureVectorsFromNormals(", "Mod_BuildTextureVectorsFromNormals");
    add(&image, "void Image_MakesRGBColorsFromLinear_Lightmap(", "Image_MakesRGBColorsFromLinear_Lightmap");
    for f in ["Matrix4x4_CreateScale3", "Matrix4x4_CreateTranslate", "Matrix4x4_Concat", "Matrix4x4_ConcatTranslate", "Matrix4x4_FromArrayDoubleD3D"] {
        let start = matrix.find(&format!("void {f} (")).unwrap_or_else(|| panic!("{f}"));
        add(&matrix[start..], &format!("void {f} ("), f);
    }
    for f in ["Q3PatchDimForTess", "Q3PatchTesselateFloat", "Q3PatchTesselationOnX", "Q3PatchTesselationOnY", "Q3PatchAdjustTesselation", "Q3PatchTriangleElements"] {
        helpers += &format!("#define {f} X(q3l_{f})\n");
    }
    helpers += &read("curves.c");
    for f in ["mdfour_begin", "mdfour_update", "mdfour_result", "mdfour", "Com_BlockChecksum", "Com_BlockFullChecksum"] {
        helpers += &format!("#define {f} X(q3l_{f})\n");
    }
    helpers += &read("mdfour.c");
    helpers += &function(&collision, "static float furthestplanedist_float(");
    let brush = function(&collision, "colbrushf_t *Collision_NewBrushFromPlanes(");
    for line in collision.lines().filter(|l| ["#define COLLISION_SNAP", "#define COLLISION_PLANE", "#define COLLISION_EDGEDIR"].iter().any(|p| l.starts_with(p))) {
        helpers += &format!("{line}\n");
    }
    helpers += "#define Collision_NewBrushFromPlanes X(q3l_Collision_NewBrushFromPlanes)\n#define Collision_ValidateBrush(b) ((void)(b))\n";
    helpers += &brush;

    // the engine's part, with both sides of the port
    let between = |a: &str, b: &str| {
        let i = mb.find(a).unwrap_or_else(|| panic!("{a} not found"));
        let j = mb[i..].find(b).unwrap_or_else(|| panic!("{b} not found")) + i;
        &mb[i..j]
    };
    let mut slices = function(&mb, "static void Mod_BSP_LoadNodes_RecursiveSetParent(");
    slices += &span(&mb, "#ifdef XRS_RUST\n// xonotic-rs: in crates/xrs/src/q3load/portals.rs", "\n#endif // XRS_RUST\n");
    slices += between("#ifdef XRS_RUST\n// xonotic-rs: the loaders of the Q3BSP lumps", "#ifndef XRS_RUST\nstatic void Mod_Q3BSP_LightPoint(");
    slices += &function(&mb, "static void Mod_Q3BSP_LoadTextures(");
    slices += between("#ifdef XRS_RUST\n// xonotic-rs: lists what goes into the BIH", "static void Mod_Q3BSP_Load(model_t *mod");
    slices += &function(&mb, "static void Mod_Q3BSP_Load(model_t *mod");

    for (prefix, define, name) in [("C_", "", "xrs_c_q3load"), ("R_", "#define XRS_RUST\n", "xrs_r_q3load")] {
        let engine_part = format!("{helpers}\n{define}{slices}\n");
        let c = format!("#define X(name) {prefix}##name\n#define X2(name) X(name)\n{}", harness.replace("@ENGINE@", &engine_part));
        compile_engine_c(engine, out, name, &c);
    }
}
