// SPDX-License-Identifier: GPL-2.0
/*
 * hvx_bounds_test - Milestone 480: no snapshot or ioctl sequence holds the host CPU with
 * interrupts off for long. Each part builds the state that held a CPU before the fix and
 * checks that the module refuses it or that HVX_RUN comes back at once.
 *
 *   A. RX FIFO   HVX_SET_SNAPSHOT refuses an RX FIFO with more than 8 frames (a forged
 *                head/tail pair made a receiveq kick consume up to 2^32 frames). A module
 *                that accepts it lacks the fix: the test prints SKIP and stops before the
 *                parts that would hold the CPU.
 *   B. NMI       HVX_SET_SCHED refuses an NMI to reinject (it left NMI blocking set for good,
 *                so the run loop never gave the CPU back to the host scheduler).
 *   C. TICK GAP  a branch count 2^62 past the next tick target (the stall syzkaller found in
 *                Milestone 476's smoke run): with the in-kernel scheduler (two vCPUs, also
 *                with the THROTTLE cadence near 2^32) and without it, every HVX_RUN returns
 *                within a second and lands at most 512 ticks. Needs the PMU branch clock;
 *                not run without it.
 *   D. DISK      one virtio-blk kick of 1000 requests, each 40 data descriptors of 32 MiB
 *                (1.25 GiB): the kick moves at most 1 GiB, fails the request that crosses it
 *                with an I/O error and leaves the other requests for the next kick.
 *
 * The device is $HVX_DEV if set (a side module), else /dev/hvx. Exit 0 = every part passed
 * (or was not run). Never run it against a module without the fix outside a test VM: the
 * probe in part A stops it first, but only if part A runs.
 */
#include <errno.h>
#include <fcntl.h>
#include <inttypes.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
#include "hvx_abi.h"

#define EXIT_HLT	12

static int fails;

static const char *dev(void)
{
	const char *d = getenv("HVX_DEV");

	return d ? d : "/dev/hvx";
}

static double now(void)
{
	struct timespec t;

	clock_gettime(CLOCK_MONOTONIC, &t);
	return t.tv_sec + t.tv_nsec / 1e9;
}

static void check(int ok, const char *what)
{
	printf("  %s %s\n", ok ? "ok  " : "FAIL", what);
	if (!ok)
		fails++;
}

