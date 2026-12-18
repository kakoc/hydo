// SPDX-License-Identifier: GPL-2.0
/*
 * hvx_cmos_test - the CMOS clock with and without HVX_VM_CMOS_CLOCK (milestone 470, tentative
 * number).
 *
 * A guest runs a list of CMOS accesses: select a register and read it (op 0), select a register
 * and write it (op 1), or read the selected register without a new select (op 2). It stores the
 * byte of every read. The test checks:
 *   1. without the flag, every read gives 0xff, exactly as before milestone 470;
 *   2. with it, at several virtual TSC values (the Unix epoch, a leap day, a day in 2026, the
 *      first second of 2100): register A reads 0x26 (no update in progress), B 0x02, C 0, D 0x80,
 *      and the time registers give the virtual TSC over 1.6 GHz as a UTC date (the host's gmtime
 *      is the reference), in BCD, in binary (B = 0x06), and in 12-hour form (B = 0x04, 0x00);
 *      a write of the update-in-progress bit, of register C and of a register with the NMI bit
 *      in the index does not show; a plain byte (0x0e) keeps its value;
 *   3. HVX_GET_CMOS gives the index and the bytes as written, HVX_SET_CMOS puts them into another
 *      VM (whose read without a select then gives the byte), refuses an index above 127, and
 *      both refuse a VM without the flag; HVX_RESET_VM gives the start values back;
 *   4. a second run of each VM gives the same bytes.
 * HVX_GET_CAPS must list HVX_VM_CMOS_CLOCK. A module without the flag (milestone 470's side
 * module only, so far): the test checks only (1) and passes, so the regression suite can run it
 * against the shared module.
 *
 * Build: cc -O2 -Wall -o hvx_cmos_test hvx_cmos_test.c
 * Run:   sudo ./hvx_cmos_test     (through ~/bin/hvx-run on the bare-metal machine)
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <inttypes.h>
#include <errno.h>
#include <fcntl.h>
#include <time.h>
#include <unistd.h>
#include <sys/ioctl.h>
#include <sys/mman.h>

#include "hvx_abi.h"

/* deploy-metal.sh compiles the tests against the bare-metal machine's header, which stays the
 * loaded module's until the module is reloaded: the milestone 470 definitions, as hvx_abi.h has
 * them, for a header that predates them */
#ifndef HVX_VM_CMOS_CLOCK
#define HVX_VM_CMOS_CLOCK	(1u << 12)
#define HVX_CMOS_SZ		128
struct hvx_cmos {
	__u32 index;
	__u32 reserved;
	__u8 ram[HVX_CMOS_SZ];
};
#define HVX_GET_CMOS	_IOR(HVX_IOC_MAGIC, 72, struct hvx_cmos)
#define HVX_SET_CMOS	_IOW(HVX_IOC_MAGIC, 73, struct hvx_cmos)
#endif

#define EXIT_HLT        12
#define GUEST_MEM_BYTES (64UL * 4096)
#define TABLE_GPA       0x4000UL
#define RESULT_GPA      0x5000UL
#define TSC_HZ          1600000000ULL
#define MAXR            64

/*
 * Guest code at HVX_GUEST_CODE_BASE: for each 4-byte entry {op, index, value, 0} at TABLE_GPA
 * until op 0xff: op 2 reads port 0x71; op 0 writes the index to port 0x70 and reads port 0x71;
 * op 1 writes the index to port 0x70 and the value to port 0x71. Each read byte goes to
 * RESULT_GPA, in order. Then HLT.
 *   mov rsi, TABLE_GPA ; mov rdi, RESULT_GPA
 * L: mov al,[rsi] ; cmp al,0xff ; je D ; mov dl,al ; cmp dl,2 ; je R
 *    mov al,[rsi+1] ; out 0x70,al ; cmp dl,1 ; je W
 * R: in al,0x71 ; mov [rdi],al ; inc rdi ; jmp N
 * W: mov al,[rsi+2] ; out 0x71,al
 * N: add rsi,4 ; jmp L
 * D: hlt
 */
static const unsigned char guest_code[] = {
	0x48, 0xbe, 0x00, 0x40, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,	/* mov rsi,0x4000 */
	0x48, 0xbf, 0x00, 0x50, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,	/* mov rdi,0x5000 */
	0x8a, 0x06,				/* L: mov al,[rsi] */
	0x3c, 0xff,				/* cmp al,0xff */
	0x74, 0x25,				/* je D */
	0x88, 0xc2,				/* mov dl,al */
	0x80, 0xfa, 0x02,			/* cmp dl,2 */
	0x74, 0x0a,				/* je R */
	0x8a, 0x46, 0x01,			/* mov al,[rsi+1] */
	0xe6, 0x70,				/* out 0x70,al */
	0x80, 0xfa, 0x01,			/* cmp dl,1 */
	0x74, 0x09,				/* je W */
	0xe4, 0x71,				/* R: in al,0x71 */
	0x88, 0x07,				/* mov [rdi],al */
	0x48, 0xff, 0xc7,			/* inc rdi */
	0xeb, 0x05,				/* jmp N */
	0x8a, 0x46, 0x02,			/* W: mov al,[rsi+2] */
	0xe6, 0x71,				/* out 0x71,al */
	0x48, 0x83, 0xc6, 0x04,			/* N: add rsi,4 */
	0xeb, 0xd5,				/* jmp L */
	0xf4,					/* D: hlt */
};

