// gltime.so: LD_PRELOAD tool. Times every GL function the engine gets through SDL_GL_GetProcAddress, on the
// calling thread, and writes "total_ms calls avg_us name" lines sorted by total time to $GLTIME at exit.
// Calls that block (driver syncs, waits for Mesa's GL thread) stand out by their average time.
// GLTIME_LAST=n: only the last n presented frames count (e.g. the timedemo's frame count); needs two passes,
// the first prints the total number of frames presented to stderr.
// Assumes GL is called from one thread at a time and never re-entered (true for DarkPlaces).
// Build: gcc -shared -fPIC -O2 -o tools/gltime.so tools/gltime.c -ldl
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>

#define MAXFN 4096
#define MAXDEPTH 64

__attribute__((visibility("hidden"))) void *gt_real[MAXFN];            // real function per stub index
__attribute__((visibility("hidden"))) uint64_t gt_cycles[MAXFN], gt_calls[MAXFN], gt_arg3[MAXFN]; // arg3: sum of 3rd arguments (the size for glBufferSubData)
static char *gt_name[MAXFN];
static int gt_n;
struct gt_frame { void *ret; uint64_t t0; uint64_t idx; };
__attribute__((visibility("hidden"))) struct gt_frame gt_stack[MAXDEPTH];
__attribute__((visibility("hidden"))) uint64_t gt_depth;
static unsigned char *gt_code;

// common entry: r11 = stub index. Saves the caller's return address on the shadow stack, replaces it with
// gt_return, and jumps to the real function with all argument registers and stack arguments untouched.
__asm__(
	".text\n.globl gt_enter\n.hidden gt_enter\ngt_enter:\n"
	"  mov %rdx, %r10\n"
	"  lea gt_arg3(%rip), %rax\n"
	"  add %rdx, (%rax,%r11,8)\n"
	"  rdtsc\n"
	"  shl $32, %rdx\n"
	"  or %rdx, %rax\n"                       // rax = t0
	"  mov gt_depth(%rip), %rdx\n"
	"  imul $24, %rdx, %rdx\n"
	"  push %rcx\n"
	"  lea gt_stack(%rip), %rcx\n"
	"  add %rcx, %rdx\n"                      // rdx = &gt_stack[depth]
	"  pop %rcx\n"
	"  mov %rax, 8(%rdx)\n"
	"  mov %r11, 16(%rdx)\n"
	"  mov (%rsp), %rax\n"
	"  mov %rax, (%rdx)\n"
	"  incq gt_depth(%rip)\n"
	"  lea gt_return(%rip), %rax\n"
	"  mov %rax, (%rsp)\n"
	"  lea gt_real(%rip), %rax\n"
	"  mov (%rax,%r11,8), %r11\n"
	"  mov %r10, %rdx\n"
	"  jmp *%r11\n"
	// back from the real function: rax/rdx may hold the result, xmm0 too (untouched here)
	".globl gt_return\n.hidden gt_return\ngt_return:\n"
	"  sub $8, %rsp\n"                        // room for the original return address
	"  mov %rax, %r10\n"
	"  mov %rdx, %r11\n"
	"  rdtsc\n"
	"  shl $32, %rdx\n"
	"  or %rdx, %rax\n"                       // rax = t1
	"  decq gt_depth(%rip)\n"
	"  mov gt_depth(%rip), %rdx\n"
	"  imul $24, %rdx, %rdx\n"
	"  push %rcx\n"
	"  lea gt_stack(%rip), %rcx\n"
	"  add %rcx, %rdx\n"
	"  sub 8(%rdx), %rax\n"                   // rax = t1 - t0
	"  mov 16(%rdx), %rcx\n"                  // rcx = idx
	"  push %rdx\n"
	"  lea gt_cycles(%rip), %rdx\n"
	"  add %rax, (%rdx,%rcx,8)\n"
	"  lea gt_calls(%rip), %rdx\n"
	"  incq (%rdx,%rcx,8)\n"
	"  pop %rdx\n"
	"  mov (%rdx), %rax\n"
	"  pop %rcx\n"
	"  mov %rax, (%rsp)\n"                    // return to the original caller
	"  mov %r10, %rax\n"
	"  mov %r11, %rdx\n"
	"  ret\n");
void gt_enter(void);

static double gt_tsc_ghz;
static struct timespec gt_ts0;
static uint64_t gt_tsc0;

static uint64_t rdtsc(void)
{
	uint32_t lo, hi;
	__asm__ volatile("rdtsc" : "=a"(lo), "=d"(hi));
	return ((uint64_t)hi << 32) | lo;
}

