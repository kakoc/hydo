// SPDX-License-Identifier: GPL-2.0
/*
 * hvx_basefile_test - the base file under a sparse disk image (Milestone 527, tentative number:
 * HVX_SET_DISK_BASE).
 *
 * Part 1, without a guest, through the ioctls and the disk mmap window. It checks:
 *   1. HVX_GET_CAPS lists HVX_DISK_BASE in disk_flags;
 *   2. HVX_SET_DISK_BASE refuses a full image, a wrong page count, a reserved word that is not
 *      0 (EINVAL), a descriptor that is not a regular file open for reading (EBADF), and a
 *      second base file (EBUSY);
 *   3. a sparse image of 16 GiB over a base file that gives three pages (at 0, past 5 GiB and the
 *      last): HVX_GET_DISK_MAP sets their bits and counts no page with memory;
 *   4. HVX_GET_DISK reads a base page as the file's bytes and a page the file does not give as
 *      zero, and gives neither memory;
 *   5. a read through the disk window gives the file's bytes and memory to that page only; a
 *      write into another base page keeps the rest of the file's bytes there;
 *   6. the base file works after userspace closed its descriptor; HVX_SET_DISK of the same size
 *      keeps it, and a new size drops it.
 * Part 2, with a hand-written guest on the Phase-A doorbell, single-stepped (the instruction
 * clock): one kick writes 512 bytes into the middle of a base page and reads 1024 bytes across
 * two base pages. The same run with the bytes copied into a sparse image (HVX_SET_DISK's data)
 * and with the base file gives the same fingerprint of registers, instruction count, device
 * state, guest RAM and disk. With the base file only the aligned window of 64 pages around the
 * three touched pages holds memory (63: page 5 is a hole), against all 256 with the copy.
 * A module without HVX_DISK_BASE prints SKIP and passes.
 *
 * Build: cc -O2 -Wall -o hvx_basefile_test hvx_basefile_test.c
 * Run:   sudo ./hvx_basefile_test     (through ~/bin/hvx-run on the bare-metal machine)
 */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>
#include <inttypes.h>
#include <errno.h>
#include <fcntl.h>
#include <unistd.h>
#include <sys/ioctl.h>
#include <sys/mman.h>

#include "hvx_abi.h"

/* a header older than Milestone 527 */
#ifndef HVX_DISK_BASE
#define HVX_DISK_BASE		(1ULL << 2)
struct hvx_disk_base {
	__s32 fd;
	__u32 reserved;
	__u64 bitmap;
	__u64 n_pages;
};
#define HVX_SET_DISK_BASE _IOW(HVX_IOC_MAGIC, 75, struct hvx_disk_base)
#endif

#define EXIT_HLT	12
#define GUEST_MEM_BYTES	(64UL * 4096)
#define BIG		(16ULL << 30)
#define PG		4096ULL

static int fails;
#define CHECK(c, ...) do { if (c) { printf("  ok   " __VA_ARGS__); printf("\n"); } \
	else { printf("  FAIL " __VA_ARGS__); printf("\n"); fails++; } } while (0)

static const char *dev;

static int64_t present(int fd, uint64_t npages, uint64_t *bits)
{
	struct hvx_disk_map m = { .bitmap = (uint64_t)(uintptr_t)bits, .n_pages = npages };

	if (ioctl(fd, HVX_GET_DISK_MAP, &m) < 0)
		return -errno;
	return (int64_t)m.present;
}

static int bit(const uint64_t *bits, uint64_t pg)
{
	return (bits[pg / 64] >> (pg % 64)) & 1;
}

static uint8_t pat(uint64_t pg, uint64_t i)
{
	return (uint8_t)(pg * 7 + i * 13 + 1);
}

/* a temporary file of `len` bytes (unlinked at once) whose pages in `pages` hold pat(); in
 * $TMPDIR, else /tmp (the safety net's debug VM has no /var/tmp) */
