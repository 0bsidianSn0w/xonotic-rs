// Copyright (C) 1996-1997 Id Software, Inc.
// Copyright (C) 2000-2026 DarkPlaces contributors,
// mainly Ashley Rose Hale (LadyHavoc), Rudolf Polzer (divVerent), eihrul and David Knapp (Cloudwalk)
// (full list: engine/CREDITS.md and the engine's git history)
// Copyright (C) 2026 xonotic-rs contributors
//
// Ported to Rust from engine/gl_backend.c of DarkPlaces; the original copyright and licence above carry
// over to this translation.
//
// This program is free software; you can redistribute it and/or modify it under the terms of the GNU General
// Public License as published by the Free Software Foundation; either version 2 of the License, or (at your
// option) any later version.
//
// This program is distributed in the hope that it will be useful, but WITHOUT ANY WARRANTY; without even the
// implied warranty of MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE. See the GNU General Public License
// (LICENSE) for more details.

//! OpenGL as the backend sees it: its functions, the constants used, and what it needs of the engine.
//! engine/xrs_glstate.h has the same records; tests/backend_diff.rs checks that the lists of functions agree.

use core::ffi::{c_char, c_int, c_uint, c_void};

use crate::sys::r_meshbuffer_t;

macro_rules! gl_functions {
    ({$($name:ident: fn($($arg:ty),*) $(-> $ret:ty)?;)*} optional {$($opt:ident: fn($($oarg:ty),*) $(-> $oret:ty)?;)*}) => {
        /// `xrs_glfns_t`: copies of the engine's qgl pointers, taken when the backend starts (after the context was
        /// made). The optional ones are not there on every driver.
        #[repr(C)]
        pub struct GlFunctions {
            $(pub(crate) $name: unsafe extern "system" fn($($arg),*) $(-> $ret)?,)*
            $(pub(crate) $opt: Option<unsafe extern "system" fn($($oarg),*) $(-> $oret)?>,)*
        }
        /// for tests/backend_diff.rs
        #[cfg(feature = "difftest")]
        pub const GL_FUNCTION_NAMES: &[&str] = &[$(stringify!($name),)* $(stringify!($opt),)*];
    };
}

