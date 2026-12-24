// Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)

// The engine around cl_input.c for tests/clinput_diff.rs. difftest/clinput.rs compiles this twice, behind the original
// cl_input.c (prefix clinref_) and behind the one that calls the port (clinxrs_). Both play the same random game: a
// small world of boxes, slopes and liquids, a server that answers late or not at all, keys, mouse, cvars and frame
// times. What the code calls is logged, and after each frame the test compares the logs and the state.

client_state_t cl;
client_static_t cls;
host_static_t host;
viddef_t vid;
r_refdef_t r_refdef;
prvm_prog_t prvm_prog_list[PRVM_PROG_MAX];
gamemode_t gamemode;
keydest_t key_dest;
int key_consoleactive;
qbool vid_activewindow, noclip_anglehack;
float in_mouse_x, in_mouse_y, in_windowmouse_x, in_windowmouse_y;
#define OTHER_CVARS(X) \
	X(lookspring, 0) X(lookstrafe, 0) X(sensitivity, 3) X(freelook, 1) X(m_pitch, 0.022f) X(m_yaw, 0.022f) X(m_forward, 1) X(m_side, 0.8f) \
	X(v_flipped, 0) X(vid_conwidth, 640) X(vid_conheight, 480) X(cl_prydoncursor, 0) X(cl_prydoncursor_notrace, 1) X(chase_active, 0) \
	X(collision_extendmovelength, 16) X(sv_gravity, 800) X(host_timescale, 1) X(developer_networkentities, 0) X(cl_rate, 20000) X(cl_rate_burstsize, 1024)
#define X(var, v) cvar_t var = {.name = #var, .value = v, .integer = (int)(v)};
OTHER_CVARS(X)
#undef X

static netconn_t clin_netcon;
static entity_t clin_entities[4];

// ---- random numbers: the same for both sides as long as they do the same

static unsigned long long clin_rng;
static unsigned rnd(void) { clin_rng = clin_rng * 6364136223846793005ull + 1442695040888963407ull; return clin_rng >> 32; }
static int ri(int n) { return rnd() % (unsigned)n; }
static int one(int n) { return ri(n) == 0; }
static float rf(float a) { return ((int)(rnd() & 0xffffff) - 0x800000) * (a / 0x800000); }
static float rany(void)
{
	union { unsigned u; float f; } v;
	switch (ri(10))
	{
	case 0: return 0; case 1: return -0.0f; case 2: return 1; case 3: return -1; case 4: return rf(1e9f); case 5: return rf(1e30f);
	case 6: v.u = rnd(); return v.f; case 7: return rf(1e-3f); case 8: v.u = 0x7fc00000; return v.f; default: return rf(1000);
	}
}

// ---- log: records of a tag, a length and the bytes

static unsigned char *clin_log; static size_t clin_loglen, clin_logmax;
static int clin_quiet, clin_chaos;
static unsigned clin_count[32];
enum { L_PACKET = 1, L_TRACEBOX, L_TRACELINE, L_TRACEPOINT, L_SELECT, L_PRINT, L_EVENT, L_DRIFT, L_MOVE, L_CANSEND, L_DISCONNECT, L_STATE, L_STARTDRIFT,
	N_PREDICTED = 20, N_GROUND, N_AIR, N_SWIM, N_WATERJUMP, N_CROUCH, N_SPLIT };
static void put(int tag, const void *data, size_t size)
{
	unsigned head[2];
	clin_count[tag]++;
	if (clin_quiet) return;
	if (clin_loglen + size + 8 > clin_logmax) { clin_logmax = (clin_loglen + size) * 2 + 65536; clin_log = realloc(clin_log, clin_logmax); }
	head[0] = tag; head[1] = size;
	memcpy(clin_log + clin_loglen, head, 8); memcpy(clin_log + clin_loglen + 8, data, size);
	clin_loglen += 8 + size;
}
static void clin_print(const char *text) { put(L_PRINT, text, strlen(text)); }
void Con_Print(const char *text) { clin_print(text); }
void Con_Printf(const char *fmt, ...) { char b[1024]; va_list va; va_start(va, fmt); vsnprintf(b, sizeof(b), fmt, va); va_end(va); clin_print(b); }
void Host_Error(const char *fmt, ...) { fprintf(stderr, "Host_Error: %s\n", fmt); abort(); }

// ---- the world: convex solids, given by planes, and boxes of liquid