static int base_file(uint64_t len, const uint64_t *pages, int n)
{
	char path[4096];
	uint8_t buf[PG];
	int fd, i;
	uint64_t j;

	snprintf(path, sizeof(path), "%s/hvx_basefile_XXXXXX", getenv("TMPDIR") ? getenv("TMPDIR") : "/tmp");
	fd = mkstemp(path);

	if (fd < 0) { perror("mkstemp"); exit(1); }
	unlink(path);
	if (ftruncate(fd, (off_t)len) < 0) { perror("ftruncate"); exit(1); }
	for (i = 0; i < n; i++) {
		for (j = 0; j < PG; j++)
			buf[j] = pat(pages[i], j);
		if (pwrite(fd, buf, PG, (off_t)(pages[i] * PG)) != (ssize_t)PG) { perror("pwrite"); exit(1); }
	}
	return fd;
}

static int set_base(int vfd, int ffd, uint64_t *bits, uint64_t npages, uint32_t reserved)
{
	struct hvx_disk_base b = { .fd = ffd, .reserved = reserved,
				   .bitmap = (uint64_t)(uintptr_t)bits, .n_pages = npages };

	return ioctl(vfd, HVX_SET_DISK_BASE, &b) < 0 ? -errno : 0;
}

static int page_is(const uint8_t *p, uint64_t pg)
{
	uint64_t i;

	for (i = 0; i < PG; i++)
		if (p[i] != pat(pg, i))
			return 0;
	return 1;
}

static int page_zero(const uint8_t *p)
{
	uint64_t i;

	for (i = 0; i < PG; i++)
		if (p[i])
			return 0;
	return 1;
}

