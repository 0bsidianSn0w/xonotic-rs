// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/font_diff.rs: all of ft2.c, compiled twice: as the engine's original C (names starting with
// font_C_) and with XRS_RUST defined (font_R_), the C around the Rust. So the test covers that glue too.
// font_harness.c has the engine around it, with a made-up FreeType, and the code that drives both.
use crate::difftest::compile_engine_c;
use std::path::Path;

/// every global name of the engine that ft2.c or the harness defines
const NAMES: &str = "
    r_font_disable_freetype r_font_size_snapping r_font_kerning r_font_diskcache r_font_compress r_font_nonpoweroftwo developer_font
    r_font_disable_incmaps qFT_Init_FreeType qFT_Done_FreeType qFT_New_Memory_Face qFT_Done_Face qFT_Select_Size qFT_Request_Size
    qFT_Set_Char_Size qFT_Set_Pixel_Sizes qFT_Load_Glyph qFT_Load_Char qFT_Get_Char_Index qFT_Render_Glyph qFT_Get_Kerning qFT_Attach_Stream
    Font_CloseLibrary Font_OpenLibrary Font_Init font_start font_shutdown font_newmap
    Con_Printf Con_DPrintf Con_Print Con_DPrint dp__strlcpy dpsnprintf va _Mem_Alloc _Mem_Free _Mem_AllocPool _Mem_FreePool
    FS_LoadFile FS_FileExists Draw_NewPic Draw_IsPicLoaded Draw_GetPicName Sys_LoadDependency Sys_FreeLibrary Cvar_RegisterVariable CeilPowerOf2
    vid vid_height vid_conwidth vid_conheight dp_fonts
    run dump_log hostile real_font has_freetype bench_text bench_load bench_setup";
/// what the Rust exports instead when it is there (with this prefix in the tests)
const PORTED: &str = "
    Font_VirtualToRealSize Font_SnapTo Font_IndexForSize Font_MapForIndex Font_GetMapForChar Font_LoadMapForIndex FontMap_FindForChar
    Font_GetKerningForMap Font_GetKerningForSize Font_Alloc Font_LoadFont Font_UnloadFont";

/// The C with three changes, for input on which it hangs or crashes; the port does what these make of it.
fn reference(ft2: &str) -> String {
    let mut c = ft2.to_string();
    let mut change = |a: &str, b: &str| {
        assert_eq!(c.matches(a).count(), 1, "{a}");
        c = c.replace(a, b);
    };
    // two "continue"s from when this was a for loop: they repeat the same character forever
    change("map->glyphs[mapch].image = true;\n\t\t\tcontinue;", "map->glyphs[mapch].image = true;\n\t\t\tgoto advance;");
    change("(unsigned long)ch, font->name);\n\t\t\t\tcontinue;", "(unsigned long)ch, font->name);\n\t\t\t\tgoto advance;");
    change("\t\t++mapch; ++ch;\n", "\t\tadvance: ++mapch; ++ch;\n");
    // a font that was unloaded because one of its sizes failed has no face for the next size
    change(
        "\t\tif (!Font_SetSize(font, intSize, intSize))\n\t\t{\n\t\t\tCon_Printf(CON_ERROR \"ERROR: can't set size for font %s: %f ((%f))\\n\", font->name, size, intSize);\n\t\t\treturn -1;",
        "\t\tif (!Font_SetSize(font, intSize, intSize) || !fontface)\n\t\t{\n\t\t\tCon_Printf(CON_ERROR \"ERROR: can't set size for font %s: %f ((%f))\\n\", font->name, size, intSize);\n\t\t\treturn -1;",
    );
    c
}

pub fn build(engine: &Path, out: &Path) {
    for f in ["ft2.c", "ft2.h", "ft2_defs.h", "ft2_fontdefs.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
    }
    let ft2 = std::fs::read_to_string(engine.join("ft2.c")).unwrap();
    let harness = Path::new(env!("CARGO_MANIFEST_DIR")).join("difftest/font_harness.c");
    println!("cargo:rerun-if-changed={}", harness.display());
    let harness = std::fs::read_to_string(harness).unwrap();
    let (mocks, drivers) = harness.split_once("//@ENGINE\n").unwrap();
    for side in ["C", "R"] {
        let mut c = String::new();
        for n in NAMES.split_whitespace() {
            c += &format!("#define {n} font_{side}_{n}\n");
        }
        for n in PORTED.split_whitespace() {
            c += &if side == "C" { format!("#define {n} font_C_{n}\n") } else { format!("#define {n} xrs_{n}\n") };
        }
        if side == "R" {
            c += "#define XRS_RUST\n";
        }
        c += mocks;
        c += &if side == "C" { reference(&ft2) } else { ft2.clone() };
        c += drivers;
        compile_engine_c(engine, out, &format!("xrs_c_font_{side}"), &c);
    }
}
