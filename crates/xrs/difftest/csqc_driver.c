// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
// The driver of tests/csqc_diff.rs (see csqc.rs): random state for both sides, a stand-in for the QuakeC that is
// called, random calls of all functions, and the comparison.

enum { FIELDS = sizeof(((prvm_prog_t *)0)->fieldoffsets) / 4, GLOBALS = sizeof(((prvm_prog_t *)0)->globaloffsets) / 4, FUNCS = sizeof(((prvm_prog_t *)0)->funcoffsets) / 4, NF = 3 * FIELDS + 8, NG = 128 + 3 * GLOBALS, EDICTS = 24, SERVERS = 12 };
static float csq_fields[2][EDICTS][NF], csq_globals[2][NG]; static prvm_edict_t csq_edicts[2][EDICTS]; static struct edict_engineprivate_s csq_priv[2][EDICTS];
static entity_render_t csq_renders[2][EDICTS]; static unsigned char csq_data[2][256]; static model_t csq_world;
static serverlist_entry_t csq_servers[SERVERS]; static video_resolution_t csq_found[5];
static unsigned long long csq_rng[2]; static char csq_failure[4000]; static int csq_unloads;

/// one of the functions of the side that runs
#define CALL(name, type) ((type)(csq_side ? csq_R_table : csq_C_table)[F_##name])

static unsigned rnd(void) { unsigned long long x = csq_rng[csq_side]; x ^= x << 13; x ^= x >> 7; x ^= x << 17; csq_rng[csq_side] = x; return (unsigned)(x >> 24); }
static int below(int n) { return (int)(rnd() % (unsigned)n); }
static float unit(void) { return ((int)(rnd() % 2001) - 1000) * 0.001f; }
static float rf(void)
{
	switch (below(20))
	{
	case 0: return 0; case 1: return -0.0f; case 2: return 1; case 3: return -1; case 4: return (rnd() & 1 ? 1e10f : -3e9f); case 5: return 1.0f / 0.0f; case 6: return 0.0f / 0.0f; case 7: return below(1100) - 20;
	default: return ((int)(rnd() % 200001) - 100000) * 0.0037f;
	}
}
#define GLB(name) (csq_globals[csq_side][prog->globaloffsets.name])

/// stands in for a function of the program: logs what it is given and changes what QuakeC could
static void csq_execute(prvm_prog_t *prog, func_t f, const char *error)
{
	int i, k;
	csq_print("call %i \"%s\" tempstrings %i guess %i\n", (int)f, error, prog->tempstringsbuf.cursize, prog->polygonbegin_guess2d);
	csq_words("parameters", prog->globals.fp + OFS_PARM0, 24);
	csq_words("self", &GLB(self), 1); csq_words("time", &GLB(time), 1); csq_words("forward", &GLB(v_forward), 3); csq_words("right", &GLB(v_right), 3); csq_words("up", &GLB(v_up), 3); csq_words("endpos", &GLB(trace_endpos), 3);
	csq_print("message %i\n", cl_message.readcount);
	for (i = 0;i < 3;i++) prog->globals.fp[OFS_RETURN + i] = below(3) ? unit() : 0;
	for (i = 0;i < 28;i++) if (!below(4)) prog->globals.fp[i] = rf();
	for (i = 0;i < 3;i++) { (&GLB(v_forward))[i] = unit(); (&GLB(v_right))[i] = unit(); (&GLB(v_up))[i] = unit(); (&GLB(trace_endpos))[i] = rf(); }
	prog->tempstringsbuf.cursize += below(50); cl_message.readcount += below(5); cl_message.badread = below(2);
	if (!below(6)) GLB(self) = rf();
	if (!below(8)) { k = below(FUNCS); ((int *)&prog->funcoffsets)[k] = below(2) ? k + 1 : 0; }
	if (!below(25)) csq_error("error in QuakeC\n");
	if (!below(40)) { prog->loaded = false; csq_unloads++; }
}

