// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
// The driver of tests/clvm2_diff.rs (see clvm2.rs): state for both sides, random parameters for each builtin, and the
// comparison.

enum { EDICTS = 40, FIELDS = sizeof(((prvm_prog_t *)0)->fieldoffsets) / 4, GLOBALS = sizeof(((prvm_prog_t *)0)->globaloffsets) / 4, NF = 3 * FIELDS + 8, NG = 128 + 3 * GLOBALS, TEMP = 1 << 21, STATICS = 6, STYLES = 64, BUILTINS = sizeof(clvm2_names) / sizeof(*clvm2_names) };

static float clvm2_fields[2][EDICTS * NF], clvm2_globals[2][NG]; static prvm_edict_t clvm2_edicts[2][EDICTS]; static struct edict_engineprivate_s clvm2_priv[2][EDICTS];
static mfunction_t clvm2_functions[2][8]; static unsigned char clvm2_tempdata[2][TEMP], clvm2_data[2][70000]; static entity_t clvm2_statics[2][STATICS]; static lightstyle_t clvm2_styles[2][STYLES];
static scoreboard_t clvm2_scores[8]; static model_t clvm2_world;
static char clvm2_failure[4000];

// ---- strings ----
static const char *clvm2_words[] = {
	"", "models/1", "models/2", "models/3", "models/5", "models/6", "models/7", "models/8", "models/10", "models/nosuch", "models/1x", "*3", "gfx/a", "gfx/hud/luma/health", "gfx/b", " gfx/c", "\tx", "default", "user1", "Font2",
	"name", "FRAGS", "ping", "pl", "movementloss", "entertime", "colors", "topcolor", "bottomcolor", "viewentity", "nokey", "^1some ^xf80text", "8", "12 0 16.5 crap 2000 32", "1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18", "10  0.0005 1001",
	"gfx/font", "a:1,b", "a,b:2,c,d:3,e", "x:7", ",,", ",a:3,", "a:", "a,b:x:4", "abcdefghijklm", "zzazz", NULL, NULL, NULL,
};
enum { WORDS = sizeof(clvm2_words) / sizeof(*clvm2_words) };
static char clvm2_const[1 << 16]; static int clvm2_ofs[WORDS + 6];
static void words(void)
{
	int i, k = 0, n;
	for (i = 0;i < WORDS + 6;i++)
	{
		char *p = clvm2_const + k; clvm2_ofs[i] = k;
		if (i < WORDS && clvm2_words[i]) k += sprintf(p, "%s", clvm2_words[i]) + 1;
		else if (i < WORDS) { n = i == WORDS - 1 ? 127 : i == WORDS - 2 ? 128 : 300; memset(p, 'a' + i % 26, n); p[n] = 0; k += n + 1; } // as long as a name may be, and longer
		else { static const char *of[6] = {"%*sx:3,b", "%*sx,b:4", "%*s,y", "b:5,%*sx:6,%*sx", "a,b,c,%*s", "%*sx"}; k += sprintf(p, of[i - WORDS], i & 1 ? 126 : 127, "q", 200, "r") + 1; }
	}
	if (k > (int)sizeof(clvm2_const)) abort();
	clvm2_progs[0][0].stringssize = k;
}
static int string(prvm_prog_t *prog)
{
	char b[40]; int i, n = below(sizeof(b));
	if (below(5)) return clvm2_ofs[below(WORDS + 6)];
	for (i = 0;i < n;i++) b[i] = "abc:,^0 12.x/"[below(13)]; b[n] = 0;
	return PRVM_SetTempString(prog, b, n);
}
static int word(int from, int to) { return clvm2_ofs[from + below(to - from)]; }

#define FLD(ed, name) (clvm2_fields[SIDE][(ed) * NF + prog->fieldoffsets.name])
#define FLI(ed, name) (*(int *)&FLD(ed, name))
#define GLB(name) (clvm2_globals[SIDE][prog->globaloffsets.name])
#define GLI(name) (*(int *)&GLB(name))

static void spawned(prvm_prog_t *prog, int i)
{
	int k, *f = (int *)clvm2_fields[SIDE] + i * NF; static const int flags[] = {512, 1, 2, 3, 1024 | 512, 0, 513, 1024};
	for (k = 0;k < NF;k++) f[k] = 0;
	prog->edicts[i].free = false; prog->edicts[i].priv.required->mark = below(3) ? 0 : PRVM_EDICT_MARK_WAIT_FOR_SETORIGIN;
	for (k = 0;k < 3;k++)
	{
		FLD(i, origin + k) = below(12) ? tame() : rf(); FLD(i, angles + k) = below(3) ? tame() : 0; FLD(i, mins + k) = -(float)below(60); FLD(i, maxs + k) = below(60); FLD(i, velocity + k) = below(12) ? tame() : rf(); FLD(i, view_ofs + k) = tame();
		FLD(i, colormod + k) = below(3) ? 0 : unit(); FLD(i, glowmod + k) = below(3) ? 0 : unit();
	}
	FLD(i, modelindex) = below(14) - 3; FLD(i, scale) = below(3) ? 0 : below(3) ? unit() * 3 : rf(); FLD(i, alpha) = below(2) ? 0 : unit() * 2; FLD(i, skin) = below(4) - 1; FLD(i, frame) = below(9);
	FLD(i, renderflags) = below(3) ? 0 : (float)(rnd() & 0x3fff); FLD(i, effects) = below(3) ? 0 : below(3) ? (float)(1 << below(20)) : (float)(rnd() & 0xffffff); FLD(i, gravity) = below(3) ? 0 : unit(); FLD(i, flags) = flags[below(8)]; FLI(i, enemy) = below(3) ? 0 : below(60) ? below(EDICTS) : 5000;
	FLD(i, pmove_flags) = below(16);
}

