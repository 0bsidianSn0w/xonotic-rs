/*
Copyright (C) 2026 xonotic-rs contributors (GPL v2 or later, see difftest/mod.rs)
*/
// The engine around keys.c for tests/keys_diff.rs; compiled twice, see keys.rs. Every call that leaves keys.c goes to
// one log per copy, in order. What the engine would do then (QuakeC binding keys, the menu closing, a frame that
// handles events) happens at random, the same for both copies as long as they make the same calls.

static char keys_out[1 << 22];
static int keys_outlen, keys_quiet, keys_live;
static void keys_put(const char *s, size_t n)
{
	if (keys_quiet)
		return;
	n = min(n, sizeof(keys_out) - keys_outlen);
	memcpy(keys_out + keys_outlen, s, n);
	keys_outlen += n;
}
static void keys_putf(const char *f, ...)
{
	char b[512];
	va_list a;
	if (keys_quiet)
		return;
	va_start(a, f);
	vsnprintf(b, sizeof(b), f, a);
	va_end(a);
	keys_put(b, strlen(b));
}
static void keys_puts(const char *what, const char *s) { keys_put(what, strlen(what)); keys_put(" [", 2); keys_put(s, strlen(s)); keys_put("]\n", 2); }

static unsigned keys_seed, keys_chaos; // 1 in keys_chaos calls does something unexpected, 0: none
static unsigned keys_rnd(unsigned n) { keys_seed = keys_seed * 1103515245 + 12345; return (keys_seed >> 12) % n; }
static qbool keys_surprise(void) { return keys_chaos && !keys_rnd(keys_chaos); }

client_state_t cl;
client_static_t cls;
static cmd_state_t keys_cmd;
cmd_state_t *cmd_local = &keys_cmd;
cvar_state_t cvars_all;
mempool_t *zonemempool, *tempmempool;
gamemode_t gamemode;
cvar_t vid_conheight, con_textsize, developer_insane;
int cl_videoplaying, con_backscroll;

// as in the engine: nothing for 0 bytes, else zeroed
void *_Mem_Alloc(mempool_t *pool, void *old, size_t size, size_t align, const char *file, int line)
{
	if (!size)
		return NULL;
	++keys_live;
	return calloc(1, size);
}
void _Mem_Free(void *p, const char *file, int line) { --keys_live; free(p); }

void Sys_Print(const char *text, size_t n) { keys_put("terminal ", 9); keys_put(text, n); }
static qbool keys_noconsole;
int Sys_CheckParm(const char *p) { return keys_noconsole && !strcmp(p, "-noconsole") ? 3 : 0; }
void Con_Print(const char *s) { keys_puts("print", s); }
static void keys_vprint(const char *what, const char *f, va_list a) { static char b[MAX_INPUTLINE]; vsnprintf(b, sizeof(b), f, a); keys_puts(what, b); }
void Con_Printf(const char *f, ...) { va_list a; va_start(a, f); keys_vprint("print", f, a); va_end(a); }
void Con_DPrintf(const char *f, ...) { va_list a; va_start(a, f); keys_vprint("dprint", f, a); va_end(a); }

void Cbuf_InsertText(cmd_state_t *cmd, const char *s) { keys_puts(cmd == cmd_local ? "insert" : "?", s); }
void Cbuf_AddText(cmd_state_t *cmd, const char *s) { keys_puts(cmd == cmd_local ? "add" : "?", s); }
void CL_ForwardToServer(const char *s) { keys_puts("server", s); }
void Cmd_ExecuteString(cmd_state_t *cmd, const char *s, size_t n, cmd_source_t src, qbool lock)
{
	keys_putf("execute %d %d %d", (int)n, src, lock);
	keys_puts("", s);
	if (keys_surprise())
		Key_SetBinding(97 + keys_rnd(26), keys_rnd(3), "executed");
}

// what tab completion does to a line, in short
int Con_CompleteCommandLine(cmd_state_t *cmd, qbool is_console)
{
	char *line = is_console ? key_line : chat_buffer;
	int pos = is_console ? key_linepos : chat_bufferpos, n = strlen(line);
	keys_putf("complete %d %d\n", is_console, pos);
	if (pos > n || n + 4 >= MAX_INPUTLINE)
		return pos;
	memmove(line + pos + 4, line + pos, n - pos + 1);
	memcpy(line + pos, "cpl ", 4);
	return pos + 4;
}
void Con_ToggleConsole_f(cmd_state_t *cmd) { keys_putf("toggle %d\n", cmd == cmd_local); key_consoleactive ^= KEY_CONSOLEACTIVE_USER; }