static void setup(int side, unsigned long long seed)
{
	prvm_prog_t *prog; int i, k, *o; float *g;
	csq_side = side; csq_rng[side] = seed * 0x9E3779B97F4A7C15ull + 88172645463325252ull; csq_log[side].len = 0;
	prog = CLVM_prog;
	memset(&cl, 0, sizeof(cl)); memset(&cl_message, 0, sizeof(cl_message)); memset(prog, 0, sizeof(*prog)); memset(csq_priv[side], 0, sizeof(csq_priv[side])); memset(csq_edicts[side], 0, sizeof(csq_edicts[side]));
	memset(serverlist_andmasks, 0, sizeof(csq_and[side])); memset(serverlist_ormasks, 0, sizeof(csq_or[side])); memset(csq_long, 'q', sizeof(csq_long) - 1);
	o = (int *)&prog->fieldoffsets; for (i = 0;i < FIELDS;i++) o[i] = 4 + 3 * i;
	o = (int *)&prog->globaloffsets; for (i = 0;i < GLOBALS;i++) o[i] = 128 + 3 * i;
	if (seed % 7 == 0) prog->fieldoffsets.nextthink = -1; // no OP_STATE
	o = (int *)&prog->funcoffsets; for (i = 0;i < FUNCS;i++) o[i] = below(3) ? i + 1 : 0;
	prog->loaded = true; prog->name = "client"; prog->globals.fp = csq_globals[side]; prog->edicts = csq_edicts[side]; prog->edictsfields.fp = csq_fields[side][0]; prog->entityfields = NF; prog->num_edicts = EDICTS - 4; prog->max_edicts = EDICTS;
	prog->error_cmd = csq_error; prog->ExecuteProgram = csq_execute;
	for (i = 0;i < NG;i++) csq_globals[side][i] = rf();
	for (i = 0;i < EDICTS;i++)
	{
		csq_edicts[side][i].fields.fp = csq_fields[side][i]; csq_edicts[side][i].priv.server = csq_priv[side] + i; csq_edicts[side][i].free = !below(4); csq_priv[side][i].move = true;
		for (k = 0;k < NF;k++) csq_fields[side][i][k] = below(2) ? 0 : rf();
		for (g = (float *)(csq_renders[side] + i), k = 0;k < (int)sizeof(entity_render_t) / 4;k++) g[k] = 1.5f;
	}
	cl.csqcrenderentities = csq_renders[side]; cl.worldmodel = &csq_world; strcpy(csq_world.name, "maps/x.bsp"); strcpy(cl.worldbasename, "x"); strcpy(cl.worldmessage, "a map");
	for (i = 0;i < 3;i++) { cl.world.mins[i] = -unit() * 4000; cl.world.maxs[i] = unit() * 4000; }
	cl.playerentity = below(9); cl.realplayerentity = below(9); cl.viewentity = below(9); for (i = 0;i < 9;i++) cl.csqc_server2csqcentitynumber[i] = below(2) ? below(65536) : 0;
	for (i = 0;i < MAX_SOUNDS;i++) snprintf(cl.sound_name[i], sizeof(cl.sound_name[i]), "sound/%i.wav", i);
	cl.time = below(9000) * 0.0101; cl_message.data = csq_data[side]; cl_message.maxsize = 256;
	csqc_progcrc.flags = CF_READONLY | 9; csqc_progsize.flags = CF_READONLY | 9; csqc_progcrc.integer = 0;
	if (side == 0)
	{
		for (i = 0;i < 3;i++) { csq_models[i].soundfromcenter = i; for (k = 0;k < 3;k++) { csq_models[i].normalmins[k] = unit() * 70; csq_models[i].normalmaxs[k] = unit() * 90; } }
		gamename = seed & 1 ? "Xonotic" : ""; host.realtime = 77.125; serverlist_cache = csq_servers; serverlist_viewcount = SERVERS - 3; for (i = 0;i < SERVERS;i++) serverlist_viewlist[i] = SERVERS - 1 - i;
		for (i = 0;i < SERVERS;i++)
		{
			serverlist_entry_t *e = csq_servers + i;
			#define TEXT(t) t##_len = snprintf(t, sizeof(t), "%s %i", #t + 3, below(1000))
			TEXT(e->info.cname); TEXT(e->info.name); TEXT(e->info.qcstatus); TEXT(e->info.players); TEXT(e->info.map); TEXT(e->info.mod); TEXT(e->info.game); TEXT(e->line1); TEXT(e->line2);
			e->info.ping = below(3) * 40; e->info.maxplayers = below(65); e->info.numplayers = below(65); e->info.numbots = below(9); e->info.numhumans = below(9); e->info.freeslots = below(9) - 1; e->info.protocol = (int)rnd(); e->info.category = below(5); e->info.isfavorite = below(2);
		}
		video_resolutions = csq_found; video_resolutions_count = 5;
		for (i = 0;i < 5;i++) { video_resolution_t r = {"x", 100 * i + 7, 50 * i + 3, 1, 1, 1 + i / 3.0}; csq_found[i] = r; if (i < 3) { r.width++; video_resolutions_hardcoded[i] = r; } }
		for (i = 0;i < 3;i++) { snprintf(fs_all_gamedirs[i].name, sizeof(fs_all_gamedirs[i].name), "dir%i", i); snprintf(fs_all_gamedirs[i].description, sizeof(fs_all_gamedirs[i].description), "%s", i ? "described" : ""); }
	}
}