gl_functions! {{
    attach_shader: fn(c_uint, c_uint);
    bind_attrib_location: fn(c_uint, c_uint, *const c_char);
    bind_frag_data_location: fn(c_uint, c_uint, *const c_char);
    bind_framebuffer: fn(u32, c_uint);
    bind_renderbuffer: fn(u32, c_uint);
    blend_equation: fn(u32);
    blend_func: fn(u32, u32);
    blit_framebuffer: fn(c_int, c_int, c_int, c_int, c_int, c_int, c_int, c_int, u32, u32);
    buffer_data: fn(u32, isize, *const c_void, u32);
    buffer_sub_data: fn(u32, isize, isize, *const c_void);
    check_framebuffer_status: fn(u32) -> u32;
    clear: fn(u32);
    clear_color: fn(f32, f32, f32, f32);
    clear_depth: fn(f64);
    clear_stencil: fn(c_int);
    client_wait_sync: fn(*mut c_void, u32, u64) -> u32;
    color_mask: fn(u8, u8, u8, u8);
    compile_shader: fn(c_uint);
    compressed_tex_image_2d: fn(u32, c_int, u32, c_int, c_int, c_int, c_int, *const c_void);
    copy_tex_sub_image_2d: fn(u32, c_int, c_int, c_int, c_int, c_int, c_int, c_int);
    create_program: fn() -> c_uint;
    create_shader: fn(u32) -> c_uint;
    cull_face: fn(u32);
    delete_buffers: fn(c_int, *const c_uint);
    delete_framebuffers: fn(c_int, *const c_uint);
    delete_program: fn(c_uint);
    delete_renderbuffers: fn(c_int, *const c_uint);
    delete_shader: fn(c_uint);
    delete_sync: fn(*mut c_void);
    delete_textures: fn(c_int, *const c_uint);
    depth_func: fn(u32);
    depth_mask: fn(u8);
    depth_range: fn(f64, f64);
    disable: fn(u32);
    draw_arrays: fn(u32, c_int, c_int);
    draw_buffer: fn(u32);
    draw_buffers: fn(c_int, *const u32);
    enable: fn(u32);
    fence_sync: fn(u32, u32) -> *mut c_void;
    finish: fn();
    framebuffer_renderbuffer: fn(u32, u32, u32, c_uint);
    framebuffer_texture_2d: fn(u32, u32, u32, c_uint, c_int);
    gen_buffers: fn(c_int, *mut c_uint);
    gen_framebuffers: fn(c_int, *mut c_uint);
    gen_renderbuffers: fn(c_int, *mut c_uint);
    gen_textures: fn(c_int, *mut c_uint);
    get_compressed_tex_image: fn(u32, c_int, *mut c_void);
    get_error: fn() -> u32;
    get_program_info_log: fn(c_uint, c_int, *mut c_int, *mut c_char);
    get_programiv: fn(c_uint, u32, *mut c_int);
    get_shader_info_log: fn(c_uint, c_int, *mut c_int, *mut c_char);
    get_shaderiv: fn(c_uint, u32, *mut c_int);
    get_tex_image: fn(u32, c_int, u32, u32, *mut c_void);
    hint: fn(u32, u32);
    link_program: fn(c_uint);
    map_buffer: fn(u32, u32) -> *mut c_void;
    pixel_storei: fn(u32, c_int);
    polygon_offset: fn(f32, f32);
    read_buffer: fn(u32);
    read_pixels: fn(c_int, c_int, c_int, c_int, u32, u32, *mut c_void);
    renderbuffer_storage: fn(u32, u32, c_int, c_int);
    scissor: fn(c_int, c_int, c_int, c_int);
    shader_source: fn(c_uint, c_int, *const *const c_char, *const c_int);
    stencil_func: fn(u32, c_int, c_uint);
    stencil_mask: fn(c_uint);
    stencil_op: fn(u32, u32, u32);
    tex_image_2d: fn(u32, c_int, c_int, c_int, c_int, c_int, u32, u32, *const c_void);
    tex_image_3d: fn(u32, c_int, u32, c_int, c_int, c_int, c_int, u32, u32, *const c_void);
    tex_parameteri: fn(u32, u32, c_int);
    tex_sub_image_2d: fn(u32, c_int, c_int, c_int, c_int, c_int, u32, u32, *const c_void);
    unmap_buffer: fn(u32) -> u8;
    viewport: fn(c_int, c_int, c_int, c_int);
} optional {
    blend_func_separate: fn(u32, u32, u32, u32);
    buffer_storage: fn(u32, isize, *const c_void, u32);
    get_tex_level_parameteriv: fn(u32, c_int, u32, *mut c_int);
    map_buffer_range: fn(u32, isize, isize, u32) -> *mut c_void;
}}

/// a printf-like function of the engine
pub(crate) type Printf = unsafe extern "C" fn(*const c_char, ...);

/// `xrs_glenv_t`: what gl_backend.c gives the Rust of the engine
#[repr(C)]
pub struct GlEnv {
    pub(crate) printf: Printf,
    pub(crate) dprintf: Printf,
    /// developer and developer_extra
    pub(crate) developer: *const c_int,
    pub(crate) developer_extra: *const c_int,
    /// a zeroed record for a buffer, and giving it back
    pub(crate) alloc_buffer: unsafe extern "C" fn() -> *mut r_meshbuffer_t,
    pub(crate) free_buffer: unsafe extern "C" fn(*mut r_meshbuffer_t),
    /// walks through the records, some of which are NULL
    pub(crate) buffer_range: unsafe extern "C" fn() -> usize,
    pub(crate) buffer_at: unsafe extern "C" fn(usize) -> *mut r_meshbuffer_t,
}

macro_rules! constants {
    ($($name:ident = $value:literal;)*) => { $(pub(crate) const $name: u32 = $value;)* };
}