static uint64_t gt_swaps;
static uint64_t *gt_snap_cycles, *gt_snap_calls, *gt_snap_arg3; // counters at the start of the measured window
static long gt_from = -1;

void SDL_GL_SwapWindow(void *window)
{
	static void (*real)(void *);
	if (!real)
	{
		const char *last = getenv("GLTIME_LAST"), *total = getenv("GLTIME_TOTAL");
		real = (void (*)(void *))dlsym(RTLD_NEXT, "SDL_GL_SwapWindow");
		if (last && total)
			gt_from = atol(total) - atol(last);
	}
	real(window);
	if ((long)gt_swaps == gt_from)
	{
		gt_snap_cycles = malloc(sizeof(gt_cycles));
		gt_snap_calls = malloc(sizeof(gt_calls));
		memcpy(gt_snap_cycles, gt_cycles, sizeof(gt_cycles));
		memcpy(gt_snap_calls, gt_calls, sizeof(gt_calls));
		gt_snap_arg3 = malloc(sizeof(gt_arg3));
		memcpy(gt_snap_arg3, gt_arg3, sizeof(gt_arg3));
	}
	gt_swaps++;
}

static int cmp(const void *a, const void *b)
{
	uint64_t x = gt_cycles[*(const int *)a], y = gt_cycles[*(const int *)b];
	return x < y ? 1 : x > y ? -1 : 0;
}

__attribute__((destructor)) static void gt_dump(void)
{
	struct timespec ts;
	int i, *order;
	FILE *f;
	const char *path = getenv("GLTIME");
	clock_gettime(CLOCK_MONOTONIC, &ts);
	gt_tsc_ghz = (rdtsc() - gt_tsc0) / ((ts.tv_sec - gt_ts0.tv_sec) * 1e9 + (ts.tv_nsec - gt_ts0.tv_nsec));
	fprintf(stderr, "gltime: %lu frames presented\n", (unsigned long)gt_swaps);
	if (!path || !(f = fopen(path, "w")))
		return;
	if (gt_snap_cycles)
		for (i = 0; i < MAXFN; i++)
		{
			gt_cycles[i] -= gt_snap_cycles[i];
			gt_calls[i] -= gt_snap_calls[i];
			gt_arg3[i] -= gt_snap_arg3[i];
		}
	fprintf(f, "# %s, ms total / calls / us per call\n", gt_snap_cycles ? "measured window only" : "whole run");
	order = malloc(sizeof(int) * (gt_n + 1));
	for (i = 0; i < gt_n; i++)
		order[i] = i;
	qsort(order, gt_n, sizeof(int), cmp);
	for (i = 0; i < gt_n; i++)
	{
		int k = order[i];
		if (!gt_calls[k])
			continue;
		fprintf(f, "%10.2f %10lu %9.3f %s %.0f\n", gt_cycles[k] / gt_tsc_ghz / 1e6, (unsigned long)gt_calls[k],
			gt_cycles[k] / gt_tsc_ghz / 1e3 / gt_calls[k], gt_name[k], (double)gt_arg3[k] / gt_calls[k]);
	}
	fclose(f);
}

void *SDL_GL_GetProcAddress(const char *name)
{
	static void *(*real)(const char *);
	void *p;
	unsigned char *s;
	if (!real)
	{
		real = (void *(*)(const char *))dlsym(RTLD_NEXT, "SDL_GL_GetProcAddress");
		gt_code = mmap(NULL, MAXFN * 32, PROT_READ | PROT_WRITE | PROT_EXEC, MAP_PRIVATE | MAP_ANONYMOUS, -1, 0);
		clock_gettime(CLOCK_MONOTONIC, &gt_ts0);
		gt_tsc0 = rdtsc();
	}
	p = real(name);
	if (!p || gt_n >= MAXFN || gt_code == MAP_FAILED)
		return p;
	// stub: mov r11d, imm32 ; jmp [rip+0] ; .quad gt_enter
	s = gt_code + gt_n * 32;
	{
		void *target = (void *)gt_enter;
		s[0] = 0x41; s[1] = 0xbb; memcpy(s + 2, &gt_n, 4);
		s[6] = 0xff; s[7] = 0x25; memset(s + 8, 0, 4);
		memcpy(s + 12, &target, 8);
	}
	gt_real[gt_n] = p;
	gt_name[gt_n] = strdup(name);
	gt_n++;
	return s;
}