/// what both sides read, once per step
static void settings(void)
{
	csq_side = 0;
	key_dest = (keydest_t)below(5); sb_showscores = below(2); csqc_lowres.integer = below(2); cl_deathscoreboard.integer = below(2);
	vid_conwidth.value = 640.5f + below(9); vid_conwidth.integer = (int)vid_conwidth.value; vid_conheight.value = 480.25f; vid_conheight.integer = 480; vid.mode.width = 1000 + below(999); vid.mode.height = below(999);
	serverlist_callbackentry = below(2) ? csq_servers + below(SERVERS) : NULL; serverlist_sortbyfield = (serverlist_infofield_t)(below(20) - 2); serverlist_sortflags = rnd(); serverlist_cachecount = below(3000); masterquerycount = rnd(); masterreplycount = below(9); serverquerycount = below(99); serverreplycount = below(99);
}

static const struct { const char *name; int index, min, max; } csq_builtins[] = {
	#define B(n, min, max) {#n, F_VM_M_##n, min, max}
	B(getresolution, 1, 2), B(getgamedirinfo, 2, 2), B(getserverliststat, 1, 1), B(setserverlistmaskstring, 4, 4), B(setserverlistmasknumber, 4, 4), B(getserverliststring, 2, 2), B(getserverlistnumber, 2, 2), B(getserverlistindexforkey, 1, 1),
};
static const char *const csq_calls[] = {
	"leaks", "damage", "times", "input", "updateview", "drawhud", "tempentity", "stuffcmd", "print", "print long", "centerprint", "intermission", "scores", "sound", "increase edicts", "init edict", "free edict", "count edicts", "download", "start", "stop", "sound origin", "transform view",
};
enum { BUILTINS = sizeof(csq_builtins) / sizeof(*csq_builtins), DIRECT = sizeof(csq_calls) / sizeof(*csq_calls), CALLS = BUILTINS + DIRECT };