typedef struct { int n; float p[6][4]; int contents; } solid_t;
#define BOX(x0, y0, z0, x1, y1, z1, c) {6, {{-1, 0, 0, -(x0)}, {1, 0, 0, x1}, {0, -1, 0, -(y0)}, {0, 1, 0, y1}, {0, 0, -1, -(z0)}, {0, 0, 1, z1}}, c}
static const solid_t clin_solids[] =
{
	BOX(-2000, -2000, -100, 200, 2000, 0, SUPERCONTENTS_SOLID), // ground, ends at a pool
	BOX(200, -2000, -300, 2000, 2000, -200, SUPERCONTENTS_SOLID), // its bottom
	BOX(900, -2000, -300, 2000, 2000, 6, SUPERCONTENTS_SOLID), // its other side: jump out here
	BOX(-300, -2000, -10, -200, 2000, 16, SUPERCONTENTS_SOLID), // steps
	BOX(-400, -2000, -10, -300, 2000, 32, SUPERCONTENTS_SOLID),
	BOX(-500, -2000, -10, -400, 2000, 55, SUPERCONTENTS_SOLID), // too high to step up
	BOX(-100, 300, -10, 100, 400, 200, SUPERCONTENTS_SOLID), // walls
	BOX(100, -500, 50, 200, -100, 60, SUPERCONTENTS_PLAYERCLIP), // only a crouching player fits below
	BOX(-60, -300, -1, 0, -260, 70, SUPERCONTENTS_BODY), // another player
	{4, {{0.6f, 0, 0.8f, 40}, {-1, 0, 0, 100}, {0, 1, 0, -400}, {0, -1, 0, 900}}, SUPERCONTENTS_SOLID}, // slopes: walkable, too steep
	{4, {{0, 0.8f, 0.6f, 500}, {0, -1, 0, -500}, {1, 0, 0, 100}, {-1, 0, 0, 100}}, SUPERCONTENTS_SOLID},
};
static int clin_liquid(const vec3_t p)
{
	if (p[0] > 200 && p[0] < 900 && p[2] < 0) return p[1] > 500 ? SUPERCONTENTS_LAVA : p[1] < -500 ? SUPERCONTENTS_SLIME : SUPERCONTENTS_WATER;
	return 0;
}

static float clin_normal(void) { switch (ri(6)) { case 0: return 0; case 1: return 1; case 2: return -1; case 3: return 0.7f; default: return rf(1.2f); } }
static trace_t clin_trace(const vec3_t start, const vec3_t mins, const vec3_t maxs, const vec3_t end, int mask)
{
	trace_t t; int i, j, k;
	memset(&t, 0, sizeof(t));
	t.fraction = 1;
	for (i = 0;i < (clin_quiet ? 1 : (int)(sizeof(clin_solids) / sizeof(*clin_solids)));i++) // (only the ground for the benchmark)
	{
		const solid_t *s = clin_solids + i; double enter = -1, leave = 1; const float *hit = NULL; int out = false, miss = false;
		if (!(s->contents & mask)) continue;
		for (j = 0;j < s->n && !miss;j++)
		{
			const float *p = s->p[j]; double d1 = -p[3], d2 = -p[3], f;
			for (k = 0;k < 3;k++) { float c = p[k] > 0 ? mins[k] : maxs[k]; d1 += p[k] * ((double)start[k] + c); d2 += p[k] * ((double)end[k] + c); }
			if (d1 > 0) out = true;
			if (d1 > 0 && d2 >= d1) miss = true;
			else if (d1 <= 0 && d2 <= 0) continue;
			else if (d1 > d2) { f = (d1 - 0.03125) / (d1 - d2); if (f < 0) f = 0; if (f > enter) { enter = f; hit = p; } }
			else if (d1 / (d1 - d2) < leave) leave = d1 / (d1 - d2);
		}
		if (miss) continue;
		if (!out) { t.startsolid = true; t.fraction = 0; continue; }
		if (hit && enter < leave && enter < t.fraction) { t.fraction = enter; VectorCopy(hit, t.plane.normal); }
	}
	for (k = 0;k < 3;k++) t.endpos[k] = start[k] + t.fraction * ((double)end[k] - start[k]);
	if (clin_chaos && one(clin_chaos))
	{
		static const double fractions[] = {0, 1, 0.001, 0.0009999, 0.5, 0.99999999, 1.5};
		t.fraction = fractions[ri(7)]; t.startsolid = one(3);
		for (k = 0;k < 3;k++) { t.plane.normal[k] = clin_normal(); if (one(3)) t.endpos[k] += rf(20); if (one(200)) t.endpos[k] = rany(); if (one(200)) t.plane.normal[k] = rany(); }
	}
	return t;
}

