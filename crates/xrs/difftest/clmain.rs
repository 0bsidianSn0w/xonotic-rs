// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/clmain_diff.rs. What cl_main.c and view.c do each frame is compiled twice from the same source:
// as the original C (C_*) and with XRS_RUST (R_*), so that the glue is tested too. Both work on the same client and
// scene, `clm`, which the driver at the end restores in between, so even pointers have to be the same. Engine
// functions they call are static copies of the real ones, or stubs that log their arguments.
//
// The original C is changed in a few places (`FIXES`) where it uses memory that isn't there.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

const FIXES: &[(&str, &str)] = &[
    // frames that the model doesn't have
    (
        "if(e->render.model->animscenes[e->render.framegroupblend[0].frame].framecount > 1 || e->render.model->animscenes[e->render.framegroupblend[1].frame].framecount > 1)",
        "if(clm_multi(e->render.model, e->render.framegroupblend[0].frame) || clm_multi(e->render.model, e->render.framegroupblend[1].frame))",
    ),
    // an entity attached to itself multiplied its matrix in place
    ("Matrix4x4_Concat(&e->render.matrix, matrix, &matrix2);", "blendmatrix = *matrix;\n\t\tMatrix4x4_Concat(&e->render.matrix, &blendmatrix, &matrix2);"),
    // light on an entity without a model
    ("else if (ent->model->type == mod_sprite", "else if (ent->model && ent->model->type == mod_sprite"),
];

/// the functions that `src` defines: name and head
fn defined(src: &str) -> std::collections::BTreeMap<String, String> {
    let lines: Vec<&str> = src.lines().collect();
    let mut names = std::collections::BTreeMap::new();
    for w in lines.windows(2) {
        if w[1].starts_with('{') && w[0].contains('(') && w[0].starts_with(|c: char| c.is_ascii_alphabetic()) {
            let head = w[0].split('(').next().unwrap().trim_end();
            names.insert(head.rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap().to_string(), w[0].to_string());
        }
    }
    names
}