static void builtin(prvm_prog_t *prog, int n)
{
	int i; float *f = prog->globals.fp;
	for (i = 0;i < 28;i++) f[i] = rf();
	prog->argc = below(60) ? csq_builtins[n].min + below(csq_builtins[n].max - csq_builtins[n].min + 1) : below(9);
	#define PARM(i) f[OFS_PARM0 + 3 * (i)]
	switch (n)
	{
	case 0: PARM(0) = below(20) ? below(9) - 2 : rf(); PARM(1) = below(2); break;
	case 1: PARM(0) = below(20) ? below(5) - 1 : rf(); PARM(1) = below(4) - 1; break;
	case 2: PARM(0) = below(20) ? below(11) - 1 : rf(); break;
	case 3: case 4: PARM(0) = below(20) ? (below(2) ? 512 : 0) + below(18) - 1 : rf(); PARM(1) = below(20) ? below(18) - 1 : rf(); if (n == 3) prog->globals.ip[OFS_PARM2] = below(STRINGS); break;
	case 5: case 6: PARM(0) = below(20) ? (below(5) ? below(18) - 1 : 1023 + below(4)) : rf(); PARM(1) = below(20) ? below(SERVERS + 2) - 1 : rf(); break;
	case 7: prog->globals.ip[OFS_PARM0] = below(STRINGS); break;
	}
	((prvm_builtin_t)(csq_side ? csq_R_table : csq_C_table)[csq_builtins[n].index])(prog);
}

static const char *message(char *b)
{
	static const char *const starts[] = {"csqc_progcrc 5", "csq", "cs", "", "bf\n", "csqc", "say hi"};
	int n = below(8), i;
	if (n < 7) { strcpy(b, starts[n]); return b; }
	n = below(60); for (i = 0;i < n;i++) b[i] = 'a' + below(26);
	b[n] = 0; return b;
}

static void direct(prvm_prog_t *prog, int n)
{
	char b[MAX_INPUTLINE]; int i, r = 0; vec3_t v = {rf(), rf(), rf()}; int e = below(EDICTS);
	if (!below(15)) prog->loaded = false;
	switch (n)
	{
	case 0: CALL(CL_VM_PreventInformationLeaks, void (*)(void))(); break;
	case 1: i = (int)rnd(); r = (int)rnd(); CALL(CL_VM_UpdateDmgGlobals, void (*)(int, int, vec3_t))(i, r, v); break;
	case 2: { double t = below(9000) * 0.013, u = below(9000) * 0.017; CALL(CSQC_UpdateNetworkTimes, void (*)(double, double))(t, u); break; }
	case 3: { float x = rf(), y = rf(); r = CALL(CL_VM_InputEvent, qbool (*)(int, float, float))(below(4), x, y); break; }
	case 4: prog->loaded = true; CALL(CSQC_CallUpdateView, void (*)(double))(0.013); break;
	case 5: prog->loaded = true; cl.stats[STAT_HEALTH] = below(3) - 1; cl.islocalgame = below(2); CALL(CL_VM_DrawHud, void (*)(double))(0.013); break;
	case 6: r = CALL(CL_VM_Parse_TempEntity, qbool (*)(void))(); break;
	case 7: message(b); CALL(CL_VM_Parse_StuffCmd, void (*)(const char *, size_t))(b, strlen(b)); break;
	case 8: message(b); i = (int)strlen(b); if (below(2)) { b[i++] = below(5) ? '\n' : '\r'; b[i] = 0; } CALL(CSQC_AddPrintText, void (*)(const char *, size_t))(b, i); break;
	case 9: i = below(3) ? MAX_INPUTLINE - 1 - (int)cl.csqc_printtextbuf_len - 3 + below(6) : below(MAX_INPUTLINE); i = bound(0, i, MAX_INPUTLINE - 1); memset(b, 'l', i); if (i && below(2)) b[i - 1] = '\n'; b[i] = 0; CALL(CSQC_AddPrintText, void (*)(const char *, size_t))(b, i); break;
	case 10: message(b); CALL(CL_VM_Parse_CenterPrint, void (*)(const char *, size_t))(b, strlen(b)); break;
	case 11: CALL(CL_VM_UpdateIntermissionState, void (*)(int))(below(4)); break;
	case 12: CALL(CL_VM_UpdateShowingScoresState, void (*)(int))(below(2)); break;
	case 13: { float volume = rf(), attenuation = rf(), speed = rf(); r = below(MAX_SOUNDS); i = below(9) - 1; r = CALL(CL_VM_Event_Sound, qbool (*)(int, float, int, float, int, vec3_t, int, float))(r, volume, i, attenuation, e, v, below(70000), speed); break; }
	case 14: CALL(CLVM_end_increase_edicts, void (*)(prvm_prog_t *))(prog); break;
	case 15: CALL(CLVM_init_edict, void (*)(prvm_prog_t *, prvm_edict_t *))(prog, prog->edicts + e); break;
	case 16: CALL(CLVM_free_edict, void (*)(prvm_prog_t *, prvm_edict_t *))(prog, prog->edicts + e); break;
	case 17: prog->edicts[e].free = below(2); CALL(CLVM_count_edicts, void (*)(prvm_prog_t *))(prog); break;
	case 18:
	{
		sizebuf_t sb; unsigned char out[300], data[600]; size_t len = below(600); int count = below(9), crc = below(65536), protocol = below(10) ? PROTOCOL_DARKPLACES7 : PROTOCOL_QUAKEWORLD;
		for (i = 0;i < 600;i++) data[i] = (unsigned char)(i * 7);
		message(b); memset(&sb, 0, sizeof(sb)); sb.data = out; sb.maxsize = 107 + below(100); sb.cursize = below(9);
		r = CALL(MakeDownloadPacket, qbool (*)(const char *, unsigned char *, size_t, int, int, sizebuf_t *, int))(b, data, len, crc, count, &sb, protocol);
		csq_print("packet %i:", sb.cursize); for (i = 0;i < sb.cursize && r;i++) csq_print(" %x", out[i]); csq_print("\n"); break;
	}
	case 19: prog->loaded = true; cl.gametype = below(4) - 1; CALL(CSQC_Start, void (*)(void))(); break;
	case 20: CALL(CSQC_Stop, void (*)(void))(); break;
	case 21: r = CALL(CL_VM_GetEntitySoundOrigin, qbool (*)(int, vec3_t))(MAX_EDICTS + (below(30) ? e : (int)rnd()), v); csq_words("origin", v, 3); break;
	case 22:
	{
		matrix4x4_t m; mplane_t p; vec3_t o = {1, 2, 3}; int with = below(9);
		memset(&p, 0, sizeof(p)); for (i = 0;i < 16;i++) ((float *)&m)[i] = i < 12 ? unit() * 2 : i == 15; if (!below(4)) { m.m[0][0] = m.m[1][0] = 0; } for (i = 0;i < 4;i++) p.normal_and_dist[i] = unit();
		r = CALL(CL_VM_TransformView, qbool (*)(int, matrix4x4_t *, mplane_t *, vec3_t))(below(40) ? e : (int)rnd(), with == 1 ? NULL : &m, with == 2 ? NULL : &p, with == 3 ? NULL : o);
		csq_words("matrix", &m, 16); csq_words("plane", &p, 4); csq_words("origin", o, 3); break;
	}
	}
	csq_print("result %i\n", r);
}