// in the engine these are in another file: the compiler must not fit them to their callers
#define ELSEWHERE __attribute__((noipa))
static void clin_logtrace(int tag, const vec3_t start, const vec3_t mins, const vec3_t maxs, const vec3_t end, int type, prvm_edict_t *self, int hit, int skip, int skipmat, float extend, int flags)
{
	struct { float v[4][3]; float extend; int type, hit, skip, skipmat, flags; long long self; } r;
	if (clin_quiet) return;
	memset(&r, 0, sizeof(r));
	VectorCopy(start, r.v[0]); if (mins) VectorCopy(mins, r.v[1]); if (maxs) VectorCopy(maxs, r.v[2]); if (end) VectorCopy(end, r.v[3]);
	r.extend = extend; r.type = type; r.hit = hit; r.skip = skip; r.skipmat = skipmat; r.flags = flags; r.self = (long long)(size_t)self;
	put(tag, &r, sizeof(r));
}
ELSEWHERE trace_t CL_TraceBox(const vec3_t start, const vec3_t mins, const vec3_t maxs, const vec3_t end, int type, prvm_edict_t *self, int hit, int skip, int skipmat, float extend, qbool brushmodels, qbool players, int *hitent, qbool csqc)
{
	clin_logtrace(L_TRACEBOX, start, mins, maxs, end, type, self, hit, skip, skipmat, extend, brushmodels | players << 1 | csqc << 2 | (hitent != NULL) << 3);
	return clin_trace(start, mins, maxs, end, hit);
}
ELSEWHERE trace_t CL_TraceLine(const vec3_t start, const vec3_t end, int type, prvm_edict_t *self, int hit, int skip, int skipmat, float extend, qbool brushmodels, qbool players, int *hitent, qbool csqc, qbool surfaces)
{
	static const vec3_t none;
	clin_logtrace(L_TRACELINE, start, NULL, NULL, end, type, self, hit, skip, skipmat, extend, brushmodels | players << 1 | csqc << 2 | (hitent != NULL) << 3 | surfaces << 4);
	return clin_trace(start, none, none, end, hit);
}
ELSEWHERE trace_t CL_TracePoint(const vec3_t start, int type, prvm_edict_t *self, int hit, int skip, int skipmat, qbool brushmodels, qbool players, int *hitent, qbool csqc)
{
	static const vec3_t none; trace_t t;
	clin_logtrace(L_TRACEPOINT, start, NULL, NULL, NULL, type, self, hit, skip, skipmat, 0, brushmodels | players << 1 | csqc << 2 | (hitent != NULL) << 3);
	t = clin_trace(start, none, none, start, SUPERCONTENTS_SOLID);
	t.startsupercontents = clin_liquid(start) | (t.startsolid ? SUPERCONTENTS_SOLID : 0);
	if (clin_chaos && one(clin_chaos)) t.startsupercontents = rnd();
	return t;
}
float CL_SelectTraceLine(const vec3_t start, const vec3_t end, vec3_t impact, vec3_t normal, int *hitent, entity_render_t *ignoreent)
{
	struct { float v[2][3]; long long ignore; } r;
	VectorCopy(start, r.v[0]); VectorCopy(end, r.v[1]); r.ignore = ignoreent ? (char *)ignoreent - (char *)clin_entities : -1;
	put(L_SELECT, &r, sizeof(r));
	VectorSet(impact, rf(4000), rf(4000), rf(4000)); VectorSet(normal, rf(1), rf(1), rf(1)); *hitent = ri(40000);
	return rf(1);
}

// ---- the rest of the engine

static cmd_state_t clin_cmd; static cmd_state_t *clin_cmdp = &clin_cmd;
#define MAX_COMMANDS 128
static struct { const char *name; xcommand_t function; } clin_commands[MAX_COMMANDS]; static int clin_numcommands;
void Cmd_AddCommand(unsigned flags, const char *name, xcommand_t function, const char *description) { clin_commands[clin_numcommands].name = name; clin_commands[clin_numcommands++].function = function; }
static cvar_t *clin_cvars[128]; static float clin_defaults[128]; static int clin_numcvars;
static void clin_setcvar(cvar_t *v, float f)
{
	// as Cvar_UpdateAutoCvar and Cvar_SetQuick_Internal do
	v->value = f; v->integer = (int)f;
}
void Cvar_RegisterVariable(cvar_t *v)
{
	if (v->string) clin_setcvar(v, atof(v->string));
	clin_defaults[clin_numcvars] = v->value; clin_cvars[clin_numcvars++] = v;
}
void V_StopPitchDrift(void) { put(L_DRIFT, "", 0); cl.laststop = cl.time; cl.nodrift = true; cl.pitchvel = 0; }
void V_StartPitchDrift_f(cmd_state_t *cmd) { put(L_STARTDRIFT, "", 0); cl.nodrift = false; }

static int clin_idlemouse;
void IN_Move(void)
{
	put(L_MOVE, &cl.cmd, offsetof(usercmd_t, cursor_screen));
	in_mouse_x = in_mouse_y = 0;
	if (clin_idlemouse ? one(5) : ri(5)) { in_mouse_x = one(3) ? ri(40) - 20 : rf(60); in_mouse_y = one(3) ? ri(40) - 20 : rf(30); }
	if (one(50)) in_mouse_x = rf(20000);
	if (clin_chaos && one(100)) in_mouse_y = rany();
	if (one(3)) { in_windowmouse_x = one(2) ? ri(1921) : rf(3000); in_windowmouse_y = one(2) ? ri(1081) : rf(2000); }
	if (one(20)) { cl.cmd.forwardmove += rf(400); cl.cmd.sidemove += rf(400); } // a joystick
}
qbool CL_VM_InputEvent(int type, float x, float y)
{
	struct { int type; float x, y; } r = {type, x, y};
	put(L_EVENT, &r, sizeof(r));
	// QuakeC may change what the rest of the frame uses
	if (one(20)) cl.sensitivityscale = rf(2);
	if (one(20)) cl.viewangles[ri(3)] = rf(400);
	if (one(30)) cl.csqc_wantsmousemove = !cl.csqc_wantsmousemove;
	if (one(30)) clin_setcvar(&m_accelerate, ri(3));
	if (one(30)) clin_setcvar(&sensitivity, ri(6));
	if (one(30)) { in_mouse_x = rf(10); }
	return false;
}