constants! {
    GL_ZERO = 0;
    GL_NONE = 0;
    GL_ONE = 1;
    GL_TRIANGLES = 4;
    GL_LEQUAL = 0x203;
    GL_FRONT = 0x404;
    GL_BACK = 0x405;
    GL_CULL_FACE = 0xB44;
    GL_DEPTH_TEST = 0xB71;
    GL_STENCIL_TEST = 0xB90;
    GL_BLEND = 0xBE2;
    GL_SCISSOR_TEST = 0xC11;
    GL_UNPACK_ALIGNMENT = 0xCF5;
    GL_PACK_ALIGNMENT = 0xD05;
    GL_TEXTURE_2D = 0xDE1;
    GL_FASTEST = 0x1101;
    GL_NICEST = 0x1102;
    GL_UNSIGNED_BYTE = 0x1401;
    GL_UNSIGNED_SHORT = 0x1403;
    GL_UNSIGNED_INT = 0x1405;
    GL_RGBA = 0x1908;
    GL_TEXTURE_INTERNAL_FORMAT = 0x1003;
    GL_TEXTURE_MAG_FILTER = 0x2800;
    GL_TEXTURE_MIN_FILTER = 0x2801;
    GL_TEXTURE_WRAP_S = 0x2802;
    GL_TEXTURE_WRAP_T = 0x2803;
    GL_REPEAT = 0x2901;
    GL_DEPTH_BUFFER_BIT = 0x100;
    GL_STENCIL_BUFFER_BIT = 0x400;
    GL_COLOR_BUFFER_BIT = 0x4000;
    GL_FUNC_ADD = 0x8006;
    GL_FUNC_REVERSE_SUBTRACT = 0x800B;
    GL_TEXTURE_3D = 0x806F;
    GL_TEXTURE_WRAP_R = 0x8072;
    GL_BGRA = 0x80E1;
    GL_SAMPLE_ALPHA_TO_COVERAGE = 0x809E;
    GL_CLAMP_TO_EDGE = 0x812F;
    GL_TEXTURE_MAX_LEVEL = 0x813D;
    GL_TEXTURE_COMPRESSION_HINT = 0x84EF;
    GL_TEXTURE_MAX_ANISOTROPY = 0x84FE;
    GL_TEXTURE_CUBE_MAP = 0x8513;
    GL_TEXTURE_CUBE_MAP_POSITIVE_X = 0x8515;
    GL_TEXTURE_COMPARE_MODE = 0x884C;
    GL_TEXTURE_COMPARE_FUNC = 0x884D;
    GL_COMPARE_R_TO_TEXTURE = 0x884E;
    GL_ARRAY_BUFFER = 0x8892;
    GL_ELEMENT_ARRAY_BUFFER = 0x8893;
    GL_READ_ONLY = 0x88B8;
    GL_STREAM_DRAW = 0x88E0;
    GL_STATIC_DRAW = 0x88E4;
    GL_DYNAMIC_READ = 0x88E9;
    GL_PIXEL_PACK_BUFFER = 0x88EB;
    GL_UNIFORM_BUFFER = 0x8A11;
    GL_FRAGMENT_SHADER = 0x8B30;
    GL_VERTEX_SHADER = 0x8B31;
    GL_COMPILE_STATUS = 0x8B81;
    GL_LINK_STATUS = 0x8B82;
    GL_READ_FRAMEBUFFER = 0x8CA8;
    GL_DRAW_FRAMEBUFFER = 0x8CA9;
    GL_FRAMEBUFFER_COMPLETE = 0x8CD5;
    GL_COLOR_ATTACHMENT0 = 0x8CE0;
    GL_DEPTH_ATTACHMENT = 0x8D00;
    GL_STENCIL_ATTACHMENT = 0x8D20;
    GL_FRAMEBUFFER = 0x8D40;
    GL_RENDERBUFFER = 0x8D41;
    GL_GEOMETRY_SHADER = 0x8DD9;
    GL_SYNC_GPU_COMMANDS_COMPLETE = 0x9117;
    GL_SYNC_FLUSH_COMMANDS_BIT = 1;
    GL_MAP_WRITE_BIT = 2;
    GL_MAP_PERSISTENT_BIT = 0x40;
    GL_MAP_COHERENT_BIT = 0x80;
}