static const char *keys_rebind;
qbool CL_VM_InputEvent(int type, float x, float y)
{
	keys_putf("csqc %d %a %a\n", type, x, y);
	if (keys_rebind)
		Key_SetBinding((int)x, 0, keys_rebind);
	if (keys_surprise())
	{
		// (binding the very key again has its own test: the C uses the freed text then)
		int key = 97 + keys_rnd(26);
		if (key != (int)x)
			Key_SetBinding(key, keys_rnd(MAX_BINDMAPS), keys_rnd(3) ? "+qc" : "");
		if (!keys_rnd(3))
			Key_SetBindMap((int)keys_rnd(11) - 2, (int)keys_rnd(11) - 2);
		if (!keys_rnd(6))
			key_dest = (keydest_t)keys_rnd(4);
	}
	return keys_chaos && !keys_rnd(4);
}
static void keys_menu_key(int key, int ascii, qbool down)
{
	keys_putf("menu %d %d %d\n", key, ascii, down);
	if (keys_surprise())
	{
		if (keys_rnd(2))
			Key_SetBinding(key, 0, "+menu");
		key_dest = (keydest_t)keys_rnd(4);
	}
}
static void keys_menu_toggle(int mode) { keys_putf("togglemenu %d\n", mode); key_dest = key_dest == key_menu ? key_game : key_menu; }
void (*MR_KeyEvent)(int key, int ascii, qbool down) = keys_menu_key;
void (*MR_ToggleMenu)(int mode) = keys_menu_toggle;
void CL_Video_KeyEvent(int key, int ascii, qbool down) { keys_putf("video %d %d %d\n", key, ascii, down); if (keys_surprise()) cl_videoplaying = 0; }
void CL_UpdateScreen(void)
{
	keys_putf("screen\n");
	if (keys_surprise())
		Key_Event(97 + keys_rnd(26), 97 + keys_rnd(26), keys_rnd(2));
}

static const char *keys_cvars[][2] = {{"con_textsize", "8"}, {"sensitivity", "3.5"}, {"name", "^1some ^xf80\"player\""}, {"empty", ""}, {"long", NULL}, {"a", "b"}};
const char *Cvar_VariableString(cvar_state_t *cvars, const char *name, unsigned flags)
{
	static char big[9001];
	keys_putf("cvar %d %u", cvars == &cvars_all, flags);
	keys_puts("", name);
	for (int i = 0; i < 6; i++)
		if (!strcmp(name, keys_cvars[i][0]))
			return keys_cvars[i][1] ? keys_cvars[i][1] : (const char *)memset(big, 'L', 9000);
	return "";
}
const char *Cvar_VariableDefString(cvar_state_t *cvars, const char *name, unsigned flags) { keys_putf("def %d %u %s\n", cvars == &cvars_all, flags, name); return "8"; }
void Cvar_SetValueQuick(cvar_t *v, float f) { keys_putf("set %d %a\n", v == &con_textsize, f); v->value = f; v->integer = (int)f; }
void Cvar_RegisterVariable(cvar_t *v) { keys_putf("register %s %s %d\n", v->name, v->string, v->flags); }
static struct { const char *name; xcommand_t f; } keys_commands[16];
static int keys_ncommands;
void Cmd_AddCommand(unsigned flags, const char *name, xcommand_t f, const char *description)
{
	keys_putf("command %u %s", flags, name);
	keys_puts("", description);
	keys_commands[keys_ncommands].name = name;
	keys_commands[keys_ncommands++].f = f;
}

// one file to read and one that is written
static const char *keys_in;
static size_t keys_insize, keys_inpos;
static char keys_file[1 << 25];
static size_t keys_filesize;
static int keys_write(const void *data, size_t n)
{
	n = min(n, sizeof(keys_file) - keys_filesize);
	memcpy(keys_file + keys_filesize, data, n);
	keys_filesize += n;
	return n;
}
qfile_t *FS_OpenRealFile(const char *path, const char *mode, qbool quiet)
{
	keys_putf("open %s %s %d\n", path, mode, quiet);
	if (!keys_in)
		return NULL;
	if (mode[0] == 'r')
		keys_inpos = 0;
	else
		keys_filesize = 0;
	return (qfile_t *)&keys_in;
}
int FS_Close(qfile_t *f) { keys_putf("close\n"); return 0; }
fs_offset_t FS_Read(qfile_t *f, void *to, size_t n)
{
	n = min(n, keys_insize - keys_inpos);
	memcpy(to, keys_in + keys_inpos, n);
	keys_inpos += n;
	return n;
}
int FS_Getc(qfile_t *f) { unsigned char c; return FS_Read(f, &c, 1) == 1 ? c : -1; }
fs_offset_t FS_Write(qfile_t *f, const void *data, size_t n) { return keys_write(data, n); }
int FS_Printf(qfile_t *f, const char *format, ...) { int r; va_list a; va_start(a, format); r = FS_VPrintf(f, format, a); va_end(a); return r; }