static int clin_choked;
qbool NetConn_CanSend(netconn_t *conn)
{
	put(L_CANSEND, "", 0);
	conn->outgoing_packetcounter = (conn->outgoing_packetcounter + 1) % NETGRAPH_PACKETS;
	return !(clin_choked && one(clin_choked));
}
int NetConn_SendUnreliableMessage(netconn_t *conn, sizebuf_t *buf, protocolversion_t protocol, int rate, int burstsize, qbool suppress)
{
	static unsigned char b[2048]; int head[6];
	head[0] = conn == &clin_netcon; head[1] = protocol; head[2] = rate; head[3] = burstsize; head[4] = suppress; head[5] = buf->maxsize;
	memcpy(b, head, sizeof(head)); memcpy(b + sizeof(head), buf->data, buf->cursize);
	put(L_PACKET, b, sizeof(head) + buf->cursize);
	conn->message.cursize = 0;
	conn->outgoing_unreliable_sequence++;
	return 0;
}
void CL_DisconnectEx(qbool kicked, const char *reason, ...) { put(L_DISCONNECT, reason, strlen(reason)); clin_netcon.message.overflowed = false; }

// ---- the game

static double clin_servertime; static int clin_framenum, clin_latency, clin_loss;
static int clin_realphysics;

static void clin_command(const char *name, int key)
{
	static char number[16]; static const char *argv[2]; int i;
	argv[0] = name; argv[1] = number; clin_cmd.argc = 1; clin_cmd.null_string = "";
	if (key != INT_MIN) { snprintf(number, sizeof(number), "%d", key); clin_cmd.argc = 2; }
	memcpy((void *)clin_cmd.argv, argv, sizeof(argv));
	for (i = 0;i < clin_numcommands;i++) if (!strcmp(clin_commands[i].name, name)) { clin_commands[i].function(clin_cmdp); return; }
	abort();
}

static void clin_keys(void)
{
	// what a player does most
	static const char *const common[] = {"forward", "back", "moveleft", "moveright", "jump", "attack", "button5", "forward", "moveleft", "moveright", "jump"};
	int n = ri(4) ? ri(2) : ri(5);
	while (n--)
	{
		char name[32]; const char *base = common[ri(11)]; int key = 100 + ri(2);
		if (one(5))
		{
			int c = ri(clin_numcommands); base = clin_commands[c].name;
			if (!strcmp(base, "impulse")) { clin_command(base, ri(260) - 2); continue; }
			if (base[0] != '+' && base[0] != '-') { clin_command(base, ri(12)); continue; }
			base++;
		}
		if (one(40)) key = INT_MIN; else if (one(20)) key = ri(4) - 1;
		snprintf(name, sizeof(name), "%c%s", one(2) ? '+' : '-', base);
		clin_command(name, key);
	}
	if (one(100)) { int i; for (i = 0;i < clin_numcommands;i++) if (clin_commands[i].name[0] == '-') clin_command(clin_commands[i].name, INT_MIN); }
}

static float clin_value(float normal)
{
	switch (ri(clin_chaos ? 12 : 8))
	{
	case 0: return 0; case 1: return 1; case 2: return 2; case 3: return -1; case 4: return normal * (1 + rf(1)); case 5: return rf(1);
	case 8: return rany(); case 9: return 2147483647.0f; case 10: return -2147483648.0f; case 11: return rf(100000);
	default: return normal;
	}
}

static void clin_movestats(void)
{
	// (name, usual value) of all physics settings that servers send
	static const struct { int stat; float value; } stats[] = {
		{STAT_MOVEVARS_AIRACCEL_QW_STRETCHFACTOR, 0.5f}, {STAT_MOVEVARS_AIRCONTROL_PENALTY, 100}, {STAT_MOVEVARS_AIRSPEEDLIMIT_NONQW, 900}, {STAT_MOVEVARS_AIRSTRAFEACCEL_QW, -0.95f},
		{STAT_MOVEVARS_AIRCONTROL_POWER, 2}, {STAT_MOVEVARS_WARSOWBUNNY_AIRFORWARDACCEL, 1.00001f}, {STAT_MOVEVARS_WARSOWBUNNY_ACCEL, 0.1593f}, {STAT_MOVEVARS_WARSOWBUNNY_TOPSPEED, 925},
		{STAT_MOVEVARS_WARSOWBUNNY_TURNACCEL, 9}, {STAT_MOVEVARS_WARSOWBUNNY_BACKTOSIDERATIO, 0.8f}, {STAT_MOVEVARS_AIRSTOPACCELERATE, 3}, {STAT_MOVEVARS_AIRSTRAFEACCELERATE, 18},
		{STAT_MOVEVARS_MAXAIRSTRAFESPEED, 100}, {STAT_MOVEVARS_AIRCONTROL, 100}, {STAT_MOVEVARS_WALLFRICTION, 1}, {STAT_MOVEVARS_FRICTION, 6}, {STAT_MOVEVARS_WATERFRICTION, 6},
		{STAT_MOVEVARS_TICRATE, 0.015625f}, {STAT_MOVEVARS_TIMESCALE, 1}, {STAT_MOVEVARS_GRAVITY, 800}, {STAT_MOVEVARS_STOPSPEED, 100}, {STAT_MOVEVARS_MAXSPEED, 360},
		{STAT_MOVEVARS_SPECTATORMAXSPEED, 360}, {STAT_MOVEVARS_ACCELERATE, 15}, {STAT_MOVEVARS_AIRACCELERATE, 2}, {STAT_MOVEVARS_WATERACCELERATE, 15}, {STAT_MOVEVARS_ENTGRAVITY, 1},
		{STAT_MOVEVARS_JUMPVELOCITY, 260}, {STAT_MOVEVARS_EDGEFRICTION, 1}, {STAT_MOVEVARS_MAXAIRSPEED, 360}, {STAT_MOVEVARS_STEPHEIGHT, 26}, {STAT_MOVEVARS_AIRACCEL_QW, -0.8f},
		{STAT_MOVEVARS_AIRACCEL_SIDEWAYS_FRICTION, 0}};
	int i, all = one(3);
	if (one(8)) { cl.stats[STAT_MOVEVARS_TICRATE] = 0; return; }
	for (i = 0;i < (int)(sizeof(stats) / sizeof(*stats));i++)
		cl.statsf[stats[i].stat] = !all && one(6) ? clin_value(stats[i].value) : stats[i].value;
	// each of the optional kinds of air physics on or off
	if (one(2)) cl.statsf[STAT_MOVEVARS_WARSOWBUNNY_TURNACCEL] = 0;
	if (one(2)) cl.statsf[STAT_MOVEVARS_AIRCONTROL] = 0;
	if (one(2)) cl.statsf[STAT_MOVEVARS_AIRSTRAFEACCEL_QW] = 0;
	if (one(2)) cl.statsf[STAT_MOVEVARS_AIRSPEEDLIMIT_NONQW] = 0;
	if (one(3)) cl.statsf[STAT_MOVEVARS_AIRACCEL_SIDEWAYS_FRICTION] = rf(1);
	if (one(3)) cl.statsf[STAT_MOVEVARS_EDGEFRICTION] = 2;
	if (one(4)) cl.statsf[STAT_MOVEVARS_AIRACCEL_QW] = 1;
	if (one(4)) cl.statsf[STAT_MOVEVARS_AIRACCEL_QW_STRETCHFACTOR] = 0;
	cl.stats[STAT_MOVEFLAGS] = ri(8) | (one(5) ? 0 : (int)MOVEFLAG_VALID);
}

