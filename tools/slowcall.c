// slowcall.so: LD_PRELOAD logger of blocking calls that take longer than SLOWCALL_US (default 1000) microseconds.
// Log lines (SLOWCALL file): <start CLOCK_MONOTONIC s> <duration ms> <tid> <call> <arg> <extra> [backtrace]
// extra: buffer size for amdgpu GEM_CREATE. SLOWCALL_BT=1 adds the callers as file+offset (addr2line -f -e).
// Covers ioctl (DRM: GPU waits, buffer allocation), syscall() (futex), poll, sched_yield, nanosleep,
// clock_nanosleep, read, mmap. Build: gcc -shared -fPIC -O2 -o tools/slowcall.so tools/slowcall.c -ldl
#define _GNU_SOURCE
#include <dlfcn.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <poll.h>
#include <sched.h>
#include <unistd.h>
#include <pthread.h>
#include <sys/syscall.h>
#include <sys/mman.h>
#include <execinfo.h>
#include <stdint.h>

static FILE *out;
static long threshold_ns = 1000000;
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;

static double now(void)
{
	struct timespec t;
	clock_gettime(CLOCK_MONOTONIC, &t);
	return t.tv_sec + t.tv_nsec * 1e-9;
}

__attribute__((constructor)) static void init(void)
{
	const char *f = getenv("SLOWCALL"), *us = getenv("SLOWCALL_US");
	out = fopen(f ? f : "slowcall.txt", "w");
	if (us)
		threshold_ns = atol(us) * 1000;
}

static long (*real_syscall)(long, ...);

/// SLOWCALL_BT=1: also the caller chain (backtrace() addresses, resolve with addr2line or sym.py)
static void report2(double t0, const char *call, unsigned long arg, unsigned long extra)
{
	double d = now() - t0;
	void *bt[24];
	int n = 0, i;
	if (d * 1e9 < threshold_ns || !out)
		return;
	if (getenv("SLOWCALL_BT"))
		n = backtrace(bt, 24);
	pthread_mutex_lock(&lock);
	fprintf(out, "%.7f %.3f %ld %s %lx %lu", t0, d * 1e3, real_syscall ? real_syscall(SYS_gettid) : 0L, call, arg, extra);
	for (i = 1; i < n; i++)
	{
		Dl_info di;
		if (dladdr(bt[i], &di) && di.dli_fname)
		{
			const char *b = strrchr(di.dli_fname, '/');
			fprintf(out, " %s+%lx", b ? b + 1 : di.dli_fname, (unsigned long)((uintptr_t)bt[i] - (uintptr_t)di.dli_fbase));
		}
		else
			fprintf(out, " %lx", (unsigned long)(uintptr_t)bt[i]);
	}
	fputc('\n', out);
	fflush(out);
	pthread_mutex_unlock(&lock);
}
#define report(t0, call, arg) report2(t0, call, arg, 0)

#define REAL(name) static __typeof__(name) *real; if (!real) real = (__typeof__(name) *)dlsym(RTLD_NEXT, #name)

int ioctl(int fd, unsigned long req, ...)
{
	va_list ap;
	void *arg;
	double t0;
	int r;
	static int (*real)(int, unsigned long, ...);
	if (!real)
		real = (int (*)(int, unsigned long, ...))dlsym(RTLD_NEXT, "ioctl");
	va_start(ap, req);
	arg = va_arg(ap, void *);
	va_end(ap);
	t0 = now();
	r = real(fd, req, arg);
	// amdgpu GEM_CREATE: bo_size is the first field of the argument
	report2(t0, "ioctl", req, req == 0xc0206440 && arg ? *(unsigned long *)arg : 0);
	return r;
}

long syscall(long n, ...)
{
	va_list ap;
	long a[6];
	double t0;
	long r;
	int i;
	long (*real)(long, ...);
	if (!real_syscall)
		real_syscall = (long (*)(long, ...))dlsym(RTLD_NEXT, "syscall");
	real = real_syscall;
	va_start(ap, n);
	for (i = 0; i < 6; i++)
		a[i] = va_arg(ap, long);
	va_end(ap);
	t0 = now();
	r = real(n, a[0], a[1], a[2], a[3], a[4], a[5]);
	report(t0, "syscall", n);
	return r;
}

int poll(struct pollfd *f, nfds_t n, int timeout)
{
	REAL(poll);
	double t0 = now();
	int r = real(f, n, timeout);
	report(t0, "poll", timeout);
	return r;
}

int sched_yield(void)
{
	REAL(sched_yield);
	double t0 = now();
	int r = real();
	report(t0, "sched_yield", 0);
	return r;
}

int nanosleep(const struct timespec *a, struct timespec *b)
{
	REAL(nanosleep);
	double t0 = now();
	int r = real(a, b);
	report(t0, "nanosleep", 0);
	return r;
}

int clock_nanosleep(clockid_t c, int fl, const struct timespec *a, struct timespec *b)
{
	REAL(clock_nanosleep);
	double t0 = now();
	int r = real(c, fl, a, b);
	report(t0, "clock_nanosleep", 0);
	return r;
}

ssize_t read(int fd, void *buf, size_t n)
{
	REAL(read);
	double t0 = now();
	ssize_t r = real(fd, buf, n);
	report(t0, "read", n);
	return r;
}

void *mmap(void *a, size_t len, int prot, int fl, int fd, off_t off)
{
	REAL(mmap);
	double t0 = now();
	void *r = real(a, len, prot, fl, fd, off);
	report(t0, "mmap", len);
	return r;
}