static prvm_builtin_t builtin(int i) { return SIDE ? clvm2_R_table[i] : clvm2_C_table[i]; }
static int find_builtin(const char *name) { int i; for (i = 0;i < BUILTINS;i++) if (!strcmp(clvm2_names[i], name)) return i; fprintf(stderr, "no builtin %s\n", name); abort(); }

// the world: visible or not by where it is
static unsigned char clvm2_pvsdata[1];
static unsigned char *clvm2_getpvs(model_t *m, const vec3_t p) { clvm2_call("pvs", "iv", (int)(m - &clvm2_world), p); return clvm2_quiet || below(4) ? clvm2_pvsdata : NULL; }
static int clvm2_touching(model_t *m, const unsigned char *pvs, const vec3_t mins, const vec3_t maxs) { clvm2_call("touching", "ivv", (int)(pvs - clvm2_pvsdata), mins, maxs); return below(2); }

static void message(int size)
{
	int i; unsigned char *d = clvm2_data[SIDE];
	for (i = 0;i < size;i++) d[i] = below(9) ? (unsigned char)rnd() : 0;
	cl_message.data = d; cl_message.maxsize = sizeof(clvm2_data[0]); cl_message.cursize = size; cl_message.readcount = below(20) ? 0 : below(size + 9); cl_message.badread = below(20) == 0;
}