static int part1(void)
{
	struct hvx_config cfg = { .mem_size = GUEST_MEM_BYTES };
	uint64_t npages = BIG / PG, *bits, *map;
	uint64_t three[3] = { 0, (5ULL << 30) / PG + 1, BIG / PG - 1 };
	struct hvx_disk dk;
	uint8_t *disk, *buf;
	int fd, ffd, i;

	fd = open(dev, O_RDWR);
	if (fd < 0) { perror(dev); return 1; }
	if (ioctl(fd, HVX_CREATE_VM, &cfg) < 0) { perror("HVX_CREATE_VM"); return 1; }
	bits = calloc(npages / 64, 8);
	map = calloc(npages / 64, 8);
	buf = calloc(1, 2 * PG);
	if (!bits || !map || !buf) return 1;
	for (i = 0; i < 3; i++)
		map[three[i] / 64] |= 1ULL << (three[i] % 64);
	ffd = base_file(BIG, three, 3);

	/* a full image takes no base file */
	dk = (struct hvx_disk){ .len = 1ULL << 20, .flags = HVX_DISK_NO_IDMAP };
	if (ioctl(fd, HVX_SET_DISK, &dk) < 0) { perror("HVX_SET_DISK full"); return 1; }
	CHECK(set_base(fd, ffd, map, 256, 0) == -EINVAL, "a full image refuses a base file");

	dk = (struct hvx_disk){ .len = BIG, .flags = HVX_DISK_NO_IDMAP | HVX_DISK_SPARSE };
	if (ioctl(fd, HVX_SET_DISK, &dk) < 0) { perror("HVX_SET_DISK sparse 16 GiB"); return 1; }
	CHECK(set_base(fd, ffd, map, npages - 1, 0) == -EINVAL, "a wrong page count is refused");
	CHECK(set_base(fd, ffd, map, npages, 1) == -EINVAL, "a reserved word that is not 0 is refused");
	CHECK(set_base(fd, -1, map, npages, 0) == -EBADF, "a closed descriptor is refused");
	{
		int wfd = open("/dev/null", O_WRONLY), dfd = open("/", O_RDONLY);

		CHECK(set_base(fd, wfd, map, npages, 0) == -EBADF, "a file not open for reading is refused");
		CHECK(set_base(fd, dfd, map, npages, 0) == -EBADF, "a directory is refused");
		close(wfd);
		close(dfd);
	}
	CHECK(set_base(fd, ffd, map, npages, 0) == 0, "a sparse image of 16 GiB takes the base file");
	CHECK(set_base(fd, ffd, map, npages, 0) == -EBUSY, "a second base file is refused");
	close(ffd);	/* the module keeps its own reference */

	CHECK(present(fd, npages, bits) == 0, "no page holds memory");
	CHECK(bit(bits, three[0]) && bit(bits, three[1]) && bit(bits, three[2]) && !bit(bits, 1),
	      "the map names the three base pages");

	/* HVX_GET_DISK of the first two pages: page 0 from the file, page 1 zero */
	memset(buf, 0xee, 2 * PG);
	dk = (struct hvx_disk){ .len = 2 * PG, .data = (uint64_t)(uintptr_t)buf };
	if (ioctl(fd, HVX_GET_DISK, &dk) < 0) { perror("HVX_GET_DISK"); return 1; }
	CHECK(page_is(buf, 0) && page_zero(buf + PG) && dk.len == BIG,
	      "HVX_GET_DISK reads the base page from the file and the other as zero");
	CHECK(present(fd, npages, bits) == 0, "and gives neither memory");

	disk = mmap(NULL, BIG, PROT_READ | PROT_WRITE, MAP_SHARED, fd, (off_t)HVX_DISK_MMAP_PGOFF * 4096);
	if (disk == MAP_FAILED) { perror("mmap disk"); return 1; }
	CHECK(page_is(disk + three[1] * PG, three[1]), "the disk window reads the base page past 5 GiB");
	CHECK(present(fd, npages, bits) == 1, "and only that page holds memory");
	disk[three[2] * PG + 100] = 0x5a;
	CHECK(disk[three[2] * PG + 100] == 0x5a && disk[three[2] * PG + 99] == pat(three[2], 99) &&
	      disk[three[2] * PG + 101] == pat(three[2], 101) && present(fd, npages, bits) == 2,
	      "a write into the last base page keeps the rest of the file's bytes");

	/* the same size again keeps the image and its base file; a new size drops both */
	dk = (struct hvx_disk){ .len = BIG, .flags = HVX_DISK_NO_IDMAP | HVX_DISK_SPARSE };
	CHECK(ioctl(fd, HVX_SET_DISK, &dk) == 0 && page_is(disk, 0) && present(fd, npages, bits) == 3,
	      "HVX_SET_DISK of the same size keeps the base file");
	munmap(disk, BIG);
	dk = (struct hvx_disk){ .len = 4 * PG, .flags = HVX_DISK_NO_IDMAP | HVX_DISK_SPARSE };
	CHECK(ioctl(fd, HVX_SET_DISK, &dk) == 0 && present(fd, 4, bits) == 0 && bits[0] == 0,
	      "a new size drops the base file");
	{
		uint64_t one = 1;

		ffd = base_file(4 * PG, three, 1);
		CHECK(set_base(fd, ffd, &one, 4, 0) == 0, "and the new image takes another");
		close(ffd);
	}
	close(fd);
	free(bits); free(map); free(buf);
	return 0;
}

/* ---- part 2: a hand-written guest (the layout of hvx_virtio_iso_test) ---- */
#define INTR_CTR_GPA	0x2f00UL
#define VECTOR		0x20
#define DESC_GPA	0x8000UL
#define AVAIL_GPA	0x8800UL
#define USED_GPA	0x9000UL
#define HDR0_GPA	0xA000UL
#define WBUF_GPA	0xA200UL
#define ST0_GPA		0xA400UL
#define HDR1_GPA	0xA800UL
#define RBUF_GPA	0xB000UL
#define ST1_GPA		0xB800UL
#define QSIZE		8
#define DISK_PAGES	256
#define WINDOW		64	/* the module reads a miss's aligned window of 64 pages */
#define DISK_BYTES	(DISK_PAGES * PG)
#define WRITE_SECTOR	9	/* page 1, bytes 512..1023 */
#define READ_SECTOR	23	/* page 2's last 512 bytes and page 3's first 512 */
#define READ_LEN	1024

