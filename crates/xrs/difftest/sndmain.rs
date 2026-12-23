// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/sndmain_diff.rs: all of snd_main.c, snd_mem.c, snd_wav.c and snd_ogg.c, compiled twice with
// sndmain_harness.c around them, as two libraries: the original C (exported names get C_), and with XRS_RUST defined
// (R_), which is the thin C around sndmain/*.rs. So the test covers that C too.
use crate::difftest::{compile_engine_c, function};
use std::path::Path;

/// what the four files define for the rest of the engine
const EXPORTS: [&str; 76] = [
    "S_Init", "S_Terminate", "S_Startup", "S_Shutdown", "S_UnloadAllSounds_f", "S_Update", "S_PrecacheSound", "S_SoundLength", "S_ClearUsed", "S_PurgeUnused", "S_IsSoundPrecached", "S_FindName", "S_FreeSfx",
    "S_StartSound", "S_StartSound_StartPosition_Flags", "S_LocalSoundEx", "S_LocalSound", "S_StaticSound", "S_StopSound", "S_StopAllSounds", "S_StopAllSounds_f", "S_PauseGameSounds", "S_StopChannel", "S_SetChannelFlag",
    "S_SetChannelVolume", "S_SetChannelSpeed", "S_GetChannelPosition", "S_GetEntChannelPosition", "S_GetSoundRate", "S_GetSoundChannels", "S_GetSoundWidth", "S_LoadSound", "Snd_CreateRingBuffer", "S_LoadWavFile", "wav_fetcher",
    "OGG_OpenLibrary", "OGG_CloseLibrary", "OGG_LoadVorbisFile", "channels", "total_channels", "snd_renderbuffer", "snd_threaded", "snd_usethreadedmixing", "listener_origin", "listener_basematrix", "listener_matrix", "snd_mempool",
    "simsound", "snd_blocked", "spatialmethod", "snd_speakerlayout", "changevolume_sfx", "bgmvolume", "volume", "mastervolume", "snd_initialized", "snd_streaming", "snd_streaming_length", "snd_waterfx", "snd_channellayout",
    "snd_bufferlength", "snd_softclip", "snd_staticvolume", "snd_soundradius", "snd_attenuation_exponent", "snd_attenuation_decibel", "snd_maxchannelvolume", "snd_mutewhenidle", "snd_swapstereo", "_snd_mixahead",
    "snd_spatialization_min_radius", "snd_spatialization_max_radius", "snd_spatialization_min", "snd_spatialization_max", "snd_spatialization_power", "snd_spatialization_control",
];

pub fn build(engine: &Path, out: &Path) {
    let read = |f: &str| {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
        std::fs::read_to_string(engine.join(f)).unwrap()
    };
    println!("cargo:rerun-if-changed=difftest/sndmain_harness.c");
    let harness = std::fs::read_to_string("difftest/sndmain_harness.c").unwrap();
    let (before, after) = harness.split_once("// ---- after ----\n").unwrap();
    let mut sources = String::new();
    for f in ["snd_mem.c", "snd_wav.c", "snd_ogg.c", "snd_main.c"] {
        // the harness includes the headers
        sources.extend(read(f).split_inclusive('\n').filter(|l| !l.starts_with("#include")));
        sources += "\n";
    }
    let _ = (read("snd_main.h"), read("sound.h"));
    let matrix = read("matrixlib.c");
    let mut names: Vec<String> = EXPORTS.iter().map(|n| n.to_string()).collect();
    names.extend(["snd_spatialization_prologic", "snd_spatialization_prologic_frontangle", "snd_spatialization_occlusion"].map(String::from));
    for kind in ["ent", "world", "player", "csqc", ""] {
        names.extend((0..8).map(|i| format!("snd_{kind}channel{i}volume")));
    }
    let mut helpers = String::new();
    for f in ["Invert_Simple", "Concat", "CreateFromQuakeEntity", "OriginFromMatrix", "Transform"] {
        names.push(format!("Matrix4x4_{f}"));
        let sig = [format!("void Matrix4x4_{f} (const matrix4x4_t *in, const float v[3]"), format!("void Matrix4x4_{f} (matrix4x4_t"), format!("void Matrix4x4_{f} (const"), format!("void Matrix4x4_{f}(")];
        helpers += &function(&matrix, sig.iter().find(|s| matrix.contains(*s)).unwrap());
    }
    let msg = read("com_msg.c");
    for (f, sig) in [("BuffLittleLong", "int BuffLittleLong ("), ("BuffLittleShort", "short BuffLittleShort (")] {
        names.push(f.to_string());
        helpers += &function(&msg, sig);
    }
    for side in ["C", "R"] {
        let mut c = format!("#define SIDE {side}\n");
        if side == "R" {
            c += "#define XRS_RUST\n";
        }
        // before the headers, which then declare the new names
        for n in &names {
            c += &format!("#define {n} {side}_{n}\n");
        }
        c += before;
        c += &helpers;
        c += &sources;
        c += after;
        compile_engine_c(engine, out, &format!("xrs_{}_sndmain", side.to_lowercase()), &c);
    }
}