struct op { uint8_t op, idx, val, pad; };

/* the main list: the status registers and the time in BCD, binary and 12-hour form, then the
 * writes that must not show and a plain byte; it ends with index 0x0e selected */
static const struct op ops[] = {
	{ 0, 0x0a }, { 0, 0x0b }, { 0, 0x0c }, { 0, 0x0d },
	{ 0, 0x00 }, { 0, 0x02 }, { 0, 0x04 }, { 0, 0x06 }, { 0, 0x07 }, { 0, 0x08 }, { 0, 0x09 },
	{ 0, 0x32 },
	{ 1, 0x0b, 0x06 },
	{ 0, 0x00 }, { 0, 0x02 }, { 0, 0x04 }, { 0, 0x06 }, { 0, 0x07 }, { 0, 0x08 }, { 0, 0x09 },
	{ 0, 0x32 },
	{ 1, 0x0b, 0x04 }, { 0, 0x04 },
	{ 1, 0x0b, 0x00 }, { 0, 0x04 },
	{ 1, 0x0a, 0xa6 }, { 0, 0x0a },
	{ 1, 0x0c, 0x12 }, { 0, 0x0c },
	{ 1, 0x0e, 0x5a }, { 0, 0x8e },
	{ 0xff },
};
#define NOPS (sizeof(ops) / sizeof(ops[0]))

static const char *dev(void)
{
	return "/dev/hvx";	/* the suite's devshim maps it to HVX_DEV */
}

/* make a VM, set its TSC, optionally its CMOS state, run `list`; the read bytes into out (n of
 * them into *n), the VM's CMOS state afterwards into after (when the flag is on) */