static size_t emit_out32(uint8_t *p, uint32_t val, uint32_t port)
{
	size_t n = 0;

	p[n++] = 0xb8; memcpy(p + n, &val, 4); n += 4;	/* mov eax, imm32 */
	p[n++] = 0xba; memcpy(p + n, &port, 4); n += 4;	/* mov edx, imm32 */
	p[n++] = 0xef;					/* out dx, eax */
	return n;
}

static size_t build_guest(uint8_t *code)
{
	size_t n = 0;

	n += emit_out32(code + n, DESC_GPA,  HVX_VIRTIO_PIO_BASE + HVX_VPIO_DESC_LO);
	n += emit_out32(code + n, AVAIL_GPA, HVX_VIRTIO_PIO_BASE + HVX_VPIO_AVAIL_LO);
	n += emit_out32(code + n, USED_GPA,  HVX_VIRTIO_PIO_BASE + HVX_VPIO_USED_LO);
	n += emit_out32(code + n, QSIZE,     HVX_VIRTIO_PIO_BASE + HVX_VPIO_QSIZE);
	n += emit_out32(code + n, VECTOR,    HVX_VIRTIO_PIO_BASE + HVX_VPIO_IRQ_VEC);
	n += emit_out32(code + n, 1,         HVX_VIRTIO_PIO_BASE + HVX_VPIO_QREADY);
	n += emit_out32(code + n, 0,         HVX_VIRTIO_PIO_BASE + HVX_VPIO_NOTIFY);
	code[n++] = 0x48; code[n++] = 0xbb;			/* movabs rbx, INTR_CTR_GPA */
	{ uint64_t a = INTR_CTR_GPA; memcpy(code + n, &a, 8); n += 8; }
	code[n++] = 0x48; code[n++] = 0x8b; code[n++] = 0x03;	/* wait: mov rax,[rbx] */
	code[n++] = 0x48; code[n++] = 0x85; code[n++] = 0xc0;	/* test rax,rax */
	code[n++] = 0x74; code[n++] = 0xf8;			/* jz wait */
	code[n++] = 0xf4;					/* hlt */
	return n;
}

struct vqd { uint64_t addr; uint32_t len; uint16_t flags; uint16_t next; };

static void put_desc(uint8_t *mem, unsigned i, uint64_t addr, uint32_t len, uint16_t flags,
		     uint16_t next)
{
	struct vqd d = { addr, len, flags, next };

	memcpy(mem + DESC_GPA + i * 16, &d, sizeof(d));
}

static void put_hdr(uint8_t *mem, uint64_t gpa, uint32_t type, uint64_t sector)
{
	uint8_t h[16] = { 0 };

	memcpy(&h[0], &type, 4);
	memcpy(&h[8], &sector, 8);
	memcpy(mem + gpa, h, 16);
}

static void build_queue(uint8_t *mem)
{
	uint16_t avail[4] = { 0, 2, 0, 3 };
	unsigned i;

	put_hdr(mem, HDR0_GPA, VIRTIO_BLK_T_OUT, WRITE_SECTOR);
	for (i = 0; i < HVX_VBLK_SECTOR; i++)
		mem[WBUF_GPA + i] = (uint8_t)(0xA0 + (i & 0x1f));
	mem[ST0_GPA] = 0xff;
	put_desc(mem, 0, HDR0_GPA, 16, VIRTQ_DESC_F_NEXT, 1);
	put_desc(mem, 1, WBUF_GPA, HVX_VBLK_SECTOR, VIRTQ_DESC_F_NEXT, 2);
	put_desc(mem, 2, ST0_GPA, 1, VIRTQ_DESC_F_WRITE, 0);
	put_hdr(mem, HDR1_GPA, VIRTIO_BLK_T_IN, READ_SECTOR);
	memset(mem + RBUF_GPA, 0, READ_LEN);
	mem[ST1_GPA] = 0xff;
	put_desc(mem, 3, HDR1_GPA, 16, VIRTQ_DESC_F_NEXT, 4);
	put_desc(mem, 4, RBUF_GPA, READ_LEN, VIRTQ_DESC_F_NEXT | VIRTQ_DESC_F_WRITE, 5);
	put_desc(mem, 5, ST1_GPA, 1, VIRTQ_DESC_F_WRITE, 0);
	memcpy(mem + AVAIL_GPA, avail, sizeof(avail));
	memset(mem + USED_GPA, 0, 8 + 8 * QSIZE);
}