static void setup(int side, unsigned long long seed)
{
	prvm_prog_t *prog; int i, k, *o;
	clvm2_side = side; clvm2_rng[side] = seed * 0x9E3779B97F4A7C15ull + 88172645463325252ull; clvm2_clock[side] = 0; clvm2_log[side].len = 0;
	memset(&cl, 0, sizeof(cl)); memset(&cls, 0, sizeof(cls)); memset(&r_refdef, 0, sizeof(r_refdef)); memset(&cl_message, 0, sizeof(cl_message));
	memset(clvm2_progs[side], 0, sizeof(clvm2_progs[side])); words(); k = clvm2_progs[0][0].stringssize; prog = CLVM_prog;
	memset(clvm2_functions[side], 0, sizeof(clvm2_functions[side])); memset(clvm2_statics[side], 0x33, sizeof(clvm2_statics[side])); memset(clvm2_styles[side], 0, sizeof(clvm2_styles[side])); memset(clvm2_priv[side], 0, sizeof(clvm2_priv[side])); memset(clvm2_edicts[side], 0, sizeof(clvm2_edicts[side])); memset(clvm2_fontlist[side], 0, sizeof(clvm2_fontlist[side])); memset(clvm2_particle + side, 0, sizeof(clvm2_particle[0]));
	prog->strings = clvm2_const; prog->stringssize = k; prog->tempstringsbuf.data = clvm2_tempdata[side]; prog->tempstringsbuf.maxsize = TEMP;
	o = (int *)&prog->fieldoffsets; for (i = 0;i < FIELDS;i++) o[i] = 4 + 3 * i;
	o = (int *)&prog->globaloffsets; for (i = 0;i < GLOBALS;i++) o[i] = 128 + 3 * i;
	prog->loaded = true; prog->name = "client"; prog->globals.fp = clvm2_globals[side]; prog->edicts = clvm2_edicts[side]; prog->edictsfields.fp = clvm2_fields[side]; prog->entityfields = NF; prog->num_edicts = prog->max_edicts = EDICTS;
	prog->functions = clvm2_functions[side]; prog->funcoffsets.CSQC_UpdateView = 5; prog->xfunction = clvm2_functions[side] + 2; prog->error_cmd = clvm2_error;
	for (i = 0;i < EDICTS;i++) { prog->edicts[i].fields.fp = clvm2_fields[side] + i * NF; prog->edicts[i].priv.required = (prvm_edict_private_t *)(clvm2_priv[side] + i); spawned(prog, i); }
	for (i = 0;i < NG;i++) clvm2_globals[side][i] = below(4) ? unit() : rf();
	for (i = 0;i < 12;i++)
	{
		model_t *m = clvm2_models + i; memset(m, 0, sizeof(*m)); snprintf(m->name, sizeof(m->name), i == 11 ? "*3" : "models/%i", i); m->loaded = i != 6;
		for (k = 0;k < 3;k++) { m->normalmins[k] = -(m->normalmaxs[k] = 10 + i + k); }
	}
	for (i = 1;i < 9;i++) cl.model_precache[i] = i == 4 ? NULL : clvm2_models + i; for (i = 0;i < 2;i++) cl.csqc_model_precache[i] = clvm2_models + 8 + i;
	if (!(seed % 7)) for (i = 2;i < MAX_MODELS;i++) cl.csqc_model_precache[i] = clvm2_models + 10; // no room for more
	if (!(seed % 5)) cl.model_precache[MAX_MODELS - 1] = clvm2_models + 9;
	strcpy(cl.model_name[1], "maps/x.bsp");
	memset(&clvm2_world, 0, sizeof(clvm2_world)); clvm2_world.brush.isq3bsp = seed % 3 == 0; clvm2_world.brush.isq2bsp = seed % 3 == 1; clvm2_world.brush.GetPVS = seed % 8 == 1 ? NULL : clvm2_getpvs; clvm2_world.brush.BoxTouchingPVS = seed % 8 == 2 ? NULL : clvm2_touching;
	cl.worldmodel = seed % 11 ? &clvm2_world : NULL;
	cl.static_entities = clvm2_statics[side]; cl.max_static_entities = STATICS; cl.lightstyle = clvm2_styles[side]; cl.max_lightstyle = STYLES;
	cl.maxclients = 8; cl.scores = seed % 13 ? clvm2_scores : NULL; cl.movevars_gravity = 800; cl.time = 5 + below(200) + 0.1;
	for (i = 0;i < 8;i++)
	{
		scoreboard_t *s = clvm2_scores + i; memset(s, 0, sizeof(*s)); memset(s->name, 'n', i == 3 ? 128 : i == 4 ? 127 : i * 3); s->colors = 13 * i * i; s->frags = i == 5 ? INT_MIN : 100 - i * 40; s->qw_ping = i * 1000003; s->qw_packetloss = i; s->qw_movementloss = -i; s->qw_entertime = i == 6 ? 1e30f : i * 1.7f;
	}
	for (i = 0;i < MAX_CL_STATS;i++) cl.stats[i] = below(3) ? (int)(rnd() * 5u) : 0x41424344; if (seed & 1) cl.stats[40] = 0x41420044;
	cl.sfx_wizhit = (sfx_t *)16; cl.sfx_knighthit = (sfx_t *)17; cl.sfx_tink1 = (sfx_t *)18; cl.sfx_ric1 = (sfx_t *)19; cl.sfx_ric2 = (sfx_t *)20; cl.sfx_ric3 = (sfx_t *)21; cl.sfx_r_exp3 = (sfx_t *)22; cl.model_bolt = clvm2_models + 1; cl.model_bolt2 = clvm2_models + 2; cl.model_bolt3 = clvm2_models + 3; cl.model_beam = clvm2_models + 4;
	for (i = 0;i < 3;i++) { cl.viewangles[i] = tame(); cl.csqc_vieworigin[i] = tame(); cl.csqc_viewangles[i] = tame(); cl.csqc_vieworiginfromengine[i] = tame(); cl.csqc_viewanglesfromengine[i] = tame(); }
	for (i = 0;i < 12;i++) cl.csqc_viewmodelmatrixfromengine.m[0][i] = unit(); cl.csqc_viewmodelmatrixfromengine.m[3][3] = 1;
	dp_fonts.f = clvm2_fontlist[side]; dp_fonts.maxsize = 4; for (i = 0;i < 4;i++) strcpy(dp_fonts.f[i].title, i == 0 ? "default" : i == 1 ? "user1" : "Font2");
	for (i = 0;i < (int)(sizeof(r_refdef.view) / 4);i++) { ((float *)&r_refdef.view)[i] = unit(); ((float *)(clvm2_original + side))[i] = unit(); ((float *)(clvm2_main + side))[i] = 0; }
	// (qbools are 0 or 1)
	r_refdef.view.isoverlay = r_refdef.view.ismain = clvm2_original[side].ismain = clvm2_original[side].isoverlay = true; r_refdef.view.clear = r_refdef.view.showdebug = r_refdef.view.useclipplane = r_refdef.view.usecustompvs = clvm2_original[side].clear = clvm2_original[side].showdebug = clvm2_original[side].useclipplane = clvm2_original[side].usecustompvs = false;
	r_refdef.view.width = 640; r_refdef.view.height = 480; r_refdef.scene.lightmapintensity = 1.5f; r_refdef.scene.ambientintensity = 0.25f; r_refdef.fog_density = 0.5f;
	clvm2_vid.mode.width = 1920; clvm2_vid.mode.height = 1080; for (i = 0;i < 768;i++) clvm2_palette[i / 3][i % 3] = (unsigned char)(i * 7);
	vid_conwidth.value = vid_conwidth.integer = 1066; vid_conheight.value = vid_conheight.integer = 600;
	memset(clvm2_readbuf[side], 0, MAX_INPUTLINE);
	if (seed % 4) { prog->argc = 1; prog->globals.fp[OFS_PARM0] = below(12); builtin(find_builtin("VM_CL_InitParticleSpawner"))(prog); } // else what the last had
}

