// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/shadow_diff.rs. The regions of r_shadow.c, gl_rmain.c, gl_backend.c and model_shared.c that
// call crates/xrs/src/shadow are compiled twice in one file: as the original C (C_*), and with XRS_RUST as the
// engine's thin callers of the Rust (R_*). Both work on the same engine globals, which shadow.c (the harness)
// fills with random scenes, and it compares everything either of them wrote.
use crate::difftest::{compile_engine_c, function, span};
use std::collections::BTreeSet;
use std::path::Path;

/// Names defined at file scope in a piece of engine source (functions and variables, not types and statics).
pub(crate) fn defined(src: &str, names: &mut BTreeSet<String>) {
    for line in src.lines() {
        if !line.starts_with(|c: char| c.is_ascii_alphabetic()) || ["typedef", "extern", "static", "struct", "enum", "union", "return"].iter().any(|k| line.starts_with(k)) {
            continue;
        }
        let head = &line[..line.find(['=', '(', '{', ';']).unwrap_or(line.len())];
        for part in head.split(',') {
            let part = part.split('[').next().unwrap().trim_end();
            let name = part.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap();
            // a lone word is the end of a typedef
            if name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') && (part.len() > name.len() || head.contains(',')) {
                names.insert(name.to_string());
            }
        }
    }
}