// a packet of the server: what cl_parse.c does with one, as far as it matters here
static void clin_serverframe(void)
{
	entity_t *player = clin_entities + cl.playerentity; unsigned newest = clin_netcon.outgoing_unreliable_sequence; int i;
	cl.mtime[1] = cl.mtime[0]; cl.mtime[0] = clin_servertime;
	cl.last_received_message = host.realtime;
	cl.opt_inputs_since_update = 0; cl.movement_replay = true; cl.onground = false;
	newest -= min(newest, (unsigned)ri(clin_latency + 1));
	if (cls.servermovesequence < newest) cls.servermovesequence = newest;
	if (one(200)) cls.servermovesequence = 0;
	// (the server agrees with the prediction, mostly)
	if (cl.movement_predicted && ri(12)) { VectorCopy(cl.movement_origin, player->state_current.origin); VectorCopy(cl.movement_velocity, cl.mvelocity[0]); }
	if (one(25)) { VectorSet(player->state_current.origin, rf(1000), rf(1000), rf(150) + 60); }
	if (one(25)) { VectorSet(cl.mvelocity[0], rf(800), rf(800), rf(400)); }
	for (i = 0;i < 3;i++) if (!(fabs(player->state_current.origin[i]) < 1500) && !(clin_chaos && one(3))) player->state_current.origin[i] = 30 + rf(50);
	for (i = 0;i < 3;i++) if (!(fabs(cl.mvelocity[0][i]) < 5000) && !(clin_chaos && one(3))) cl.mvelocity[0][i] = 0;
	if (clin_chaos && one(200)) cl.mvelocity[0][ri(3)] = rany();
	if (one(60)) cl.stats[STAT_HEALTH] = one(3) ? 0 : ri(200) - 5;
	if (one(150)) cl.intermission = !cl.intermission;
	if (one(3)) CL_NewFrameReceived(++clin_framenum);
	if (one(4)) { int n = ri(CL_MAX_DOWNLOADACKS + 1); for (i = 0;i < n;i++) { cls.dp_downloadack[i].start = ri(100000) - 10; cls.dp_downloadack[i].size = ri(1400); } }
	if (cls.protocol == PROTOCOL_QUAKEWORLD)
	{
		cl.qw_validsequence = one(4) ? 0 : newest - ri(80);
		clin_netcon.incoming_netgraph[ri(NETGRAPH_PACKETS)].unreliablebytes = one(3) ? NETGRAPH_LOSTPACKET : ri(3) - 2;
	}
	if (one(100)) clin_movestats();
	CL_UpdateMoveVars();
}

static void clin_matrix(matrix4x4_t *m)
{
	int i, j;
	memset(m, 0, sizeof(*m)); m->m[3][3] = 1;
	for (i = 0;i < 3;i++) for (j = 0;j < 4;j++) m->m[i][j] = one(4) ? 0 : rf(j == 3 ? 1000 : 1);
}