/// a few things change between calls
static void change(prvm_prog_t *prog)
{
	int i;
	#define CVAR(c, n) { c.integer = below(n); c.value = c.integer; }
	if (!below(3))
	{
		CVAR(csqc_lowres, 2) CVAR(r_drawworld, 2) CVAR(v_flipped, 2) CVAR(r_fullbright, 2) CVAR(sv_gameplayfix_swiminbmodels, 2) CVAR(cl_sound_ric_gunshot, 4) CVAR(cl_readpicture_force, 2) CVAR(sv_stepheight, 40)
		v_yshearing.value = below(3) ? 0 : below(90) - 5; cl_viewmodel_scale.value = below(4) ? 1 : rf(); collision_extendtracelinelength.value = unit(); collision_extendtraceboxlength.value = unit(); collision_extendmovelength.value = unit();
		vid_conwidth.value = 1066 + (below(3) ? 0 : 0.5f); vid_conwidth.integer = 1066; clvm2_consoleactive = !below(5); clvm2_key_dest = below(5) ? key_game : key_menu; clvm2_mouse_x = below(1920); clvm2_mouse_y = tame(); clvm2_windowmouse_x = tame(); clvm2_windowmouse_y = below(1080); cl.csqc_wantsmousemove = below(2);
	}
	if (!below(3)) spawned(prog, below(EDICTS)); if (!below(4)) { i = 1 + below(EDICTS - 1); prog->edicts[i].free = below(3) == 0; }
	if (!below(3)) for (i = 0;i < 9;i++) clvm2_globals[SIDE][prog->globaloffsets.v_forward + i] = below(5) ? unit() : rf();
	for (i = below(5);i < 5;i++) clvm2_globals[SIDE][128 + below(NG - 128)] = below(3) ? below(70) - 9 : rf();
	if (!below(2)) for (i = 0;i < 3;i++) GLB(drawfontscale + i) = i == 2 || below(6) == 0 ? 0 : below(3) ? 0.8f + below(9) * 0.05f : rf(); GLB(drawfont) = below(6) ? below(4) : below(9) - 3;
	GLI(self) = below(9) ? below(EDICTS) : below(3) ? 0 : 777; GLB(sound_starttime) = below(3) ? 0 : 4;
	if (!below(6)) cl.time += below(3) * 0.35;
	if (below(60)) { if (r_refdef.scene.numlights > 60 && r_refdef.scene.numlights < MAX_DLIGHTS) r_refdef.scene.numlights = 0; } else r_refdef.scene.numlights = MAX_DLIGHTS - 1 + below(2);
	if (prog->tempstringsbuf.cursize > TEMP / 2) prog->tempstringsbuf.cursize = 0;
	if (cl.num_static_entities == STATICS && !below(4)) cl.num_static_entities = 0;
	message(below(12) ? below(80) : below(8) == 0 ? 17000 + below(500) : below(8));
	if (!below(4)) { cl_message.data[0] = below(2) ? 'g' : 0; cl_message.data[1] = 0; i = below(20); cl_message.data[2] = i; cl_message.data[3] = 0; } // a picture with a size that fits
}

