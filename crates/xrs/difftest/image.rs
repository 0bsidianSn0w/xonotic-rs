// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// reference C for tests/image_diff.rs: the original side of every #ifndef XRS_RUST in image.c, with its exported
// names, globals, allocations and prints redirected. Also the two engine functions the Rust calls (xrs_image_alloc,
// xrs_image_print). The logs and image sizes are per thread, as tests run in parallel.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

const PRELUDE: &str = r#"
#include "quakedef.h"
#include "image.h"
#include "wad.h"
_Thread_local int C_image_width, C_image_height;
unsigned int C_image_palette[256];
static _Thread_local char image_log[2][8192];
static void image_put(int side, const char *msg) { size_t l = strlen(image_log[side]), m = strlen(msg); if (l + m < sizeof(image_log[side])) memcpy(image_log[side] + l, msg, m + 1); }
void xrs_image_print(const char *msg) { image_put(1, msg); }
#undef vsnprintf
static void image_printf(const char *fmt, ...) { char b[4096]; va_list a; va_start(a, fmt); vsnprintf(b, sizeof(b), fmt, a); va_end(a); image_put(0, b); }
const char *C_image_log(int side) { return image_log[side]; }
void C_image_clearlog(void) { image_log[0][0] = image_log[1][0] = 0; }
// zeroed like Mem_Alloc, "out of memory" above 64 MB, with the size in front and a guard behind
void *xrs_image_alloc(size_t size)
{
	unsigned char *p;
	if (size == 0 || size > 64 << 20) return NULL;
	p = (unsigned char *)calloc(1, size + 32);
	*(size_t *)p = size;
	memset(p + 16 + size, 0xEE, 16);
	return p + 16;
}
size_t C_image_size(const void *p) { return *(const size_t *)((const char *)p - 16); }
int C_image_free(void *p)
{
	int i, ok = 1;
	size_t size = C_image_size(p);
	for (i = 0;i < 16;i++) ok &= ((unsigned char *)p)[size + i] == 0xEE;
	free((char *)p - 16);
	return ok;
}
#define BuffLittleShort C_image_BuffLittleShort
#define BuffLittleLong C_image_BuffLittleLong
#define image_width C_image_width
#define image_height C_image_height
#undef Mem_Alloc
#undef Mem_Free
#define Mem_Alloc(pool, size) xrs_image_alloc(size)
#define Mem_Free(p) C_image_free(p)
#define Con_Print(m) image_put(0, m)
#define Con_Printf image_printf
#define palette_bgra_transparent C_image_palette
#define palette_bgra_font C_image_palette
#define q2palette_bgra_complete C_image_palette
#define Image_CopyMux C_Image_CopyMux
#define Image_GammaRemapRGB C_Image_GammaRemapRGB
#define Image_Copy8bitBGRA C_Image_Copy8bitBGRA
#define LoadPCX_QWSkin C_LoadPCX_QWSkin
#define LoadPCX_PaletteOnly C_LoadPCX_PaletteOnly
#define LoadTGA_BGRA C_LoadTGA_BGRA
#define LoadWAL_GetMetadata C_LoadWAL_GetMetadata
#define Image_MakeLinearColorsFromsRGB C_Image_MakeLinearColorsFromsRGB
#define Image_MakesRGBColorsFromLinear_Lightmap C_Image_MakesRGBColorsFromLinear_Lightmap
#define fixtransparentpixels C_fixtransparentpixels
#define Image_Resample32 C_Image_Resample32
#define Image_MipReduce32 C_Image_MipReduce32
#define Image_HeightmapToNormalmap_BGRA C_Image_HeightmapToNormalmap_BGRA
"#;

// the static ones, and the per-thread image size
const EXPORTS: &str = r#"
void C_Image_CopyAlphaFromBlueBGRA(unsigned char *o, const unsigned char *i, int w, int h) { Image_CopyAlphaFromBlueBGRA(o, i, w, h); }
unsigned char *C_LoadPCX_BGRA(const unsigned char *f, int n, int *m) { return LoadPCX_BGRA(f, n, m); }
unsigned char *C_LoadWAL_BGRA(const unsigned char *f, int n, int *m) { return LoadWAL_BGRA(f, n, m); }
unsigned char *C_LoadLMP_BGRA(const unsigned char *f, int n, int *m) { return LoadLMP_BGRA(f, n, m); }
unsigned char *C_LoadConChars_BGRA(const unsigned char *f, int n, int *m) { return LoadConChars_BGRA(f, n, m); }
int *C_image_dims(int i) { return i ? &C_image_height : &C_image_width; }
"#;

pub fn build(engine: &Path, out: &Path) {
    let file = engine.join("image.c");
    println!("cargo:rerun-if-changed={}", file.display());
    println!("cargo:rerun-if-changed={}", engine.join("image.h").display());
    let src = std::fs::read_to_string(file).unwrap();
    let mut c = String::from(PRELUDE);
    // from the first routine up to the end of the last decoder; the #ifndef before it and the #else after it are
    // outside, the ones around the two file header structs inside
    let last = function(&src, "static unsigned char *LoadConChars_BGRA(");
    let msg = engine.join("com_msg.c");
    println!("cargo:rerun-if-changed={}", msg.display());
    let msg = std::fs::read_to_string(msg).unwrap();
    c += &function(&msg, "int BuffLittleLong (");
    c += &function(&msg, "short BuffLittleShort (");
    c += "#ifndef XRS_RUST\n";
    c += &span(&src, "static void Image_CopyAlphaFromBlueBGRA(", &last);
    c += "#endif\n";
    c += &span(&src, "static unsigned char image_linearfromsrgb[256];", &function(&src, "void Image_MakesRGBColorsFromLinear_Lightmap("));
    c += &function(&src, "int fixtransparentpixels(unsigned char *data, int w, int h)\n{");
    c += &span(&src, "static void Image_Resample32LerpLine", &function(&src, "void Image_HeightmapToNormalmap_BGRA("));
    c += EXPORTS;
    compile_engine_c(engine, out, "xrs_c_image", &c);
}