// prediction of another entity, as CSQC asks for it
static void clin_csqcmove(void)
{
	static prvm_edict_t *const self[] = {NULL, (prvm_edict_t *)0x1230}; cl_clientmovement_state_t s; int i;
	memset(&s, 0, sizeof(s));
	s.self = self[ri(2)];
	VectorSet(s.origin, rf(1000), rf(1000), rf(150)); VectorSet(s.velocity, rf(800), rf(800), rf(300));
	VectorCopy(cl.playerstandmins, s.mins); VectorCopy(cl.playerstandmaxs, s.maxs);
	if (one(10)) s.velocity[2] = -180; // the limit for jumping out of water
	s.crouched = one(4); s.waterjumptime = one(3) ? rf(2) : 0; s.cmd.canjump = one(2); s.cmd.jump = one(2); s.cmd.crouch = one(4);
	for (i = 0;i < 3;i++) s.cmd.viewangles[i] = one(3) ? 0 : clin_chaos && one(20) ? rany() : rf(360);
	s.cmd.forwardmove = one(3) ? 0 : rf(500); s.cmd.sidemove = one(3) ? 0 : rf(500); s.cmd.upmove = one(2) ? 0 : rf(500);
	s.cmd.frametime = one(10) ? 0.0005 : one(5) ? 0.05 : rf(0.1f);
	CL_ClientMovement_PlayerMove_Frame(&s);
	clin_count[s.onground ? N_GROUND : N_AIR]++; if (s.waterlevel >= 2) clin_count[N_SWIM]++; if (s.waterjumptime > 1.8) clin_count[N_WATERJUMP]++;
	if (s.crouched) clin_count[N_CROUCH]++; if (s.cmd.frametime > 0.0251) clin_count[N_SPLIT]++;
	put(L_STATE, (char *)&s + 8, sizeof(s) - 8);
}

static double clin_frametime(void)
{
	switch (ri(12)) { case 0: return 0; case 1: return 0.0002; case 2: return rf(0.05f) + 0.05; case 3: return 0.25 + rf(0.2f); case 4: return 0.0009; case 5: return 1.0 / 60; default: return clin_realphysics ? 0.004 + rf(0.002f) : 1.0 / (50 + ri(950)); }
}

// chaos: 0 only what can happen in a game, else one in so many traces is nonsense, and some values are NaN or huge
CLIN_API void CLIN(setup)(unsigned long long seed, int protocol, int chaos)
{
	int i; static int registered;
	clin_rng = seed * 2654435761u + 12345; clin_chaos = chaos; clin_loglen = 0;
	if (!registered)
	{
		registered = true;
		CL_InitInput();
		// these three aren't registered by CL_InitInput but by CL_Init
		Cvar_RegisterVariable(&cl_upspeed); Cvar_RegisterVariable(&cl_forwardspeed); Cvar_RegisterVariable(&cl_backspeed); Cvar_RegisterVariable(&cl_sidespeed);
		Cvar_RegisterVariable(&cl_movespeedkey); Cvar_RegisterVariable(&cl_yawspeed); Cvar_RegisterVariable(&cl_pitchspeed); Cvar_RegisterVariable(&cl_anglespeedkey);
#define X(name, v) Cvar_RegisterVariable(&name);
		OTHER_CVARS(X)
#undef X
	}
	for (i = 0;i < clin_numcvars;i++) clin_setcvar(clin_cvars[i], clin_defaults[i]);
	memset(&cl, 0, sizeof(cl)); memset(&cls, 0, sizeof(cls)); memset(&clin_netcon, 0, sizeof(clin_netcon)); memset(clin_entities, 0, sizeof(clin_entities));
	for (i = 0;i < clin_numcommands;i++) if (clin_commands[i].name[0] == '-') clin_command(clin_commands[i].name, INT_MIN);
	IN_BestWeapon_ResetData();
	in_impulse = 0; cl_ignoremousemoves = ri(3); noclip_anglehack = one(4);
	host.realtime = 100 + rf(50); clin_servertime = 10; clin_framenum = 0;
	clin_latency = one(3) ? ri(130) : ri(12); clin_loss = 1 + ri(4); clin_choked = one(2) ? 0 : 2 + ri(8); clin_realphysics = one(2); clin_idlemouse = one(3);
	gamemode = one(3) ? GAME_NORMAL : one(3) ? GAME_NEXUIZ : GAME_XONOTIC;
	key_dest = key_game; key_consoleactive = 0; vid_activewindow = true;
	vid.mode.width = one(2) ? 1920 : 1366; vid.mode.height = 1080;
	cls.netcon = &clin_netcon; cls.protocol = protocol; cls.signon = one(20) ? 3 : SIGNONS; cls.state = ca_connected; cls.proquake_servermod = one(2);
	clin_netcon.outgoing_unreliable_sequence = one(2) ? ri(4) : ri(100000);
	cls.servermovesequence = clin_netcon.outgoing_unreliable_sequence;
	cl.statsf = (float *)cl.stats; cl.entities = clin_entities; cl.playerentity = 1 + ri(3);
	cl.stats[STAT_HEALTH] = 100; cl.stats[STAT_ITEMS] = rnd(); cl.stats[STAT_SHELLS] = ri(3); cl.stats[STAT_CELLS] = ri(3);
	cl.sensitivityscale = 1; cl.viewzoom = one(3) ? 0.3f : 1; cl.time = 10; cl.mtime[0] = 10; cl.mtime[1] = 9.98;
	VectorSet(cl.playerstandmins, -16, -16, -24); VectorSet(cl.playerstandmaxs, 16, 16, 45); VectorSet(cl.playercrouchmins, -16, -16, -24); VectorSet(cl.playercrouchmaxs, 16, 16, 25);
	VectorSet(clin_entities[cl.playerentity].state_current.origin, rf(500), rf(500), 40);
	CLVM_prog->loaded = ri(3) != 0; cl.csqc_wantsmousemove = one(6);
	clin_matrix(&r_refdef.view.matrix); r_refdef.view.frustum_x = 1.2f; r_refdef.view.frustum_y = 0.7f;
	clin_setcvar(&cl_movement, ri(8) != 0);
	if (one(3)) clin_setcvar(&cl_prydoncursor, 1);
	if (one(3)) clin_setcvar(&cl_prydoncursor_notrace, 0);
	if (one(3)) clin_setcvar(&cl_movecliptokeyboard, 1 + ri(2));
	if (one(4)) clin_setcvar(&developer_networkentities, 10);
	if (one(2)) { clin_setcvar(&m_accelerate, 1 + ri(3)); clin_setcvar(&m_accelerate_minspeed, ri(500)); clin_setcvar(&m_accelerate_maxspeed, 500 + ri(5000)); clin_setcvar(&m_accelerate_filter, one(2) ? 0 : 0.1f); }
	if (one(2)) { clin_setcvar(&m_accelerate_power_strength, ri(3)); clin_setcvar(&m_accelerate_power, 1 + ri(3) * 0.5f); clin_setcvar(&m_accelerate_power_senscap, ri(5)); clin_setcvar(&m_accelerate_natural_strength, ri(3)); clin_setcvar(&m_accelerate_natural_accelsenscap, ri(4) * 0.7f); }
	if (one(4)) clin_setcvar(&v_flipped, 1);
	if (one(4)) clin_setcvar(&m_filter, 1);
	clin_setcvar(&cl_netfps, one(2) ? 72 : 60 + ri(300)); clin_setcvar(&cl_netrepeatinput, ri(4));
	clin_movestats(); CL_UpdateMoveVars();
}