static int differ(const char *what, int index, const void *a, const void *b, size_t size)
{
	const unsigned *x = a, *y = b; size_t i;
	if (!memcmp(a, b, size)) return 0;
	for (i = 0;i < size / 4;i++)
		if (x[i] != y[i] && !((x[i] & 0x7fffffff) > 0x7f800000 && (y[i] & 0x7fffffff) > 0x7f800000))
		{ snprintf(csq_failure, sizeof(csq_failure), "%s %i at byte %i of %i: C %08x (%g), Rust %08x (%g)", what, index, (int)i * 4, (int)size, x[i], ((float *)a)[i], y[i], ((float *)b)[i]); return 1; }
	return 0;
}
#define CMP(what, i, a, b, n) if (differ(what, i, a, b, n)) return 1
static int compare(int whole)
{
	int i; prvm_prog_t *p = csq_progs[0] + PRVM_PROG_CLIENT, *q = csq_progs[1] + PRVM_PROG_CLIENT;
	if (csq_log[0].len != csq_log[1].len || memcmp(csq_log[0].text, csq_log[1].text, csq_log[0].len))
	{
		size_t n = 0, from; while (n < csq_log[0].len && n < csq_log[1].len && csq_log[0].text[n] == csq_log[1].text[n]) n++;
		from = n > 200 ? n - 200 : 0; csq_log[0].text[csq_log[0].len] = csq_log[1].text[csq_log[1].len] = 0;
		snprintf(csq_failure, sizeof(csq_failure), "log at %i:\nC    %.500s\nRust %.500s", (int)n, csq_log[0].text + from, csq_log[1].text + from); return 1;
	}
	csq_log[0].len = csq_log[1].len = 0;
	if (csq_rng[0] != csq_rng[1]) { strcpy(csq_failure, "random numbers"); return 1; }
	CMP("globals", 0, csq_globals[0], csq_globals[1], sizeof(csq_globals[0])); CMP("fields", 0, csq_fields[0], csq_fields[1], sizeof(csq_fields[0])); CMP("private", 0, csq_priv[0], csq_priv[1], sizeof(csq_priv[0]));
	for (i = 0;i < EDICTS;i++) if (csq_edicts[0][i].free != csq_edicts[1][i].free) { snprintf(csq_failure, sizeof(csq_failure), "edict %i free", i); return 1; }
	CMP("render entities", 0, csq_renders[0], csq_renders[1], sizeof(csq_renders[0]));
	CMP("flags", 0, &csq_crc[0], &csq_crc[1], sizeof(cvar_t)); CMP("flags", 1, &csq_size[0], &csq_size[1], sizeof(cvar_t));
	if (p->loaded != q->loaded || p->flag != q->flag || p->inittime != q->inittime || p->tempstringsbuf.cursize != q->tempstringsbuf.cursize || p->polygonbegin_guess2d != q->polygonbegin_guess2d || memcmp(&p->funcoffsets, &q->funcoffsets, sizeof(p->funcoffsets))) { strcpy(csq_failure, "program"); return 1; }
	if (csq_message[0].readcount != csq_message[1].readcount || csq_message[0].badread != csq_message[1].badread) { strcpy(csq_failure, "message"); return 1; }
	if (whole)
	{
		static client_state_t t;
		t = csq_cl[1]; t.csqcrenderentities = csq_cl[0].csqcrenderentities; CMP("cl", 0, &csq_cl[0], &t, sizeof(t));
		CMP("and masks", 0, csq_and[0], csq_and[1], sizeof(csq_and[0])); CMP("or masks", 0, csq_or[0], csq_or[1], sizeof(csq_or[0]));
	}
	return 0;
}