/// Parameters: e edict, v vector, 2 position without z mostly, z size without z mostly, c small vector, f any float, u 0 to 1, a -0.5 to 4.5, s any string, P picture or file, M model name, m model index, i small number, S stat, b bits, w view property, t theme, C channel, D draw flag, F file list, N font sizes, K key, 1 character
static const struct { const char *name, *parms; int min, max, often; } clvm2_calls[] = {
	{"VM_precache_pic", "Pi", 1, 2, 2}, {"VM_getimagesize", "P", 1, 1, 2}, {"VM_drawcharacter", "21zcuD", 6, 6, 3}, {"VM_drawstring", "2szcuD", 5, 6, 5}, {"VM_drawcolorcodedstring", "2sz*DD", 5, 6, 5}, {"VM_stringwidth", "siz", 2, 3, 4}, {"VM_findfont", "s", 1, 1, 1},
	{"VM_loadfont", "sFNiff", 3, 6, 5}, {"VM_drawpic", "2PzcuD", 5, 6, 5}, {"VM_drawrotpic", "2Pz2fcuD", 8, 8, 3}, {"VM_drawsubpic", "2zPcccuD", 8, 8, 4}, {"VM_drawfill", "2zcuD", 5, 5, 3}, {"VM_drawsetcliparea", "ffff", 4, 4, 2},
	{"VM_CL_R_ClearScene", "", 0, 0, 2}, {"VM_CL_R_SetView", "wvv", 1, 3, 14}, {"VM_CL_R_AddDynamicLight", "vfcisi", 3, 8, 4}, {"VM_CL_R_RenderScene", "", 0, 0, 2}, {"VM_CL_unproject", "v", 1, 1, 2}, {"VM_CL_project", "v", 1, 1, 3}, {"VM_CL_getmousepos", "", 0, 0, 1},
	{"VM_CL_V_CalcRefdef", "ei", 2, 2, 2}, {"VM_CL_setlistener", "vccc", 4, 4, 1},
	{"VM_CL_makevectors", "v", 1, 1, 2}, {"VM_CL_setorigin", "ev", 2, 2, 2}, {"VM_CL_setmodel", "eM", 2, 2, 5}, {"VM_CL_setsize", "ecc", 3, 3, 2}, {"VM_CL_setmodelindex", "em", 2, 2, 2}, {"VM_CL_modelnameforindex", "m", 1, 1, 2}, {"VM_CL_precache_model", "M", 1, 1, 3}, {"VM_CL_makestatic", "e", 1, 1, 4},
	{"VM_CL_copyentity", "ee", 2, 2, 2}, {"VM_CL_runplayerphysics", "e", 0, 1, 3},
	{"VM_CL_traceline", "vvie", 4, 4, 4}, {"VM_CL_tracebox", "vccvie", 6, 8, 3}, {"VM_CL_tracetoss", "ee", 2, 2, 2}, {"VM_CL_droptofloor", "", 0, 2, 3}, {"VM_CL_checkbottom", "e", 1, 1, 4}, {"VM_CL_walkmove", "fui", 2, 3, 8}, {"VM_CL_pointcontents", "v", 1, 1, 1}, {"VM_CL_checkpvs", "ve", 2, 2, 2}, {"VM_CL_getlight", "vi", 1, 3, 2}, {"VM_CL_lightstyle", "bs", 2, 2, 2},
	{"VM_CL_getstatf", "S", 1, 1, 1}, {"VM_CL_getstati", "Sbb", 1, 3, 3}, {"VM_CL_getstats", "S", 1, 1, 3}, {"VM_CL_getplayerkey", "iK", 2, 2, 6},
	{"VM_CL_ReadByte", "", 0, 0, 1}, {"VM_CL_ReadChar", "", 0, 0, 1}, {"VM_CL_ReadShort", "", 0, 0, 1}, {"VM_CL_ReadLong", "", 0, 0, 1}, {"VM_CL_ReadCoord", "", 0, 0, 2}, {"VM_CL_ReadAngle", "", 0, 0, 2}, {"VM_CL_ReadString", "", 0, 0, 3}, {"VM_CL_ReadFloat", "", 0, 0, 1}, {"VM_CL_ReadPicture", "", 0, 0, 5},
	{"VM_CL_sound", "eCsuafi", 5, 7, 4}, {"VM_CL_pointsound", "vsua", 4, 4, 2}, {"VM_CL_trailparticles", "eivvi", 4, 5, 2}, {"VM_CL_pointparticles", "ivvfi", 4, 5, 2}, {"VM_CL_boxparticles", "ievvvvfb", 7, 8, 3},
	{"VM_CL_te_blood", "vvf", 3, 3, 1}, {"VM_CL_te_bloodshower", "vvff", 4, 4, 1}, {"VM_CL_te_explosionrgb", "vc", 2, 2, 1}, {"VM_CL_te_spark", "vvf", 3, 3, 1}, {"VM_CL_te_gunshotquad", "v", 1, 1, 3}, {"VM_CL_te_spikequad", "v", 1, 1, 2}, {"VM_CL_te_superspikequad", "v", 1, 1, 2}, {"VM_CL_te_explosionquad", "v", 1, 1, 1},
	{"VM_CL_te_smallflash", "v", 1, 1, 1}, {"VM_CL_te_customflash", "vffc", 4, 4, 1}, {"VM_CL_te_gunshot", "v", 1, 1, 3}, {"VM_CL_te_spike", "v", 1, 1, 2}, {"VM_CL_te_superspike", "v", 1, 1, 2}, {"VM_CL_te_explosion", "v", 1, 1, 1}, {"VM_CL_te_tarexplosion", "v", 1, 1, 1}, {"VM_CL_te_wizspike", "v", 1, 1, 1},
	{"VM_CL_te_knightspike", "v", 1, 1, 1}, {"VM_CL_te_lavasplash", "v", 1, 1, 1}, {"VM_CL_te_teleport", "v", 1, 1, 1}, {"VM_CL_te_explosion2", "vbi", 3, 3, 2}, {"VM_CL_te_lightning1", "evv", 3, 3, 1}, {"VM_CL_te_lightning2", "evv", 3, 3, 1}, {"VM_CL_te_lightning3", "evv", 3, 3, 1}, {"VM_CL_te_beam", "evv", 3, 3, 1},
	{"VM_CL_te_plasmaburn", "v", 1, 1, 1}, {"VM_CL_te_flamejet", "vvf", 3, 3, 1},
	{"VM_CL_InitParticleSpawner", "i", 0, 1, 1}, {"VM_CL_ResetParticle", "", 0, 0, 2}, {"VM_CL_ParticleTheme", "t", 1, 1, 3}, {"VM_CL_ParticleThemeSave", "t", 0, 1, 5}, {"VM_CL_ParticleThemeFree", "t", 1, 1, 3}, {"VM_CL_SpawnParticle", "vvt", 2, 3, 5}, {"VM_CL_SpawnParticleDelayed", "vvfft", 4, 5, 4},
};
enum { CALLS = sizeof(clvm2_calls) / sizeof(*clvm2_calls) };