CLIN_API void CLIN(frame)(void)
{
	double t = clin_frametime();
	clin_loglen = 0;
	if (clin_chaos && one(100)) t = rf(3);
	cl.realframetime = t; host.realtime += t;
	cl.oldtime = cl.time; cl.time += t;
	if (one(10)) cl.time += rf(0.01f); // time sync
	if (one(200)) cl.time = cl.mtime[0];
	clin_servertime += t;
	clin_keys();
	if (t == 0 && one(2))
	{
		// about when a packet is due, to the last bit
		float due = 1.0f / bound(10.0f, cl_netfps.value, 1000.0f); int n = ri(3);
		if (cl.movevars_ticrate) due = bound(cl.movevars_ticrate * 0.5f, due, cl.movevars_ticrate);
		cl.timesincepacket = due * 0.999f;
		if (n) cl.timesincepacket = nextafterf(cl.timesincepacket, n - 1);
	}
	if (one(clin_chaos ? 5 : 40)) { int i = ri(clin_numcvars); clin_setcvar(clin_cvars[i], one(3) ? clin_defaults[i] : clin_value(clin_defaults[i])); }
	if (one(80)) { key_dest = one(2) ? key_game : key_menu; key_consoleactive = one(3); vid_activewindow = ri(4) != 0; }
	if (one(100)) cl_ignoremousemoves = 2;
	if (one(100)) cl.csqc_wantsmousemove = !cl.csqc_wantsmousemove;
	if (one(50)) { clin_matrix(&r_refdef.view.matrix); r_refdef.view.frustum_x = rf(2); }
	if (one(200)) cls.demoplayback = !cls.demoplayback;
	if (one(200)) cls.demorecording = !cls.demorecording;
	if (one(100)) { cls.signon = one(4) ? 3 : SIGNONS; }
	if (one(300)) cls.netcon = cls.netcon && one(4) ? NULL : &clin_netcon;
	if (one(30)) clin_netcon.message.cursize = ri(100);
	if (one(300)) clin_netcon.message.overflowed = true;
	CL_Input();
	if (ri(3) == 0 && one(clin_loss)) clin_serverframe();
	CL_SendMove();
	CL_ClientMovement_Replay();
	if (cl.movement_predicted) clin_count[N_PREDICTED]++;
	if (one(60)) { matrix4x4_t m; clin_matrix(&m); CL_RotateMoves(&m); }
	if (one(10)) clin_csqcmove();
}

CLIN_API const unsigned char *CLIN(log)(size_t *len) { *len = clin_loglen; return clin_log; }
CLIN_API const unsigned *CLIN(counts)(void) { return clin_count; }