static uint64_t fnv(uint64_t h, const void *p, size_t n)
{
	const uint8_t *b = p;
	size_t i;

	for (i = 0; i < n; i++) { h ^= b[i]; h *= 0x100000001b3ULL; }
	return h;
}

/* one run of the guest; base: the disk's bytes come from a base file, else from HVX_SET_DISK's
 * data. Returns the fingerprint (0 on failure) and the pages that hold memory at the end. */
static uint64_t run_guest(int base, const uint8_t *img, int64_t *held)
{
	struct hvx_config cfg = { .mem_size = GUEST_MEM_BYTES };
	uint64_t pages[DISK_PAGES], map[DISK_PAGES / 64] = { 0 }, bits[DISK_PAGES / 64];
	uint64_t h = 0xcbf29ce484222325ULL;
	struct hvx_snapshot s;
	struct hvx_disk dk;
	struct hvx_regs regs;
	struct hvx_run_ctl ctl;
	static uint8_t out[DISK_BYTES];
	uint8_t *mem, code[256];
	int fd, n = 0, i, ok = 0, throttles = 0;

	fd = open(dev, O_RDWR);
	if (fd < 0 || ioctl(fd, HVX_CREATE_VM, &cfg) < 0) { perror("HVX_CREATE_VM"); return 0; }
	mem = mmap(NULL, GUEST_MEM_BYTES, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (mem == MAP_FAILED) { perror("mmap"); return 0; }
	dk = (struct hvx_disk){ .len = DISK_BYTES, .data = base ? 0 : (uint64_t)(uintptr_t)img,
				.flags = HVX_DISK_SPARSE };
	if (ioctl(fd, HVX_SET_DISK, &dk) < 0) { perror("HVX_SET_DISK"); return 0; }
	if (base) {
		int ffd;

		for (i = 0; i < DISK_PAGES; i++)
			if (i != 5) {			/* page 5 stays a hole: zero */
				pages[n++] = (uint64_t)i;
				map[i / 64] |= 1ULL << (i % 64);
			}
		ffd = base_file(DISK_BYTES, pages, n);
		if (set_base(fd, ffd, map, DISK_PAGES, 0)) { perror("HVX_SET_DISK_BASE"); return 0; }
		close(ffd);
	}
	memcpy(mem + HVX_GUEST_CODE_BASE, code, build_guest(code));
	build_queue(mem);
	*(volatile uint64_t *)(mem + INTR_CTR_GPA) = 0;
	memset(&regs, 0, sizeof(regs));
	regs.rip = HVX_GUEST_CODE_BASE;
	regs.rsp = GUEST_MEM_BYTES - 16;
	regs.rflags = 0x202;
	if (ioctl(fd, HVX_SET_REGS, &regs) < 0) { perror("HVX_SET_REGS"); return 0; }
	for (i = 1;; i = 0) {
		memset(&ctl, 0, sizeof(ctl));
		ctl.flags = HVX_RUN_SINGLE_STEP | (i ? HVX_RUN_RESET_ICOUNT : 0);
		if (ioctl(fd, HVX_RUNC, &ctl) < 0) { perror("HVX_RUNC"); return 0; }
		if (ctl.reason == HVX_EXIT_THROTTLE && ++throttles < 64)
			continue;
		ok = ctl.reason == EXIT_HLT;
		break;
	}
	if (!ok) { printf("  guest stopped with reason %u\n", ctl.reason); return 0; }
	*held = present(fd, DISK_PAGES, bits);
	dk = (struct hvx_disk){ .len = DISK_BYTES, .data = (uint64_t)(uintptr_t)out };
	if (ioctl(fd, HVX_GET_SNAPSHOT, &s) < 0 || ioctl(fd, HVX_GET_DISK, &dk) < 0) return 0;
	if (mem[ST0_GPA] != VIRTIO_BLK_S_OK || mem[ST1_GPA] != VIRTIO_BLK_S_OK ||
	    *(volatile uint64_t *)(mem + INTR_CTR_GPA) != 1) {
		printf("  status %u/%u, %" PRIu64 " interrupts\n", mem[ST0_GPA], mem[ST1_GPA],
		       *(volatile uint64_t *)(mem + INTR_CTR_GPA));
		return 0;
	}
	if (memcmp(mem + RBUF_GPA, img + READ_SECTOR * HVX_VBLK_SECTOR, READ_LEN) ||
	    memcmp(out + WRITE_SECTOR * HVX_VBLK_SECTOR, mem + WBUF_GPA, HVX_VBLK_SECTOR) ||
	    memcmp(out, img, WRITE_SECTOR * HVX_VBLK_SECTOR) ||
	    memcmp(out + (WRITE_SECTOR + 1) * HVX_VBLK_SECTOR, img + (WRITE_SECTOR + 1) * HVX_VBLK_SECTOR,
		   DISK_BYTES - (WRITE_SECTOR + 1) * HVX_VBLK_SECTOR)) {
		printf("  the bytes read or written differ from the image\n");
		return 0;
	}
	h = fnv(h, "hvx-basefile-v1", 15);
	h = fnv(h, &s.regs, sizeof(s.regs));
	h = fnv(h, &s.icount, sizeof(s.icount));
	h = fnv(h, &s.vblk_last_avail, sizeof(s.vblk_last_avail));
	h = fnv(h, &s.vblk_isr, sizeof(s.vblk_isr));
	h = fnv(h, &s.vblk_completion_due, sizeof(s.vblk_completion_due));
	h = fnv(h, &s.inject_at_icount, sizeof(s.inject_at_icount));
	h = fnv(h, mem, GUEST_MEM_BYTES);
	h = fnv(h, out, DISK_BYTES);
	printf("  %s: icount=%" PRIu64 " pages with memory=%" PRId64 " fp=%016" PRIx64 "\n",
	       base ? "base file" : "copied   ", (uint64_t)s.icount, *held, h);
	munmap(mem, GUEST_MEM_BYTES);
	close(fd);
	return h;
}

static int part2(void)
{
	static uint8_t img[DISK_BYTES];
	uint64_t pg, i, a, b;
	int64_t ha = -1, hb = -1;

	for (pg = 0; pg < DISK_PAGES; pg++)
		for (i = 0; i < PG; i++)
			img[pg * PG + i] = pg == 5 ? 0 : pat(pg, i);
	a = run_guest(0, img, &ha);
	b = run_guest(1, img, &hb);
	CHECK(a && b && a == b, "a guest's kick gives the same fingerprint with the bytes copied and "
	      "with the base file (%016" PRIx64 ")", b);
	CHECK(ha == DISK_PAGES && hb == WINDOW - 1, "with the base file only the window of the pages the "
	      "kick touched holds memory, without its hole (%" PRId64 " of %" PRId64 ")", hb, ha);
	return 0;
}

int main(void)
{
	struct hvx_caps caps;
	int fd;

	dev = getenv("HVX_DEV") ? getenv("HVX_DEV") : "/dev/hvx";
	fd = open(dev, O_RDWR);
	if (fd < 0) { perror(dev); return 1; }
	memset(&caps, 0, sizeof(caps));
	if (ioctl(fd, HVX_GET_CAPS, &caps) < 0 || !(caps.disk_flags & HVX_DISK_BASE)) {
		printf("hvx_basefile_test: SKIP: this module has no HVX_DISK_BASE (older than milestone 527)\n");
		return 0;
	}
	close(fd);
	printf("hvx_basefile_test: caps disk_flags=0x%x\n", caps.disk_flags);
	if (part1() || part2())
		fails++;
	if (fails) {
		printf("hvx_basefile_test: FAIL (%d checks)\n", fails);
		return 1;
	}
	printf("hvx_basefile_test: MILESTONE 527 PASS: a sparse image over a base file reads the "
	       "file's bytes and takes memory only for the pages touched\n");
	return 0;
}