static void parameters(prvm_prog_t *prog, int n)
{
	int i, k; const char *p = clvm2_calls[n].parms;
	for (i = OFS_RETURN;i < 28;i++) prog->globals.fp[i] = rf();
	prog->argc = clvm2_calls[n].min + below(clvm2_calls[n].max - clvm2_calls[n].min + 1);
	if (!below(100)) prog->argc = below(9);
	for (i = 0;p[i];i++)
	{
		float *f = prog->globals.fp + OFS_PARM0 + 3 * i; int *d = (int *)f; char t = p[i];
		if (t == '*') t = prog->argc == 6 ? 'c' : 'u';
		switch (t)
		{
		case 'e': *d = below(40) ? below(EDICTS) : below(3000) - 1500; break;
		case 'v': for (k = 0;k < 3;k++) f[k] = below(3) ? tame() : rf(); break;
		case '2': for (k = 0;k < 3;k++) f[k] = k == 2 && below(6) ? 0 : tame(); break;
		case 'z': for (k = 0;k < 3;k++) f[k] = k == 2 && below(6) ? 0 : below(20) ? 8 + below(9) * 0.5f : rf(); break;
		case 'c': for (k = 0;k < 3;k++) f[k] = below(30) ? unit() : rf(); if (below(4)) { float a = f[0]; int q = !strcmp(clvm2_calls[n].name, "VM_CL_setsize") || !strcmp(clvm2_calls[n].name, "VM_CL_tracebox"); if (q) for (k = 0;k < 3;k++) f[k] = i == 1 ? -a * a : a * a; } break;
		case 'f': f[0] = below(3) ? unit() * 90 : rf(); break;
		case 'u': f[0] = below(12) ? below(1000) * 0.001f : rf(); break;
		case 'a': f[0] = below(12) ? below(9) * 0.5f : rf(); break;
		case 's': *d = string(prog); break;
		case 'P': *d = below(4) ? word(12, 17) : string(prog); break;
		case 'F': *d = below(3) ? word(36, WORDS + 6) : string(prog); break;
		case 'N': *d = below(3) ? word(32, 36) : string(prog); break;
		case 'K': *d = below(12) ? word(20, 31) : string(prog); break;
		case 'M': *d = below(12) ? word(1, 12) : string(prog); break;
		case 'm': f[0] = below(12) ? below(16) - 4 + (below(8) ? 0 : 0.4f) : rf(); break;
		case 'i': f[0] = below(12) ? below(20) - 9 : rf(); break;
		case '1': f[0] = below(12) ? 32 + below(400) : below(2) * 256; break;
		case 'S': f[0] = below(12) ? below(MAX_CL_STATS + 6) - 3 : below(2) ? 40 : rf(); break;
		case 'b': f[0] = below(12) ? below(70) - 3 : rf(); break;
		case 'w': f[0] = below(20) ? (below(4) ? 1 + below(21) : below(3) ? 200 + below(13) : below(2) ? 33 + below(4) : 400 + below(3)) : rf(); break;
		case 't': f[0] = below(12) ? below(9) - 1 : rf(); break;
		case 'C': f[0] = below(12) ? below(300) - 145 : rf(); break;
		case 'D': f[0] = below(12) ? below(5) : below(12) - 4; break;
		default: abort();
		}
	}
	if (!strcmp(clvm2_calls[n].name, "VM_CL_R_AddDynamicLight") && !below(4)) prog->globals.fp[OFS_PARM3] = 250 + below(10);
}

static int differ(const char *what, int index, const void *a, const void *b, size_t size)
{
	const unsigned *x = a, *y = b; size_t i;
	if (!memcmp(a, b, size)) return 0;
	for (i = 0;i < size / 4;i++)
		if (x[i] != y[i] && !((x[i] & 0x7fffffff) > 0x7f800000 && (y[i] & 0x7fffffff) > 0x7f800000))
		{
			snprintf(clvm2_failure, sizeof(clvm2_failure), "%s %i at byte %i of %i: C %08x (%g), Rust %08x (%g)", what, index, (int)i * 4, (int)size, x[i], ((float *)a)[i], y[i], ((float *)b)[i]); return 1;
		}
	return 0;
}
#define CMP(what, i, a, b, n) if (differ(what, i, a, b, n)) return 1
#define EQUAL(a, b) if ((a) != (b)) { snprintf(clvm2_failure, sizeof(clvm2_failure), "%s: %i, %i", #a, (int)(a), (int)(b)); return 1; }