static int csq_counts[CALLS][2]; // calls of each, those that ended in an error
const char *csq_failure_text(void) { return csq_failure; }
int csq_numcalls(void) { return CALLS; }
const char *csq_count(int i, int *n) { memcpy(n, csq_counts[i], sizeof(csq_counts[i])); return i < BUILTINS ? csq_builtins[i].name : csq_calls[i - BUILTINS]; }

/// returns 1 if something differs
int csq_test(unsigned long long seed, int steps)
{
	int step, side, n; volatile int failed; unsigned long long s;
	// (the first also makes what both read)
	setup(0, seed); setup(1, seed); csq_rng[0] = csq_rng[1];
	if (compare(1)) return 1;
	for (step = 0;step < steps;step++)
	{
		settings(); n = below(CALLS); s = csq_rng[0];
		for (side = 0;side < 2;side++)
		{
			prvm_prog_t *prog; csq_side = side; csq_rng[side] = s; rnd(); prog = CLVM_prog; failed = 0;
			if (!setjmp(csq_jump)) { if (n < BUILTINS) builtin(prog, n); else direct(prog, n - BUILTINS); }
			else failed = 1;
			prog = CLVM_prog; prog->loaded = true;
		}
		csq_counts[n][0]++; csq_counts[n][1] += failed;
		if (compare(step % 16 == 0))
		{
			char b[3500]; snprintf(b, sizeof(b), "%s", csq_failure);
			snprintf(csq_failure, sizeof(csq_failure), "step %i, %s: %s", step, n < BUILTINS ? csq_builtins[n].name : csq_calls[n - BUILTINS], b); return 1;
		}
	}
	return compare(1);
}
