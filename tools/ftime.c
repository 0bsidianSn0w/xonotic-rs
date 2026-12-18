// ftime.so (LD_PRELOAD): per-frame log, FTIME=<out file>
// FTIME_NOGPU=1: no GPU timer queries (gpu_ms = -1), so the logger adds no GL work to the frames it measures
// one line per presented frame: t_swap_start(s, CLOCK_MONOTONIC) swap_ms gpu_ms
//   frame interval = difference of consecutive t_swap_start
//   swap_ms  = time blocked inside SDL_GL_SwapWindow (driver throttling: GPU or driver thread is behind)
//   gpu_ms   = GPU time of everything submitted between two swaps (GL_TIME_ELAPSED), -1 if not available
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <stdint.h>
#define MAXF 2000000
#define NQ 16
typedef void (*genq_t)(int, unsigned *);
typedef void (*q1_t)(unsigned, unsigned);
typedef void (*q2_t)(unsigned);
typedef void (*getu_t)(unsigned, unsigned, unsigned *);
typedef void (*get64_t)(unsigned, unsigned, uint64_t *);
static double *T; static float *S, *G; static int n;
static void *(*gpa)(const char *);
static genq_t genq; static q1_t beginq; static q2_t endq; static getu_t getu; static get64_t get64;
static unsigned q[NQ]; static int qframe[NQ]; static int head, tail, active;
static double now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec + t.tv_nsec * 1e-9; }
static void out(void)
{
	FILE *f = fopen(getenv("FTIME"), "w"); if (!f) return;
	for (int i = 0; i < n; i++) fprintf(f, "%.7f %.4f %.4f\n", T[i], S[i], G[i]);
	fclose(f);
}
static void collect(int block)
{
	while (tail != head) {
		unsigned av = 0; int s = tail % NQ;
		if (!block || head - tail < NQ - 2) { getu(q[s], 0x8867 /*RESULT_AVAILABLE*/, &av); if (!av) break; }
		uint64_t v; get64(q[s], 0x8866 /*RESULT*/, &v);
		if (qframe[s] < MAXF) G[qframe[s]] = v * 1e-6f;
		tail++;
	}
}
void SDL_GL_SwapWindow(void *w)
{
	static void (*r)(void *);
	if (!r) {
		r = dlsym(RTLD_NEXT, "SDL_GL_SwapWindow"); gpa = dlsym(RTLD_DEFAULT, "SDL_GL_GetProcAddress");
		T = malloc(MAXF * 8); S = malloc(MAXF * 4); G = malloc(MAXF * 4); atexit(out);
		genq = (genq_t)gpa("glGenQueries"); beginq = (q1_t)gpa("glBeginQuery"); endq = (q2_t)gpa("glEndQuery");
		getu = (getu_t)gpa("glGetQueryObjectuiv"); get64 = (get64_t)gpa("glGetQueryObjectui64v");
		if (genq && beginq && endq && getu && get64 && !getenv("FTIME_NOGPU")) genq(NQ, q); else genq = 0; // FTIME_NOGPU: no GPU timer queries
	}
	if (genq && active) { endq(0x88BF /*TIME_ELAPSED*/); active = 0; collect(1); }
	double a = now(); r(w); double b = now();
	if (n < MAXF) { T[n] = a; S[n] = (b - a) * 1000; G[n] = -1; }
	if (genq) { int s = head % NQ; qframe[s] = n; beginq(0x88BF, q[s]); head++; active = 1; }
	n++;
}