/// functions defined in the compiled-twice regions
const FUNCTIONS: &[&str] = &[
    "r_shadow_bouncegrid_paths",
    "R_CullFrustum",
    "R_CullBox",
    "_R_CullBox",
    "R_CanSeeBox",
    "R_CanSee_Setup",
    "R_CanSee_Trace",
    "R_View_UpdateEntityVisible",
    "R_View_SetFrustum",
    "bboxedges",
    "R_ScissorForBBox",
    "Mod_AllocLightmap_Reset",
    "Mod_AllocLightmap_Block",
    "R_Shadow_CalcTriangleSideMask",
    "R_Shadow_CalcBBoxSideMask",
    "R_Shadow_CalcSphereSideMask",
    "R_Shadow_CullFrustumSides",
    "R_Shadow_ChooseSidesFromBox",
    "R_Shadow_ShadowMapFromList",
    "R_Shadow_BounceGrid_CheckEnable",
    "R_Shadow_BounceGrid_GenerateSettings",
    "R_Shadow_BounceGrid_UpdateSpacing",
    "R_Shadow_BounceGrid_RefractiveIndexAtPoint",
    "R_Shadow_BounceGrid_RefractiveIndex",
    "R_Shadow_BounceGrid_AssignPhotons_Task",
    "R_Shadow_BounceGrid_Slice",
    "R_Shadow_BounceGrid_Slice_Task",
    "R_Shadow_BounceGrid_EnqueueSlices_Task",
    "R_Shadow_BounceGrid_BlurPixelsInDirection",
    "R_Shadow_BounceGrid_BlurPixels_Task",
    "R_Shadow_BounceGrid_ConvertPixelsAndUpload",
    "R_Shadow_BounceGrid_ClearTex_Task",
    "R_Shadow_BounceGrid_TracePhotons_Shot",
    "R_Shadow_BounceGrid_TracePhotons_ShotTask",
    "R_Shadow_BounceGrid_Trace",
    "R_Shadow_BounceGrid_EnqueuePhotons_Task",
    "R_Shadow_UpdateBounceGridTexture",
    "R_Shadow_ScissorForBBox",
    "R_Shadow_ComputeShadowCasterCullingPlanes",
    "R_Shadow_PrepareLight",
    "R_Shadow_DrawLightShadowMaps",
    "shadow_packatlas",
    "R_RTLight_Uncompile",
    "R_RTLight_Update",
    "R_RTLight_Alloc",
    "R_RTLight_Compile",
    "R_Shadow_NewWorldLight",
    "R_Shadow_UpdateWorldLight",
    "R_Shadow_AddWorldLight",
    "R_Shadow_ScanRTLight",
    "R_Shadow_LoadWorldLights",
    "R_Shadow_PrintRTLight",
    "R_Shadow_GrowText",
    "R_Shadow_SaveWorldLights",
    "R_Shadow_ScanLight",
    "R_Shadow_LoadLightsFile",
    "R_Shadow_CopyKey",
    "R_Shadow_ScanFloats",
    "R_Shadow_LoadWorldLightsFromMap_LightArghliteTyrlite",
    "R_Shadow_DrawEntityShadow",
    "R_Shadow_SetupEntityLight",
    "R_Shadow_DrawWorldLight",
    "R_Shadow_DrawEntityLight",
    "R_Shadow_LightFrame",
    "R_Shadow_LightDraw",
    "R_Shadow_DrawLight",
    "R_Shadow_DrawSceneLights",
    "R_Shadow_PrepareLights_AddSceneLight",
    "R_Shadow_ResizeSceneLights",
    "shadow_scenelights",
    "R_BeginCoronaQuery",
    "R_DrawCorona",
    "spritetexcoord2f",
    "r_shadow_coronaqueries",
    "R_Corona_Query",
    "R_Corona_Queried",
    "R_Corona_Result",
    "R_Corona_Sees",
    "R_Corona_Draw",
    "R_Shadow_DrawCoronas",
    "R_Shadow_PrepareModelShadows",
    "R_Shadow_DrawModelShadowMaps",
    "r_shadow_nummodelshadows",
    "r_shadow_modelshadows",
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap_or_else(|_| String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned())
    };
    for h in ["client.h", "render.h", "r_shadow.h", "model_brush.h", "model_shared.h", "mathlib.h", "matrixlib.h", "zone.h", "taskqueue.h", "xrs_shadow.h", "common.c"] {
        println!("cargo:rerun-if-changed={}", engine.join(h).display());
    }
    let here = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("difftest/shadow.c");
    println!("cargo:rerun-if-changed={}", here.display());
    let harness = std::fs::read_to_string(here).unwrap();
    let (stubs, tests) = harness.split_once("// ---- tests ----\n").unwrap();
    let (rmain, backend, shadow, models) = (read("gl_rmain.c"), read("gl_backend.c"), read("r_shadow.c"), read("model_shared.c"));

    // compiled once
    let mut shared = read("matrixlib.c") + &read("mathlib.c");
    let zone = read("zone.c");
    shared += &function(&zone, "size_t Mem_ExpandableArray_IndexRange(");
    shared += &function(&zone, "void *Mem_ExpandableArray_RecordAtIndex(");
    shared += "\n";
    shared += &function(&read("common.c"), "qbool COM_ParseToken_Simple(");
    // all globals of r_shadow.c
    let mut globals = span(&shadow, "typedef enum r_shadow_rendermode_e\n", "\nextern int con_vislines;\n");
    globals += &function(&shadow, "static void R_Shadow_BounceGrid_FreeHighPixels(");
    globals += &function(&shadow, "static void R_Shadow_ResizeShadowArrays(");
    globals += &function(&shadow, "qbool R_Shadow_ShadowMappingEnabled(");
    let viewport = ["void R_Viewport_TransformToScreen(", "static void R_Viewport_ApplyNearClipPlaneFloatGL(", "void R_Viewport_InitOrtho(", "void R_Viewport_InitOrtho3D(", "void R_Viewport_InitPerspective("]
        .map(|f| function(&backend, f))
        .concat();

    // compiled twice
    let mut twice = span(&rmain, "static void R_GetCornerOfBox(", "\nstatic qbool _R_CullBox(").replace("\nstatic qbool _R_CullBox(", "\n");
    let once = std::mem::take(&mut twice);
    twice += &function(&rmain, "static qbool _R_CullBox(");
    twice += &function(&rmain, "qbool R_CullFrustum(");
    twice += &function(&rmain, "qbool R_CullBox(");
    twice += &span(&rmain, "#ifndef XRS_RUST\nqbool R_CanSeeBox(", "\n#endif\n");
    twice += &span(&rmain, "static void R_View_UpdateEntityVisible (void)\n", "\n}\n#endif\n");
    let frustum = &rmain[rmain.find("#ifndef XRS_RUST\nstatic void R_View_SetFrustum(").expect("R_View_SetFrustum")..];
    twice += &frustum[..frustum.find("static void R_View_Update(").unwrap()];
    twice += &span(&backend, "#ifndef XRS_RUST\nstatic int bboxedges", "\n}\n#endif\n");
    let atlas = &models[models.find("#ifndef XRS_RUST\nvoid Mod_AllocLightmap_Reset(").expect("Mod_AllocLightmap_Reset")..];
    twice += &atlas[..atlas.find("void Mod_AllocLightmap_Free(").unwrap()];
    twice += &span(&models, "#ifndef XRS_RUST\nqbool Mod_AllocLightmap_Block(", "\n#endif\n");
    let until = |from: &str, to: &str| {
        let i = shadow.find(from).unwrap_or_else(|| panic!("{from}"));
        let j = shadow[i..].find(to).unwrap_or_else(|| panic!("{to}")) + i;
        shadow[i..j].to_string()
    };
    twice += &until("#ifndef XRS_RUST\nint R_Shadow_CalcTriangleSideMask(", "void R_Shadow_ShadowMapFromList(");
    twice += &function(&shadow, "void R_Shadow_ShadowMapFromList(");
    twice += &until("static qbool R_Shadow_BounceGrid_CheckEnable(", "void R_Shadow_RenderMode_VisibleLighting(");
    twice += &function(&shadow, "qbool R_Shadow_ScissorForBBox(");
    twice += &until("#ifndef XRS_RUST\nstatic void R_Shadow_ComputeShadowCasterCullingPlanes(", "static void R_Shadow_DrawWorldShadow_ShadowMap(");
    twice += &function(&shadow, "void R_RTLight_Uncompile(");
    twice += &until("#ifndef XRS_RUST\nvoid R_RTLight_Update(", "void R_RTLight_Uncompile(");
    twice += &until("static dlight_t *R_Shadow_NewWorldLight(", "static void R_Shadow_FreeWorldLight(");
    // two loops of the original read or write out of bounds: a cubemap that is only a quote, a key that is empty or spaces
    let patch = |src: String, from: &str, to: &str| {
        assert_eq!(src.matches(from).count(), 1, "{from}");
        src.replace(from, to)
    };
    let files = until("#ifndef XRS_RUST\nvoid R_Shadow_LoadWorldLights(void)\n{", "static void R_Shadow_SetCursorLocationForView(");
    let files = patch(files, "if (cubemapname[0] == '\"' && ", "if (cubemapname[0] == '\"' && cubemapname[1] && ");
    twice += &patch(files, "while (key[strlen(key)-1] == ' ')", "while (key[0] && key[strlen(key)-1] == ' ')");
    twice += &until("#ifndef XRS_RUST\nstatic void R_Shadow_DrawEntityShadow(", "static void R_Shadow_FreeDeferred(void)\n{");
    twice += &until("#ifndef XRS_RUST\n#define MAX_SCENELIGHTS 65536\n", "void R_Shadow_DrawLightSprites(void);\nvoid R_Shadow_PrepareLights(");
    twice += "static void shadow_scenelights(void)\n{\n";
    twice += "#ifndef XRS_RUST\n\tint flag, lnum;\n\tsize_t lightindex, range;\n\tdlight_t *light;\n\tfloat f;\n#else\n\txrs_lightframe_t f;\n\txrs_scenelights_t s;\n#endif\n";
    twice += &until("#ifndef XRS_RUST\n\tr_shadow_scenenumlights = 0;\n", "\t// if we're doing shadowmaps we need to prepare the atlas layout now\n");
    twice += "}\n";
    twice += &until("#ifndef XRS_RUST\nstatic void R_BeginCoronaQuery(", "static dlight_t *R_Shadow_NewWorldLight(");
    twice += "static void shadow_packatlas(void)\n{\n\tint lnum;\n";
    twice += &until("\t// if we're doing shadowmaps we need to prepare the atlas layout now\n", "\tif (r_editlights.integer)\n");
    twice += "}\n";
    twice += "static int r_shadow_nummodelshadows;\nstatic entity_render_t *r_shadow_modelshadows[MAX_MODELSHADOWS];\n";
    twice += &function(&shadow, "void R_Shadow_PrepareModelShadows(");
    twice += &function(&shadow, "static void R_Shadow_DrawModelShadowMaps(void)\n{");

    let mut c = String::from("#include \"quakedef.h\"\n#include \"r_shadow.h\"\n#include \"cl_collision.h\"\n#include \"image.h\"\n#include \"xrs_shadow.h\"\n");
    // Everything below gets a name of its own, as other reference libraries cut out the same things.
    let mut names = BTreeSet::new();
    defined(&shared, &mut names);
    defined(&globals, &mut names);
    defined(&viewport, &mut names);
    names.insert("r_shadow_worldlightsarray".into());
    names.insert("matrix_attenuationxyz".into());
    names.insert("matrix_attenuationz".into());
    for line in stubs.lines() {
        if let Some(list) = line.strip_prefix("// engine names: ") {
            names.extend(list.split_whitespace().map(String::from));
        }
    }
    for n in &names {
        c += &format!("#undef {n}\n#define {n} shadow_{n}\n");
    }
    c += stubs;
    c += &shared;
    c += "#define MAX_MODELSHADOWS 256\n";
    c += &globals;
    c += &viewport;
    c += &once;
    c += &span(&shadow, "matrix4x4_t matrix_attenuationxyz =\n", "\n};\n");
    c += &span(&shadow, "matrix4x4_t matrix_attenuationz =\n", "\n};\n");
    for (prefix, define) in [("C", "#undef XRS_RUST\n"), ("R", "#define XRS_RUST\n")] {
        c += define;
        for &f in FUNCTIONS {
            c += &format!("#undef {f}\n#define {f} {prefix}_shadow_{f}\n");
        }
        c += "#undef R_Shadow_CalcEntitySideMask\n";
        c += &twice;
    }
    for &f in FUNCTIONS {
        c += &format!("#undef {f}\n");
    }
    c += "#undef XRS_RUST\n";
    c += tests;
    compile_engine_c(engine, out, "xrs_c_shadow", &c);
}