/// all state of both sides
static int compare(int whole)
{
	prvm_prog_t *p = clvm2_progs[0] + PRVM_PROG_CLIENT, *q = clvm2_progs[1] + PRVM_PROG_CLIENT; int i;
	if (clvm2_log[0].len != clvm2_log[1].len || memcmp(clvm2_log[0].text, clvm2_log[1].text, clvm2_log[0].len))
	{
		size_t k = 0; while (k < clvm2_log[0].len && k < clvm2_log[1].len && clvm2_log[0].text[k] == clvm2_log[1].text[k]) k++;
		while (k && clvm2_log[0].text[k - 1] != '\n') k--;
		clvm2_log[0].text[clvm2_log[0].len] = clvm2_log[1].text[clvm2_log[1].len] = 0;
		snprintf(clvm2_failure, sizeof(clvm2_failure), "log:\nC    %.900s\nRust %.900s", clvm2_log[0].text + k, clvm2_log[1].text + k); return 1;
	}
	if (clvm2_log[0].len > sizeof(clvm2_log[0].text) - 2) { strcpy(clvm2_failure, "the log is full"); return 1; }
	clvm2_log[0].len = clvm2_log[1].len = 0;
	if (clvm2_rng[0] != clvm2_rng[1]) { strcpy(clvm2_failure, "a different number of calls"); return 1; }
	CMP("globals", 0, clvm2_globals[0], clvm2_globals[1], sizeof(clvm2_globals[0])); CMP("fields", 0, clvm2_fields[0], clvm2_fields[1], sizeof(clvm2_fields[0]));
	for (i = 0;i < EDICTS;i++) { EQUAL(p->edicts[i].free, q->edicts[i].free); EQUAL(p->edicts[i].priv.required->mark, q->edicts[i].priv.required->mark); }
	EQUAL(p->argc, q->argc); EQUAL(p->polygonbegin_guess2d, q->polygonbegin_guess2d); EQUAL(p->tempstringsbuf.cursize, q->tempstringsbuf.cursize);
	i = p->tempstringsbuf.cursize; if (memcmp(clvm2_tempdata[0] + (i > 40000 && !whole ? i - 40000 : 0), clvm2_tempdata[1] + (i > 40000 && !whole ? i - 40000 : 0), i > 40000 && !whole ? 40000 : i)) { strcpy(clvm2_failure, "tempstrings"); return 1; }
	CMP("functions", 0, clvm2_functions[0], clvm2_functions[1], sizeof(clvm2_functions[0]));
	EQUAL(clvm2_message[0].readcount, clvm2_message[1].readcount); EQUAL(clvm2_message[0].badread, clvm2_message[1].badread);
	CMP("particle", 0, clvm2_particle, clvm2_particle + 1, sizeof(particle_t)); CMP("styles", 0, clvm2_styles[0], clvm2_styles[1], sizeof(clvm2_styles[0])); CMP("fonts", 0, clvm2_fontlist[0], clvm2_fontlist[1], sizeof(clvm2_fontlist[0]));
	CMP("gun without bob", 0, clvm2_nobob, clvm2_nobob + 1, 64); CMP("gun with bob", 0, clvm2_withbob, clvm2_withbob + 1, 64); CMP("original view", 0, clvm2_original, clvm2_original + 1, sizeof(r_refdef_view_t)); CMP("main view", 0, clvm2_main, clvm2_main + 1, sizeof(r_refdef_view_t));
	CMP("view", 0, &clvm2_refdef[0].view, &clvm2_refdef[1].view, sizeof(r_refdef_view_t)); CMP("fog", 0, &clvm2_refdef[0].fog_density, &clvm2_refdef[1].fog_density, 36); EQUAL(clvm2_refdef[0].scene.numlights, clvm2_refdef[1].scene.numlights); EQUAL(clvm2_refdef[0].scene.numentities, clvm2_refdef[1].scene.numentities);
	for (i = 0;i < MAX_DLIGHTS;i++) EQUAL(clvm2_refdef[0].scene.lights[i] ? clvm2_refdef[0].scene.lights[i] - clvm2_refdef[0].scene.templights : -1, clvm2_refdef[1].scene.lights[i] ? clvm2_refdef[1].scene.lights[i] - clvm2_refdef[1].scene.templights : -1);
	EQUAL(clvm2_cl[0].num_static_entities, clvm2_cl[1].num_static_entities); CMP("static entities", 0, clvm2_statics[0], clvm2_statics[1], sizeof(clvm2_statics[0]));
	EQUAL(clvm2_cl[0].intermission, clvm2_cl[1].intermission); CMP("view origin", 0, clvm2_cl[0].csqc_vieworigin, clvm2_cl[1].csqc_vieworigin, 12); CMP("view angles", 0, clvm2_cl[0].csqc_viewangles, clvm2_cl[1].csqc_viewangles, 12);
	if (whole)
	{
		// (big: not after every call)
		client_state_t *t = malloc(sizeof(*t)); int r; r_refdef_t *u = malloc(sizeof(*u));
		*t = clvm2_cl[1]; t->static_entities = clvm2_cl[0].static_entities; t->lightstyle = clvm2_cl[0].lightstyle;
		*u = clvm2_refdef[1]; memcpy(u->scene.lights, clvm2_refdef[0].scene.lights, sizeof(u->scene.lights));
		r = differ("cl", 0, clvm2_cl, t, sizeof(*t)) || differ("refdef", 0, clvm2_refdef, u, sizeof(*u)); free(t); free(u); if (r) return 1;
	}
	return 0;
}

static int clvm2_counts[CALLS + 1][3]; // calls of each, those that ended in an error, and those that logged
const char *clvm2_failure_text(void) { return clvm2_failure; }
int clvm2_numcalls(void) { return CALLS + 1; }
const char *clvm2_count(int i, int *n) { memcpy(n, clvm2_counts[i], sizeof(clvm2_counts[i])); return i < CALLS ? clvm2_calls[i].name : "(recalcview)"; }

/// `only` is -1 or the number of the only builtin to call; returns 1 if something differs
int clvm2_test(unsigned long long seed, int steps, int only)
{
	int step, side, n = 0, total = 0, i, pick; volatile int failed; unsigned long long s; int next[2];
	for (i = 0;i < CALLS;i++) total += clvm2_calls[i].often;
	if (BUILTINS != CALLS) { snprintf(clvm2_failure, sizeof(clvm2_failure), "%i builtins are ported, %i tested", (int)BUILTINS, (int)CALLS); return 1; }
	clvm2_quiet = 0; setup(0, seed); setup(1, seed);
	if (compare(1)) return 1;
	for (step = 0;step < steps;step++)
	{
		clvm2_side = 0; s = clvm2_rng[0];
		pick = below(total + 1); for (n = 0;n < CALLS && pick >= clvm2_calls[n].often;n++) pick -= clvm2_calls[n].often;
		if (only >= 0) n = only;
		for (side = 0;side < 2;side++)
		{
			prvm_prog_t *prog; clvm2_side = side; clvm2_rng[side] = s; rnd(); prog = CLVM_prog;
			cls.protocol = seed % 4 == 0 ? PROTOCOL_QUAKE : seed % 4 == 1 ? PROTOCOL_DARKPLACES3 : seed % 4 == 2 ? PROTOCOL_DARKPLACES1 : PROTOCOL_DARKPLACES7;
			change(prog); failed = 0; srand((unsigned)step * 77 + (unsigned)seed); if (n < CALLS) parameters(prog, n);
			if (!setjmp(clvm2_jump)) { if (n < CALLS) builtin(find_builtin(clvm2_calls[n].name))(prog); else if (side) xrs_clvm2_recalcview(); else clvm2_C_recalcview(); }
			else failed = 1;
			next[side] = rand(); clvm2_print("\n");
		}
		clvm2_counts[n][0]++; clvm2_counts[n][1] += failed; clvm2_counts[n][2] += clvm2_log[0].len > 1;
		if (next[0] != next[1] || compare(step % 64 == 0))
		{
			char b[3000]; snprintf(b, sizeof(b), "%s", next[0] != next[1] ? "a different number of rand()" : clvm2_failure);
			snprintf(clvm2_failure, sizeof(clvm2_failure), "step %i, %s (argc %i): %s", step, n < CALLS ? clvm2_calls[n].name : "recalcview", clvm2_progs[0][PRVM_PROG_CLIENT].argc, b); return 1;
		}
	}
	return compare(1);
}

