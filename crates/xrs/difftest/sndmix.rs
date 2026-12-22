// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// Reference C for tests/sndmix_diff.rs: all of snd_mix.c twice, as C_* (the original C) and as R_* (the XRS_RUST
// side, calling sndmix.rs), so whole S_MixToBuffer calls can be compared. Around it: test sounds, stubs for the
// functions the mixer calls (they log their arguments), and in place of the video capture a copy of the paint
// buffer as it is before conversion.
use crate::difftest::{compile_engine_c, function, span};
use std::path::Path;

const HARNESS: &str = r#"
#include "quakedef.h"
#include "snd_main.h"
#include "sound.h"

cvar_t snd_softclip, snd_waterfx;
speakerlayout_t snd_speakerlayout;
static snd_ringbuffer_t sndtest_ring;
snd_ringbuffer_t *snd_renderbuffer = &sndtest_ring;
qbool snd_usethreadedmixing;
unsigned int total_channels;
channel_t channels[MAX_CHANNELS];

// only the two fields the mixer reads (the name cl is taken in the tests)
static struct { double realframetime; qbool view_underwater; } sndtest_cl;
#define cl sndtest_cl

static int sndtest_log[1 << 16];
static size_t sndtest_logn;
static void sndtest_put(int v) { if (sndtest_logn < 1 << 16) sndtest_log[sndtest_logn++] = v; }
size_t sndtest_log_take(int *out) { size_t n = sndtest_logn; memcpy(out, sndtest_log, n * sizeof(int)); sndtest_logn = 0; return n; }

static float sndtest_paint[1 << 17];
static size_t sndtest_paintn;
static void S_CaptureAVISound(const portable_sampleframe_t *f, size_t n)
{
	if (sndtest_paintn + n * 8 <= 1 << 17) { memcpy(sndtest_paint + sndtest_paintn, f, n * sizeof(*f)); sndtest_paintn += n * 8; }
}
size_t sndtest_paint_take(float *out) { size_t n = sndtest_paintn; memcpy(out, sndtest_paint, n * sizeof(float)); sndtest_paintn = 0; return n; }

qbool S_LoadSound(struct sfx_s *sfx, qbool complain) { return !(sfx->flags & SFXFLAG_FILEMISSING); }
void S_StopChannel(unsigned int i, qbool lockmutex, qbool freesfx) { sndtest_put(-1); sndtest_put(i); sndtest_put(lockmutex * 2 + freesfx); channels[i].sfx = NULL; }
static void sndtest_fetch(channel_t *ch, struct sfx_s *sfx, int first, int n, float *out)
{
	sndtest_put(ch - channels); sndtest_put(first); sndtest_put(n);
	memcpy(out, (const float *)sfx->fetcher_data + first * sfx->format.channels, n * sfx->format.channels * sizeof(float));
}
static const snd_fetcher_t sndtest_fetcher = {sndtest_fetch, NULL, NULL};

static sfx_t sndtest_sfx[16];
void sndtest_set_sfx(int i, unsigned int speed, int nch, unsigned int flags, unsigned int loopstart, unsigned int length, float *data)
{
	sfx_t *s = &sndtest_sfx[i];
	s->format.speed = speed; s->format.channels = nch; s->format.width = 2; s->flags = flags; s->loopstart = loopstart; s->total_length = length;
	s->fetcher = &sndtest_fetcher; s->fetcher_data = data;
}
void sndtest_set_channel(int i, int sfx, unsigned int flags, int prologic, float mixspeed, const float *vol, double position)
{
	channel_t *c = &channels[i];
	memset(c, 0, sizeof(*c));
	c->sfx = sfx < 0 ? NULL : &sndtest_sfx[sfx]; c->flags = flags; c->prologic_invert = prologic; c->mixspeed = mixspeed; c->position = position;
	memcpy(c->volume, vol, sizeof(c->volume));
}
void sndtest_set_output(unsigned int speed, int width, int nch, int speakers, int softclip, int nchannels)
{
	sndtest_ring.format.speed = speed; sndtest_ring.format.width = width; sndtest_ring.format.channels = nch;
	snd_speakerlayout.channels = speakers; snd_softclip.integer = softclip; total_channels = nchannels;
}
void sndtest_set_water(int under, float fx, double frametime) { sndtest_cl.view_underwater = under; snd_waterfx.value = fx; sndtest_cl.realframetime = frametime; }
size_t sndtest_channels(unsigned char *out) { memcpy(out, channels, total_channels * sizeof(channel_t)); return total_channels * sizeof(channel_t); }
void sndtest_channels_restore(const unsigned char *in) { memcpy(channels, in, total_channels * sizeof(channel_t)); }
"#;

pub fn build(engine: &Path, out: &Path) {
    for f in ["snd_mix.c", "snd_main.h", "sound.h"] {
        println!("cargo:rerun-if-changed={}", engine.join(f).display());
    }
    let src = std::fs::read_to_string(engine.join("snd_mix.c")).unwrap();
    let start = src.find("#ifdef XRS_RUST\n// xonotic-rs: the loops").expect("XRS_RUST block of snd_mix.c");
    let mut c = String::from(HARNESS);
    for (v, rust) in [("C", 0), ("R", 1)] {
        // the limiter's level is a static inside the function: moved out so the test can read it
        let clip = if rust == 1 { function(&src, "static void S_SoftClipPaintBuffer(") } else { function(&span(&src, "#else\nstatic void S_SoftClipPaintBuffer(", "#undef SOFTCLIP\n\t}\n}\n"), "static void S_SoftClipPaintBuffer(") };
        let clip_out = clip.replace("static float maxvol = 0;", "").replace("maxvol", &format!("{v}_softclip_maxvol"));
        assert!(clip.contains("static float maxvol = 0;"));
        let body = src[start..].replace(&clip, &clip_out).replace("#ifdef XRS_RUST", &format!("#if {rust}")).replace("#ifndef XRS_RUST", &format!("#if !{rust}"));
        let names = ["paintbuffer", "underwater", "S_SoftClipPaintBuffer", "S_ConvertPaintBuffer", "S_SetUnderwaterIntensity", "S_UnderwaterFilter", "S_MixToBuffer"];
        for n in names {
            c += &format!("#define {n} {v}_{n}\n");
        }
        c += &format!("static portable_sampleframe_t paintbuffer[PAINTBUFFER_SIZE];\nstatic float {v}_softclip_maxvol;\n");
        c += &body;
        c += &format!(
            "void {v}_sndtest_state(float *s) {{ s[0] = {v}_softclip_maxvol; s[1] = underwater.intensity; s[2] = underwater.alpha; memcpy(s + 3, underwater.accum, 32); }}\n\
             void {v}_sndtest_set_state(const float *s) {{ {v}_softclip_maxvol = s[0]; underwater.intensity = s[1]; underwater.alpha = s[2]; memcpy(underwater.accum, s + 3, 32); }}\n\
             void {v}_sndtest_softclip(portable_sampleframe_t *p, int n, int w, int ch) {{ S_SoftClipPaintBuffer(p, n, w, ch); }}\n\
             void {v}_sndtest_convert(portable_sampleframe_t *p, void *o, int n, int w, int ch) {{ S_ConvertPaintBuffer(p, o, n, w, ch); }}\n\
             void {v}_sndtest_filter(int n) {{ S_UnderwaterFilter(n); }}\n"
        );
        for n in names {
            c += &format!("#undef {n}\n");
        }
    }
    compile_engine_c(engine, out, "xrs_c_sndmix", &c);
}