static int run_vm(uint32_t flags, uint64_t tsc_v, const struct op *list, size_t nl,
		  const struct hvx_cmos *set, uint8_t out[MAXR], size_t *n, struct hvx_cmos *after)
{
	struct hvx_config cfg = { .mem_size = GUEST_MEM_BYTES, .flags = flags };
	struct hvx_tsc tsc = { .tsc = tsc_v, .step = 1, .aux = 0, .mode = HVX_TSC_COUNTER };
	struct hvx_regs regs;
	struct hvx_exit ex;
	unsigned char *mem;
	size_t nr = 0, i;
	int fd, rc = -1;

	fd = open(dev(), O_RDWR);
	if (fd < 0) { perror("open /dev/hvx"); return -1; }
	if (ioctl(fd, HVX_CREATE_VM, &cfg) < 0) { perror("HVX_CREATE_VM"); goto out; }
	mem = mmap(NULL, GUEST_MEM_BYTES, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (mem == MAP_FAILED) { perror("mmap"); goto out; }
	memcpy(mem + HVX_GUEST_CODE_BASE, guest_code, sizeof(guest_code));
	memcpy(mem + TABLE_GPA, list, nl * sizeof(*list));
	memset(mem + RESULT_GPA, 0, MAXR);
	for (i = 0; i < nl; i++)
		if (list[i].op == 0 || list[i].op == 2)
			nr++;
	if (ioctl(fd, HVX_SET_TSC, &tsc) < 0) { perror("HVX_SET_TSC"); goto out; }
	if (set && ioctl(fd, HVX_SET_CMOS, set) < 0) { perror("HVX_SET_CMOS"); goto out; }
	memset(&regs, 0, sizeof(regs));
	regs.rip = HVX_GUEST_CODE_BASE;
	regs.rsp = GUEST_MEM_BYTES - 16;
	regs.rflags = 0x2;
	if (ioctl(fd, HVX_SET_REGS, &regs) < 0) { perror("HVX_SET_REGS"); goto out; }
	if (ioctl(fd, HVX_RUN, &ex) < 0) { perror("HVX_RUN"); goto out; }
	if (ex.reason != EXIT_HLT) {
		fprintf(stderr, "hvx_cmos_test: unexpected exit reason=%u\n", ex.reason);
		goto out;
	}
	memcpy(out, mem + RESULT_GPA, nr);
	*n = nr;
	if (after) {
		memset(after, 0, sizeof(*after));
		if ((flags & HVX_VM_CMOS_CLOCK) && ioctl(fd, HVX_GET_CMOS, after) < 0) {
			perror("HVX_GET_CMOS");
			goto out;
		}
	}
	rc = 0;
out:
	close(fd);
	return rc;
}

static uint64_t fnv(uint64_t h, const void *p, size_t n)
{
	const unsigned char *b = p;

	while (n--) { h ^= *b++; h *= 0x100000001b3ULL; }
	return h;
}

static int bad;

static void want(const char *what, uint8_t got, unsigned w)
{
	if (got == (uint8_t)w)
		return;
	fprintf(stderr, "hvx_cmos_test: FAIL %s: got 0x%02x, expected 0x%02x\n", what, got, w & 0xff);
	bad = 1;
}

static unsigned bcd(unsigned v)
{
	return ((v / 10) << 4) | (v % 10);
}

/* the expected bytes of `ops` at `secs` seconds of the Unix epoch */
static size_t expect(uint64_t secs, uint8_t e[MAXR])
{
	time_t t = (time_t)secs;
	struct tm tm;
	unsigned v[8], h, h12, pm, i;
	size_t n = 0;

	gmtime_r(&t, &tm);
	v[0] = tm.tm_sec; v[1] = tm.tm_min; v[2] = tm.tm_hour; v[3] = tm.tm_wday + 1;
	v[4] = tm.tm_mday; v[5] = tm.tm_mon + 1; v[6] = (tm.tm_year + 1900) % 100;
	v[7] = (tm.tm_year + 1900) / 100;
	h = tm.tm_hour; h12 = h % 12 ? h % 12 : 12; pm = h >= 12 ? 0x80 : 0;
	e[n++] = 0x26; e[n++] = 0x02; e[n++] = 0; e[n++] = 0x80;
	for (i = 0; i < 8; i++) e[n++] = bcd(v[i]);
	for (i = 0; i < 8; i++) e[n++] = v[i];
	e[n++] = h12 | pm;
	e[n++] = bcd(h12) | pm;
	e[n++] = 0x26;
	e[n++] = 0;
	e[n++] = 0x5a;
	return n;
}

int main(void)
{
	/* the Unix epoch; 2000-02-29 23:59:59 (a leap day, the last second); 2026-12-17 13:45:07;
	 * 2100-01-01 00:00:00 (another century, not a leap year) */
	static const uint64_t times[] = { 0, 951868799, 1797515107, 4102444800ULL };
	uint8_t got[MAXR], got2[MAXR], e[MAXR];
	struct hvx_cmos st, st2, set;
	struct hvx_caps caps;
	size_t n, n2, ne, k, i;
	uint64_t h = 0xcbf29ce484222325ULL;
	int fd, have;

	/* 1: without the flag every read is all ones */
	if (run_vm(0, 0, ops, NOPS, NULL, got, &n, NULL) < 0 ||
	    run_vm(0, 0, ops, NOPS, NULL, got2, &n2, NULL) < 0)
		return 1;
	for (i = 0; i < n; i++)
		want("without the flag", got[i], 0xff);
	if (n != n2 || memcmp(got, got2, n)) { fprintf(stderr, "hvx_cmos_test: FAIL: two runs without the flag differ\n"); return 1; }
	printf("hvx_cmos_test: without HVX_VM_CMOS_CLOCK: %zu reads of port 0x71, each 0xff\n", n);

	fd = open(dev(), O_RDWR);
	if (fd < 0) { perror("open /dev/hvx"); return 1; }
	memset(&caps, 0, sizeof(caps));
	have = ioctl(fd, HVX_GET_CAPS, &caps) == 0 && (caps.vm_flags & HVX_VM_CMOS_CLOCK);
	close(fd);
	if (!have) {
		printf("hvx_cmos_test: this module does not list HVX_VM_CMOS_CLOCK: the clock not checked\n");
		if (bad) return 1;
		printf("hvx_cmos_test: PASS (without the flag only)\n");
		return 0;
	}

	/* 2 and 4: the clock at each time, twice */
	for (k = 0; k < sizeof(times) / sizeof(times[0]); k++) {
		uint64_t tsc = times[k] * TSC_HZ + TSC_HZ / 2;	/* half a second in */
		char what[64];

		if (run_vm(HVX_VM_CMOS_CLOCK, tsc, ops, NOPS, NULL, got, &n, &st) < 0 ||
		    run_vm(HVX_VM_CMOS_CLOCK, tsc, ops, NOPS, NULL, got2, &n2, &st2) < 0)
			return 1;
		if (n != n2 || memcmp(got, got2, n) || memcmp(&st, &st2, sizeof(st))) {
			fprintf(stderr, "hvx_cmos_test: FAIL: two runs at %" PRIu64 " differ\n", times[k]);
			return 1;
		}
		ne = expect(times[k], e);
		if (n != ne) { fprintf(stderr, "hvx_cmos_test: FAIL: %zu reads, expected %zu\n", n, ne); return 1; }
		for (i = 0; i < n; i++) {
			snprintf(what, sizeof(what), "at %" PRIu64 " s, read %zu", times[k], i);
			want(what, got[i], e[i]);
		}
		printf("hvx_cmos_test:   at %10" PRIu64 " s: BCD %02x%02x-%02x-%02x %02x:%02x:%02x (day %x), binary hour %u, 12-hour %02x/%02x\n",
		       times[k], got[11], got[10], got[9], got[8], got[6], got[5], got[4], got[7],
		       got[14], got[20], got[21]);
		h = fnv(h, got, n);
		/* the state after the list: index 0x0e, the bytes as written */
		want("GET_CMOS index", (uint8_t)st.index, 0x0e);
		want("GET_CMOS A as written", st.ram[0x0a], 0xa6);
		want("GET_CMOS B as written", st.ram[0x0b], 0x00);
		want("GET_CMOS C as written", st.ram[0x0c], 0x12);
		want("GET_CMOS 0x0e", st.ram[0x0e], 0x5a);
		h = fnv(h, &st, sizeof(st));
	}

	/* 3: a state put into another VM: the read without a select gives the byte */
	{
		static const struct op rd[] = { { 2 }, { 0, 0x0b }, { 0, 0x0a }, { 0xff } };

		memset(&set, 0, sizeof(set));
		set.index = 0x0e;
		set.ram[0x0e] = 0x77;
		set.ram[0x0b] = 0x06;
		set.ram[0x0a] = 0xa6;
		if (run_vm(HVX_VM_CMOS_CLOCK, 0, rd, 4, &set, got, &n, &st) < 0)
			return 1;
		want("a read after HVX_SET_CMOS", got[0], 0x77);
		want("B after HVX_SET_CMOS", got[1], 0x06);
		want("A after HVX_SET_CMOS", got[2], 0x26);
		want("the index after the list", (uint8_t)st.index, 0x0a);
	}
	{
		struct hvx_config cfg = { .mem_size = GUEST_MEM_BYTES, .flags = HVX_VM_CMOS_CLOCK };
		struct hvx_config cfg0 = { .mem_size = GUEST_MEM_BYTES, .flags = 0 };
		struct hvx_cmos c;

		fd = open(dev(), O_RDWR);
		if (fd < 0 || ioctl(fd, HVX_CREATE_VM, &cfg) < 0) { perror("HVX_CREATE_VM"); return 1; }
		memset(&c, 0, sizeof(c));
		c.index = HVX_CMOS_SZ;
		if (ioctl(fd, HVX_SET_CMOS, &c) == 0 || errno != EINVAL) { fprintf(stderr, "hvx_cmos_test: FAIL: HVX_SET_CMOS took index 128\n"); bad = 1; }
		c.index = 0x30;
		c.ram[0x30] = 0x42;
		if (ioctl(fd, HVX_SET_CMOS, &c) < 0) { perror("HVX_SET_CMOS"); return 1; }
		if (ioctl(fd, HVX_RESET_VM) < 0) { perror("HVX_RESET_VM"); return 1; }
		memset(&c, 0xee, sizeof(c));
		if (ioctl(fd, HVX_GET_CMOS, &c) < 0) { perror("HVX_GET_CMOS"); return 1; }
		for (i = 0; i < HVX_CMOS_SZ; i++)
			want("a byte after HVX_RESET_VM", c.ram[i], i == 0x0a ? 0x26 : i == 0x0b ? 0x02 : 0);
		want("the index after HVX_RESET_VM", (uint8_t)c.index, 0);
		close(fd);
		fd = open(dev(), O_RDWR);
		if (fd < 0 || ioctl(fd, HVX_CREATE_VM, &cfg0) < 0) { perror("HVX_CREATE_VM"); return 1; }
		if (ioctl(fd, HVX_GET_CMOS, &c) == 0 || errno != EINVAL) { fprintf(stderr, "hvx_cmos_test: FAIL: HVX_GET_CMOS without the flag\n"); bad = 1; }
		if (ioctl(fd, HVX_SET_CMOS, &c) == 0 || errno != EINVAL) { fprintf(stderr, "hvx_cmos_test: FAIL: HVX_SET_CMOS without the flag\n"); bad = 1; }
		close(fd);
	}
	if (bad) return 1;
	printf("hvx_cmos_test: with HVX_VM_CMOS_CLOCK: fp=%016" PRIx64 "\n", h);
	printf("hvx_cmos_test: PASS\n");
	return 0;
}