/// Seconds for a call of builtin `n` with ordinary parameters, the least number there is of them, or the most. Of each
/// of `rounds` calls the parameters are other ones.
double clvm2_bench(int side, int n, int most, int rounds)
{
	enum { SETS = 64 }; static float sets[SETS][28]; static int lastwhat[2] = {-1, -1}; struct timespec a, b; int i, k, keep; prvm_prog_t *prog; prvm_builtin_t f; const char *q = clvm2_calls[n].parms;
	clvm2_quiet = 1; if (lastwhat[side] != n * 2 + most) setup(side, 9); lastwhat[side] = n * 2 + most; clvm2_side = side; prog = CLVM_prog; f = builtin(find_builtin(clvm2_calls[n].name));
	csqc_lowres.integer = 0; r_drawworld.integer = 1; v_flipped.integer = 0; clvm2_key_dest = key_game; clvm2_consoleactive = 0; cl_sound_ric_gunshot.integer = 3; cls.protocol = PROTOCOL_DARKPLACES7; cl_readpicture_force.integer = 0; v_yshearing.value = 0; cl_viewmodel_scale.value = 1; sv_stepheight.value = 26; sv_gameplayfix_swiminbmodels.integer = 0; r_fullbright.integer = 0;
	for (i = 0;i < EDICTS;i++) { prog->edicts[i].free = false; FLD(i, flags) = 512; FLI(i, enemy) = 0; for (k = 0;k < 3;k++) { FLD(i, origin + k) = 100 + i + k; FLD(i, velocity + k) = k; FLD(i, mins + k) = -16; FLD(i, maxs + k) = 16; } }
	GLI(self) = 7; GLB(drawfont) = 1; GLB(drawfontscale) = GLB(drawfontscale + 1) = 1; GLB(sound_starttime) = 0; keep = prog->tempstringsbuf.cursize = 0;
	for (k = 0;k < SETS;k++) for (i = 0;q[i];i++)
	{
		float *v = sets[k] + OFS_PARM0 + 3 * i; int *d = (int *)v, e; v[0] = 1 + (k & 7); v[1] = 2 + (k & 3); v[2] = 3;
		switch (q[i])
		{
		case 'e': *d = 1 + k % 30; break; case 's': *d = clvm2_ofs[17 + k % 2]; break; case 'P': *d = clvm2_ofs[12 + k % 3]; break; case 'M': *d = clvm2_ofs[1 + k % 3]; break; case 'F': *d = clvm2_ofs[36]; break; case 'N': *d = clvm2_ofs[32]; break; case 'K': *d = clvm2_ofs[20 + k % 9]; break;
		case '2': case 'z': v[0] = 8 + (k & 7); v[2] = 0; break; case 'c': e = !strcmp(clvm2_calls[n].name, "VM_CL_setsize") && i == 1; for (e = e ? -1 : 1, v[0] = v[1] = v[2] = 0.5f * e;0;) ; break; case 'u': case '*': v[0] = v[1] = v[2] = 0.75f; break;
		case 'D': v[0] = k & 1; break; case 'w': { static const int w[8] = {11, 15, 8, 4, 1, 19, 20, 401}; v[0] = w[k & 7]; break; } case '1': v[0] = 65 + k; break; case 'S': v[0] = 40 + k; break; case 'a': v[0] = 0.5f; break;
		}
	}
	for (i = 0;i < 8000;i++) clvm2_data[side][i] = i % 9 == 8 ? 0 : 'a' + i % 7;
	prog->argc = most ? clvm2_calls[n].max : clvm2_calls[n].min;
	clock_gettime(CLOCK_MONOTONIC, &a);
	for (k = 0;k < rounds;k++)
	{
		memcpy(prog->globals.fp + OFS_PARM0, sets[k % SETS] + OFS_PARM0, 24 * 4); prog->tempstringsbuf.cursize = keep; r_refdef.scene.numlights = 0; cl.num_static_entities = 0; if (!(k & 63)) cl_message.readcount = 0;
		cl_message.data = clvm2_data[side]; cl_message.cursize = 8000; cl_message.badread = false; r_refdef.view.ismain = true;
		f(prog);
	}
	clock_gettime(CLOCK_MONOTONIC, &b);
	return ((b.tv_sec - a.tv_sec) + (b.tv_nsec - a.tv_nsec) * 1e-9) / rounds;
}