/// the cvars `src` reads
fn cvars(src: &str, names: &mut std::collections::BTreeSet<String>) {
    for member in [".value", ".integer"] {
        for (at, _) in src.match_indices(member) {
            let after = src[at + member.len()..].chars().next().unwrap();
            let name = src[..at].rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).next().unwrap();
            if !(after.is_ascii_alphanumeric() || after == '_' || name.is_empty()) {
                names.insert(name.to_string());
            }
        }
    }
}

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned()
    };
    for f in ["clmain_stubs.c", "clmain_driver.c"] {
        println!("cargo:rerun-if-changed=difftest/{f}");
    }
    for f in ["protocol.h", "client.h", "render.h", "xrs_ents.h", "xrs_clmain.h"] {
        read(f);
    }
    let (common, matrixlib, mathlib, protocol, prvm, clcollision) = (read("common.c"), read("matrixlib.c"), read("mathlib.c"), read("protocol.c"), read("prvm_cmds.c"), read("cl_collision.c"));
    let mut clmain = read("cl_main.c");
    for (from, to) in FIXES {
        assert_eq!(clmain.matches(from).count(), 1, "{from}");
        clmain = clmain.replace(from, to);
    }
    let view = read("view.c");

    // the real code that both sides use, with other names
    let mut shared = function(&common, "float Com_CalcRoll (");
    shared += &span(&matrixlib, "const matrix4x4_t identitymatrix =", "};\n");
    for f in ["Copy (", "Concat (", "ConcatScale (", "Invert_Simple (", "CreateScale (", "CreateFromQuakeEntity(", "Transform (", "Transform3x3 (", "OriginFromMatrix (", "SetOrigin (", "AdjustOrigin (", "Scale (", "Normalize (", "QuakeToDuke3D("] {
        shared += &function(&matrixlib, &format!("void Matrix4x4_{f}"));
    }
    shared += &function(&matrixlib, "double Matrix4x4_ScaleFromMatrix (");
    shared += &function(&mathlib, "void AngleVectors (");
    shared += &function(&mathlib, "float VectorNormalizeLength (");
    shared += &function(&mathlib, "void AngleVectorsDuke3DFLU (");
    shared += &span(&mathlib, "void AnglesFromVectors (", "\n#endif\n}\n");
    shared += &span(&protocol, "entity_state_t defaultstate =", "};\n");
    shared += &function(&clcollision, "model_t *CL_GetModelByIndex(int modelindex)");
    shared += &function(&clmain, "void CL_SetEntityColormapColors(");

    // the port, both versions
    let mut body = String::new();
    let blend = prvm.find("#ifndef XRS_RUST\nvoid VM_FrameBlendFromFrameGroupBlend(").map(|i| {
        let j = i + prvm[i..].find("\n#endif\n").unwrap() + 8;
        prvm[i..j].to_string()
    });
    body += &blend.expect("VM_FrameBlendFromFrameGroupBlend");
    body += &function(&clmain, "void CL_ClearState(void)");
    body += &function(&clmain, "void CL_ExpandCSQCRenderEntities(int num)");
    body += &function(&clmain, "void CL_MeshEntities_Scene_AddRenderEntity(void)");
    body += &span(&clmain, "#ifndef XRS_RUST\nvoid CL_UpdateRenderEntity(", "/*\n===============\nCL_UpdateWorld\n").replace("/*\n===============\nCL_UpdateWorld\n", "");
    body += &span(&clmain, "#ifndef XRS_RUST\nstatic void CL_UpdateEntityShading_GetDirectedFullbright(", "\nqbool vid_opened").replace("\nqbool vid_opened", "\n");
    body += &span(&view, "void V_StartPitchDrift (void)", "void V_MakeViewIsometric(void)\n").replace("void V_MakeViewIsometric(void)\n", "");
    body += &span(&view, "#ifndef XRS_RUST\nvoid V_FadeViewFlashs(void)", "#endif\n");
    body += &function(&view, "void V_CalcViewBlend(void)");
    // variables that the driver has in `clm`
    let body: String = body.split_inclusive('\n').filter(|l| !(l.starts_with("extern ") || l.starts_with("static cshift_t v_cshift;") || l.starts_with("matrix4x4_t viewmodelmatrix_"))).collect();

    let mut c = String::from(include_str!("clmain_stubs.c"));
    let functions = defined(&shared);
    for n in functions.keys() {
        c += &format!("#undef {n}\n#define {n} clm_{n}\n");
    }
    c += "#define identitymatrix clm_identitymatrix\n#define defaultstate clm_defaultstate\n";
    for head in functions.values() {
        c += &format!("{head};\n");
    }
    let mut names = std::collections::BTreeSet::new();
    cvars(&shared, &mut names);
    cvars(&body, &mut names);
    let sources: Vec<String> = ["view.c", "cl_main.c", "cl_input.c", "cl_parse.c", "cl_screen.c", "gl_rmain.c", "gl_rsurf.c", "r_shadow.c", "r_lightning.c", "r_sprites.c", "gl_backend.c", "model_brush.c", "cl_particles.c", "cl_collision.c", "collision.c", "sv_main.c", "console.c", "com_ents.c", "vid_shared.c", "prvm_edict.c", "prvm_cmds.c", "host.c"]
        .iter()
        .filter(|f| engine.join(f).exists())
        .map(|f| String::from_utf8_lossy(&std::fs::read(engine.join(f)).unwrap()).into_owned())
        .collect();
    let mut table = String::new();
    for n in &names {
        // the default is the second string of the definition
        let default = sources.iter().find_map(|s| {
            let i = s.find(&format!("cvar_t {n} = {{"))?;
            s[i..].lines().next()?.split('"').nth(3)?.parse::<f32>().ok()
        });
        c += &format!("#define {n} clm_{n}\nstatic cvar_t {n};\n");
        table += &format!("\t{{&{n}, {:?}f, \"{n}\"}},\n", default.unwrap_or(0.0));
    }
    c += &shared;
    let functions = defined(&body);
    for (side, def) in [("C", ""), ("R", "#define XRS_RUST\n")] {
        c += &format!("#undef XRS_RUST\n{def}");
        // the Rust calls these by their names
        let names: Vec<_> = functions.iter().filter(|(n, _)| !n.starts_with("xrs_")).collect();
        for (n, _) in &names {
            c += &format!("#undef {n}\n#define {n} clm_{side}_{n}\n");
        }
        c += &format!("#define v_cvars clm_{side}_v_cvars\n#define muzzleflashorigin clm_{side}_muzzleflashorigin\n");
        for (_, head) in &names {
            // (static functions that only one side has are never used on the other)
            if !head.starts_with("static") || body.matches(&format!("\n{head}\n")).count() > 1 {
                c += &format!("{head};\n");
            }
        }
        c += &body;
        for (n, _) in &names {
            c += &format!("#undef {n}\n");
        }
        c += "#undef v_cvars\n#undef muzzleflashorigin\n";
    }
    c += &format!("static const struct {{ cvar_t *v; float def; const char *name; }} clm_cvars[] = {{\n{table}}};\n");
    c += include_str!("clmain_driver.c");
    compile_engine_c(engine, out, "xrs_c_clmain", &c);
}