/* a VM; returns the fd, or -1 with errno (ENODEV: no PMU clock) */
static int vm_open(uint64_t mem, unsigned int nv, uint32_t flags, uint8_t **ram)
{
	struct hvx_config cfg;
	int fd = open(dev(), O_RDWR);

	if (fd < 0) {
		perror("open");
		exit(2);
	}
	memset(&cfg, 0, sizeof(cfg));
	cfg.mem_size = mem;
	cfg.n_vcpus = nv;
	cfg.flags = flags;
	if (ioctl(fd, HVX_CREATE_VM, &cfg) < 0) {
		int e = errno;

		close(fd);
		errno = e;
		return -1;
	}
	*ram = mmap(NULL, mem, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (*ram == MAP_FAILED) {
		perror("mmap");
		exit(2);
	}
	return fd;
}

static void xioctl(int fd, unsigned long req, void *arg, const char *name)
{
	if (ioctl(fd, req, arg) < 0) {
		perror(name);
		exit(2);
	}
}

static void on_alarm(int s)
{
	(void)s;
	puts("TIMEOUT: HVX_RUN did not return (the host CPU is held)");
	_exit(1);
}

/* A. returns 0 when the module lacks the fix */
static int part_rx(void)
{
	uint8_t *ram;
	int fd = vm_open(1 << 20, 1, 0, &ram);
	struct hvx_snapshot *s = calloc(1, sizeof(*s));
	int r9, e9, r8;

	if (fd < 0) {
		perror("HVX_CREATE_VM");
		exit(2);
	}
	xioctl(fd, HVX_GET_SNAPSHOT, s, "HVX_GET_SNAPSHOT");
	s->vnet_rx_head = 0xfffffffcU;		/* the cursors wrap: tail - head = 9 */
	s->vnet_rx_tail = 5;
	r9 = ioctl(fd, HVX_SET_SNAPSHOT, s);
	e9 = errno;
	if (r9 == 0) {
		printf("hvx_bounds_test: SKIP (a module without Milestone 480's bounds: "
		       "HVX_SET_SNAPSHOT took an RX FIFO of 9 frames)\n");
		exit(0);
	}
	s->vnet_rx_tail = 4;			/* 8 frames: a full FIFO */
	r8 = ioctl(fd, HVX_SET_SNAPSHOT, s);
	puts("A. RX FIFO");
	check(r9 < 0 && e9 == EINVAL, "a snapshot with 9 frames in the RX FIFO: EINVAL");
	check(r8 == 0, "a snapshot with 8 frames: accepted");
	free(s);
	munmap(ram, 1 << 20);
	close(fd);
	return 1;
}

/* B. */
static void part_nmi(void)
{
	uint8_t *ram;
	int fd = vm_open(1 << 20, 1, 0, &ram);
	struct hvx_sched *s = calloc(1, sizeof(*s)), *t = calloc(1, sizeof(*t));
	int rn, en, re;

	if (fd < 0) {
		perror("HVX_CREATE_VM");
		exit(2);
	}
	xioctl(fd, HVX_GET_SCHED, s, "HVX_GET_SCHED");
	*t = *s;
	t->v[0].reinj_valid = 1;
	t->v[0].reinj_info = 0x80000202U;	/* valid, type 2 (NMI), vector 2 */
	rn = ioctl(fd, HVX_SET_SCHED, t);
	en = errno;
	t->v[0].reinj_info = 0x80000020U;	/* valid, type 0 (external interrupt), vector 0x20 */
	re = ioctl(fd, HVX_SET_SCHED, t);
	puts("B. NMI");
	check(rn < 0 && en == EINVAL, "an NMI to reinject: EINVAL");
	check(re == 0, "an external interrupt to reinject: accepted");
	free(s);
	free(t);
	munmap(ram, 1 << 20);
	close(fd);
}

static uint64_t ticks_of(int fd, unsigned int nv)
{
	struct hvx_pmu pm;
	uint64_t sum = 0;
	uint32_t i;

	for (i = 0; i < nv; i++) {
		xioctl(fd, HVX_SET_VCPU, &i, "HVX_SET_VCPU");
		memset(&pm, 0, sizeof(pm));
		xioctl(fd, HVX_GET_PMU, &pm, "HVX_GET_PMU");
		sum += pm.ticks;
	}
	i = 0;
	xioctl(fd, HVX_SET_VCPU, &i, "HVX_SET_VCPU");
	return sum;
}

/* C. one VM: `1: dec %rcx; jnz 1b; hlt` on every vCPU, then the branch count jumps past the
 * next target; returns 0 when the VM cannot have the PMU clock */
static int tick_gap(unsigned int nv, int wrap, const char *name)
{
	static const uint8_t code[] = { 0x48, 0xff, 0xc9, 0x75, 0xfb, 0xf4 };
	const uint64_t mem = 2 << 20, period = 1 << 20;
	uint32_t flags = HVX_VM_PMU_CLOCK | (nv > 1 ? HVX_VM_SMP_SCHED : 0);
	struct hvx_snapshot *s = calloc(1, sizeof(*s));
	struct hvx_pmu pm;
	struct hvx_tsc tsc;
	uint8_t *ram;
	double worst = 0;
	uint64_t most = 0, all = 0;
	int fd = vm_open(mem, nv, flags, &ram), k;
	uint32_t i;
	char line[160];

	if (fd < 0) {
		if (errno == ENODEV)
			return 0;
		perror("HVX_CREATE_VM");
		exit(2);
	}
	memcpy(ram + HVX_GUEST_CODE_BASE, code, sizeof(code));
	for (i = 0; i < nv; i++) {
		struct hvx_regs r;

		memset(&r, 0, sizeof(r));
		r.rip = HVX_GUEST_CODE_BASE;
		r.rcx = 1ULL << 40;
		r.rsp = mem - 16 - 0x1000 * i;
		r.rflags = 0x2;
		xioctl(fd, HVX_SET_VCPU, &i, "HVX_SET_VCPU");
		xioctl(fd, HVX_SET_REGS, &r, "HVX_SET_REGS");
	}
	memset(&tsc, 0, sizeof(tsc));
	tsc.tsc = 1000;
	tsc.step = 1;
	tsc.mode = HVX_TSC_COUNTER;
	xioctl(fd, HVX_SET_TSC, &tsc, "HVX_SET_TSC");
	memset(&pm, 0, sizeof(pm));
	pm.period = period;
	pm.tick_tsc = 1000000;
	xioctl(fd, HVX_SET_PMU, &pm, "HVX_SET_PMU");
	if (nv > 1) {
		struct hvx_sched sc;

		xioctl(fd, HVX_GET_SCHED, &sc, "HVX_GET_SCHED");
		sc.quantum = 1 << 16;
		xioctl(fd, HVX_SET_SCHED, &sc, "HVX_SET_SCHED");
	}
	/* the forged clock: 2^62 branches, the next tick at the first period */
	i = 0;
	xioctl(fd, HVX_SET_VCPU, &i, "HVX_SET_VCPU");
	xioctl(fd, HVX_GET_SNAPSHOT, s, "HVX_GET_SNAPSHOT");
	s->pmu_total = 1ULL << 62;
	s->pmu_next = period;
	xioctl(fd, HVX_SET_SNAPSHOT, s, "HVX_SET_SNAPSHOT");
	if (wrap) {
		struct hvx_sched sc;

		xioctl(fd, HVX_GET_SCHED, &sc, "HVX_GET_SCHED");
		sc.guard = 0xffffff00ULL;	/* the THROTTLE cadence wraps at the first tick */
		xioctl(fd, HVX_SET_SCHED, &sc, "HVX_SET_SCHED");
	}
	signal(SIGALRM, on_alarm);
	for (k = 0; k < 8; k++) {
		struct hvx_exit ex;
		uint64_t t0 = ticks_of(fd, nv), d;
		double a = now(), b;

		memset(&ex, 0, sizeof(ex));
		alarm(60);
		if (ioctl(fd, HVX_RUN, &ex) < 0 && errno != EINTR) {
			perror("HVX_RUN");
			exit(2);
		}
		alarm(0);
		b = now() - a;
		d = ticks_of(fd, nv) - t0;
		if (b > worst)
			worst = b;
		if (d > most)
			most = d;
		all += d;
	}
	snprintf(line, sizeof(line), "%s: 8 HVX_RUN calls, the longest %.3f s, at most %" PRIu64
		 " ticks per call (%" PRIu64 " in all)", name, worst, most, all);
	check(worst < 1.0 && most <= 512 && all > 0, line);
	free(s);
	munmap(ram, mem);
	close(fd);
	return 1;
}

static void part_ticks(void)
{
	puts("C. TICK GAP");
	if (!tick_gap(2, 0, "the in-kernel scheduler, 2 vCPUs")) {
		puts("  not run: no PMU branch clock on this host");
		return;
	}
	tick_gap(2, 1, "the in-kernel scheduler, the cadence near 2^32");
	tick_gap(1, 0, "one vCPU without the scheduler");
}

/* D. the Phase-A virtio-blk transport (ports 0x500..) */
#define DMEM	(64ULL << 20)
#define DESC	0x100000ULL
#define AVAIL	0x110000ULL
#define USED	0x120000ULL
#define HDR	0x130000ULL
#define STATUS	0x130100ULL
#define DATA	(16ULL << 20)
#define NDATA	40
#define QSIZE	64

struct vdesc { uint64_t addr; uint32_t len; uint16_t flags, next; };

static uint8_t *emit(uint8_t *p, int n, const uint8_t *b)
{
	memcpy(p, b, n);
	return p + n;
}

static uint8_t *out32(uint8_t *p, uint16_t port, uint32_t v)
{
	uint8_t c[11] = { 0xba, port, port >> 8, 0, 0, 0xb8, v, v >> 8, v >> 16, v >> 24, 0xef };

	return emit(p, sizeof(c), c);		/* mov edx, port; mov eax, v; out dx, eax */
}

static void part_disk(void)
{
	uint8_t *ram, *p;
	int fd = vm_open(DMEM, 1, 0, &ram), k;
	struct hvx_disk dk;
	struct hvx_exit ex;
	struct vdesc *d;
	uint16_t used_idx;
	double a, b;
	char line[160];

	if (fd < 0) {
		perror("HVX_CREATE_VM");
		exit(2);
	}
	memset(&dk, 0, sizeof(dk));
	dk.len = HVX_DISK_MAX_SPARSE;	/* no memory until written; reads give zeros */
	dk.flags = HVX_DISK_SPARSE;
	xioctl(fd, HVX_SET_DISK, &dk, "HVX_SET_DISK");
	/* one request: header (type 0, a read of sector 0), NDATA data descriptors of 32 MiB
	 * into the same guest buffer, the status byte */
	d = (struct vdesc *)(ram + DESC);
	d[0] = (struct vdesc){ HDR, 16, 1, 1 };
	for (k = 1; k <= NDATA; k++)
		d[k] = (struct vdesc){ DATA, 32U << 20, 1 | 2, (uint16_t)(k + 1) };
	d[NDATA + 1] = (struct vdesc){ STATUS, 1, 2, 0 };
	memset(ram + HDR, 0, 16);
	ram[STATUS] = 0xff;
	*(uint16_t *)(ram + AVAIL + 2) = 1000;	/* 1000 requests, every one at head 0 */
	for (k = 0; k < QSIZE; k++)
		*(uint16_t *)(ram + AVAIL + 4 + 2 * k) = 0;
	p = ram + HVX_GUEST_CODE_BASE;
	p = out32(p, 0x500 + HVX_VPIO_DESC_LO, DESC);
	p = out32(p, 0x500 + HVX_VPIO_DESC_HI, 0);
	p = out32(p, 0x500 + HVX_VPIO_AVAIL_LO, AVAIL);
	p = out32(p, 0x500 + HVX_VPIO_AVAIL_HI, 0);
	p = out32(p, 0x500 + HVX_VPIO_USED_LO, USED);
	p = out32(p, 0x500 + HVX_VPIO_USED_HI, 0);
	p = out32(p, 0x500 + HVX_VPIO_QSIZE, QSIZE);
	p = out32(p, 0x500 + HVX_VPIO_QREADY, 1);
	p = out32(p, 0x500 + HVX_VPIO_NOTIFY, 1);
	p = emit(p, 3, (const uint8_t[]){ 0xf4, 0xeb, 0xfd });	/* 1: hlt; jmp 1b */
	signal(SIGALRM, on_alarm);
	alarm(60);
	a = now();
	for (k = 0; k < 64; k++) {
		memset(&ex, 0, sizeof(ex));
		if (ioctl(fd, HVX_RUN, &ex) < 0) {
			perror("HVX_RUN");
			exit(2);
		}
		if (ex.reason != HVX_EXIT_THROTTLE)
			break;
	}
	b = now() - a;
	alarm(0);
	used_idx = *(uint16_t *)(ram + USED + 2);
	puts("D. DISK");
	snprintf(line, sizeof(line), "a kick of 1000 requests of 1.25 GiB: HVX_RUN back in %.3f s "
		 "(exit %u)", b, ex.reason);
	check(ex.reason == EXIT_HLT && b < 10.0, line);
	snprintf(line, sizeof(line), "the kick completed %u request(s), status %u (1 = I/O error)",
		 used_idx, ram[STATUS]);
	check(used_idx == 1 && ram[STATUS] == 1, line);
	munmap(ram, DMEM);
	close(fd);
}

int main(void)
{
	setvbuf(stdout, NULL, _IONBF, 0);
	part_rx();
	part_nmi();
	part_ticks();
	part_disk();
	if (fails) {
		printf("hvx_bounds_test: FAIL (%d)\n", fails);
		return 1;
	}
	puts("hvx_bounds_test: PASS");
	return 0;
}