// the state to compare, NULL after the last part. Padding stays 0 and everything is compared bit by bit
CLIN_API const char *CLIN(part)(int i, const void **data, size_t *len)
{
#define SPAN(name, a, b) {name, &cl.a, offsetof(client_state_t, b) - offsetof(client_state_t, a)}
#define VALUE(v) {#v, &v, sizeof(v)}
	static const struct { const char *name; const void *data; size_t len; } parts[] = {
		{"cl.cmd", &cl.cmd, sizeof(cl.cmd)}, {"cl.movecmd", cl.movecmd, sizeof(cl.movecmd)}, SPAN("cl.stats", stats, statsf), SPAN("cl from olditems", olditems, csqc_model_precache),
		SPAN("cl from paused", paused, model_precache), SPAN("cl.latestframenums", latestframenumsposition, entitydatabase), SPAN("cl from playerstandmins", playerstandmins, entities),
		SPAN("cl from timesincepacket", timesincepacket, qw_nails), SPAN("cl from qw_weaponkick", qw_weaponkick, csqc_server2csqcentitynumber),
		VALUE(in_mouse_x), VALUE(in_mouse_y), VALUE(in_impulse), VALUE(cl_ignoremousemoves), VALUE(cls.dp_downloadack), VALUE(cls.servermovesequence),
		{"netcon.message", &clin_netcon.message, sizeof(sizebuf_t)}, VALUE(clin_netcon.outgoing_unreliable_sequence), VALUE(clin_rng), VALUE(in_bestweapon_info),
		VALUE(in_mlook), VALUE(in_klook), VALUE(in_left), VALUE(in_right), VALUE(in_forward), VALUE(in_back), VALUE(in_lookup), VALUE(in_lookdown), VALUE(in_moveleft), VALUE(in_moveright),
		VALUE(in_strafe), VALUE(in_speed), VALUE(in_jump), VALUE(in_attack), VALUE(in_use), VALUE(in_up), VALUE(in_down), VALUE(in_button3), VALUE(in_button4), VALUE(in_button5), VALUE(in_button6),
		VALUE(in_button7), VALUE(in_button8), VALUE(in_button9), VALUE(in_button10), VALUE(in_button11), VALUE(in_button12), VALUE(in_button13), VALUE(in_button14), VALUE(in_button15), VALUE(in_button16),
	};
	if (i >= (int)(sizeof(parts) / sizeof(*parts))) return NULL;
	*data = parts[i].data; *len = parts[i].len;
	return parts[i].name;
}

// CL_UpdateMoveVars, CL_KeyState and the button functions alone, with any values
CLIN_API void CLIN(smalltest)(void)
{
	int i; kbutton_t b; float f;
	clin_loglen = 0;
	b.down[0] = ri(3); b.down[1] = ri(3); b.state = one(4) ? (int)rnd() : ri(8);
	in_forward = b;
	clin_command(one(2) ? "+forward" : "-forward", one(5) ? INT_MIN : ri(4) - 1);
	put(L_STATE, &in_forward, sizeof(in_forward));
	f = CL_KeyState(&in_forward);
	put(L_STATE, &in_forward, sizeof(in_forward)); put(L_STATE, &f, sizeof(f));
	for (i = 0;i < MAX_CL_STATS;i++) cl.statsf[i] = one(3) ? rany() : rf(1000);
	cl.stats[STAT_MOVEFLAGS] = one(2) ? 0 : (int)rnd(); if (one(3)) cl.stats[STAT_MOVEVARS_TICRATE] = 0;
	for (i = 0;i < clin_numcvars;i++) if (one(3)) clin_setcvar(clin_cvars[i], one(4) ? rany() : rf(100));
	gamemode = one(2) ? GAME_NEXUIZ : GAME_XONOTIC; cls.demoplayback = one(4);
	CL_UpdateMoveVars();
}

// ---- speed

// what 0: CL_Input with a moving mouse, 1: predicting 20 moves (with traces that cost next to nothing), 2: a frame with a packet
CLIN_API double CLIN(bench)(int what, int rounds)
{
	struct timespec a, b; int i, j;
	CLIN(setup)(5, PROTOCOL_DARKPLACES7, 0);
	for (i = 0;i < clin_numcvars;i++) clin_setcvar(clin_cvars[i], clin_defaults[i]);
	clin_setcvar(&cl_movement, 1);
	clin_choked = 0; key_dest = key_game; cls.signon = SIGNONS; cls.demoplayback = false; cls.netcon = &clin_netcon; cl.intermission = 0; cl.stats[STAT_HEALTH] = 100; CLVM_prog->loaded = false;
	clin_command("+forward", 5); clin_command("+moveleft", 6);
	clin_quiet = true;
	cl.realframetime = 1.0 / 144;
	clin_netcon.outgoing_unreliable_sequence = 1000; cls.servermovesequence = 1000;
	for (i = 0;i < 20;i++) { cl.time += 1.0 / 72; cl.last_received_message = host.realtime; cl.timesincepacket = 1; CL_SendMove(); }
	clock_gettime(CLOCK_MONOTONIC, &a);
	for (j = 0;j < rounds;j++)
	{
		if (what == 0) CL_Input();
		if (what == 1) { cl.movement_replay = true; CL_ClientMovement_Replay(); }
		if (what == 2) { cl.time += 1.0 / 72; cl.mtime[0] = cl.time; cl.mtime[1] = cl.time - 0.01; cl.timesincepacket = 1; CL_SendMove(); }
	}
	clock_gettime(CLOCK_MONOTONIC, &b);
	clin_quiet = false;
	return ((b.tv_sec - a.tv_sec) * 1e9 + (b.tv_nsec - a.tv_nsec)) / rounds;
}