static const char *keys_clipboard; // SDL's
static char *keys_sdl_clipboard(void) { char *s; if (!keys_clipboard) return NULL; s = malloc(strlen(keys_clipboard) + 1); memcpy(s, keys_clipboard, strlen(keys_clipboard) + 1); return s; }
#define SDL_GetClipboardText keys_sdl_clipboard
#define SDL_free free

//==== what the test calls

typedef struct keys_config_s
{
	double time;
	int textsize, conheight, closeontoggle, insane, video, omnicide, noconsole, connected, chaos, seed;
}
keys_config_t;
void keys_test_config(const keys_config_t *c)
{
	cl.time = c->time;
	con_textsize.integer = c->textsize;
	vid_conheight.integer = c->conheight;
	con_closeontoggleconsole.integer = c->closeontoggle;
	developer_insane.integer = c->insane;
	cl_videoplaying = c->video;
	gamemode = c->omnicide ? GAME_BLOODOMNICIDE : GAME_XONOTIC;
	keys_noconsole = c->noconsole;
	cls.state = c->connected ? ca_connected : ca_disconnected;
	keys_chaos = c->chaos;
	keys_seed = c->seed;
}
void keys_test_quiet(int q) { keys_quiet = q; }
void keys_test_mode(int dest, int active, int mode) { key_dest = (keydest_t)dest; key_consoleactive = active; chat_mode = mode; }
void keys_test_rebind(const char *s) { keys_rebind = s; }
void keys_test_clipboard(const char *s) { keys_clipboard = s; }
void keys_test_line(int chat, const char *s, int pos)
{
	size_t n = strlen(s);
	memcpy(chat ? chat_buffer : key_line, s, n + 1);
	*(chat ? &chat_bufferpos : &key_linepos) = pos;
}
void keys_test_infile(const char *s, size_t n) { keys_in = s; keys_insize = n; }
// (the engine starts once, so Key_Init leaves this as it was: nothing found)
void keys_test_init(void) { keys_ncommands = 0; history_matchfound = false; Key_Init(); }
void keys_test_shutdown(void) { Key_Shutdown(); }
void keys_test_event(int key, int ascii, int down) { Key_Event(key, ascii, down); }
void keys_test_block(int on) { if (on) Key_EventQueue_Block(); else Key_EventQueue_Unblock(); }
void keys_test_release(void) { Key_ReleaseAll(); }
void keys_test_command(int argc, const char *const *argv)
{
	keys_cmd.null_string = "";
	keys_cmd.argc = argc;
	for (int i = 0; i < argc; i++)
		keys_cmd.argv[i] = argv[i];
	for (int i = 0; i < keys_ncommands; i++)
		if (!strcmp(keys_commands[i].name, argv[0]))
			keys_commands[i].f(&keys_cmd);
}
int keys_test_bind(int key, int map, const char *s) { return Key_SetBinding(key, map, s); }
const char *keys_test_getbind(int key, int map) { return Key_GetBind(key, map); }
void keys_test_find(const char *s, int *keys, int n, int map) { Key_FindKeysForCommand(s, keys, n, map); }
int keys_test_setmaps(int fg, int bg) { return Key_SetBindMap(fg, bg); }
const char *keys_test_tostring(int key, char *buf, size_t n) { return Key_KeynumToString(key, buf, n); }
int keys_test_fromstring(const char *s) { return Key_StringToKeynum(s); }
void keys_test_write(void) { keys_filesize = 0; Key_WriteBindings((qfile_t *)&keys_in); }
const char *keys_test_file(size_t *n) { *n = keys_filesize; return keys_file; }
const char *keys_test_log(size_t *n) { *n = keys_outlen; keys_outlen = 0; return keys_out; }
typedef struct keys_state_s
{
	const char *text[4];
	int n[16];
}
keys_state_t;
void keys_test_state(keys_state_t *s)
{
	int fg, bg;
	Key_GetBindMap(&fg, &bg);
	s->text[0] = key_line;
	s->text[1] = chat_buffer;
	s->text[2] = history_savedline;
	s->text[3] = history_searchstring;
	int n[16] = {key_linepos, chat_bufferpos, key_insert, key_dest, key_consoleactive, chat_mode, history_line, history_matchfound, history.lines_first, history.lines_count, con_backscroll, con_textsize.integer, fg, bg, keys_live, cl_videoplaying};
	memcpy(s->n, n, sizeof(n));
}
#ifndef XRS_RUST
const unsigned char *keys_test_down(void) { return keydown; }
#endif
