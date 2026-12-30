#!/usr/bin/env python3
"""Add CONFIG_HYDO_HVM_PV to a Linux 6.6 tree (argv[1]) that has CONFIG_ARM_ARCH_TIMER_FORCE_CNTPCT
(apply-cntpct.py) already: the clock page and the console's strings of hydo's Mac engine
(Milestone 574, tentative number, the fingerprint epoch 12; docs/design/mac-clock-page.md).

With the option set:
  - the kernel registers one page of its memory with the engine at an early initcall, through
    the HVC function 0xC6000021, when the engine offers it;
  - arch_counter_get_cntpct(), the kernel's one reader of the counter (the clocksource, sched_clock,
    get_cycles(), and user space's trapped CNTVCT_EL0 reads), reads the clock from that page
    while the engine's `room` allows, without a VM exit; the n-th read since an exit gives
    now + n * step, the value of the trapped read when every read is an exit;
  - el0_svc() counts the system call in the page, and the k-th one since an exit or a read is the
    system-call clock's event, an HVC (0xC6000022);
  - from the engine's version 3, the 8250 driver hands the console's whole strings to the engine
    through the page (HVC 0xC6000023) and takes up to 256 typed bytes in one HVC (0xC6000024).
With the option off the code is unchanged. Start from a tree that apply-cntpct.py and
apply-hvcidle.py patched, and from no other change.
"""
import os
import sys

root = sys.argv[1]


def edit(rel, pairs):
    p = os.path.join(root, rel)
    s = open(p).read()
    for old, new in pairs:
        assert s.count(old) == 1, f"{rel}: anchor not found once: {old[:60]!r}"
        s = s.replace(old, new)
    open(p, "w").write(s)


def create(rel, text):
    p = os.path.join(root, rel)
    assert not os.path.exists(p), f"{rel} exists already (start from a pristine tree)"
    open(p, "w").write(text)


timer = os.path.join(root, "drivers/clocksource/arm_arch_timer.c")
if "hydo_hvm.h" in open(timer).read():
    print("already applied (start from a pristine tree)")
    sys.exit(1)
assert "arch_timer_force_cntpct" in open(timer).read(), "apply apply-cntpct.py first"

create("include/linux/hydo_hvm.h", r"""/* SPDX-License-Identifier: GPL-2.0 */
/*
 * hydo's Mac engine: the clock page and the console's strings (Milestone 574,
 * tentative number).
 *
 * The engine's clock counts VM exits, and every trapped read of CNTPCT_EL0 is
 * one. With the clock page the guest reads the clock from memory: the n-th read
 * since the last exit gives now + n * step, the value the trapped read gives
 * when every read is an exit, and the engine adds the reads to its count of
 * exits and to its clock at the next exit. Before the vCPU runs after an exit,
 * the engine writes `now` and `room`: how many reads may stay in memory before
 * the next must be an exit (the timer's deadline, a device's completion, a
 * preemption point, the exit budget), so every interrupt comes at the exit
 * count where it came when every read was an exit. The
 * system calls of the engine's system-call clock are counted here too.
 *
 * From the version 3 the console's bytes go through the rest of the page: one
 * HVC hands the engine a whole string, and one takes up to HYDO_PV_RX bytes of
 * the host's typed input.
 *
 *   HYDO_HVC_PV        x1: the page's physical address. Returns the engine's
 *                      version: 2 the clock page, 3 the clock page and the
 *                      console's strings; below 2 the engine keeps no page.
 *   HYDO_HVC_SYSCLOCK  the system-call clock's event: the sys_k-th system call
 *                      since the last exit or read.
 *   HYDO_HVC_CONS_OUT  x1: the count of bytes in `cons`.
 *   HYDO_HVC_CONS_IN   returns the count of typed bytes the engine put in `rx`.
 */
#ifndef _LINUX_HYDO_HVM_H
#define _LINUX_HYDO_HVM_H

#include <linux/compiler.h>
#include <linux/types.h>

#define HYDO_HVC_PV		0xc6000021UL
#define HYDO_HVC_SYSCLOCK	0xc6000022UL
#define HYDO_HVC_CONS_OUT	0xc6000023UL
#define HYDO_HVC_CONS_IN	0xc6000024UL
#define HYDO_PV_CONS		3776
#define HYDO_PV_RX		256

struct hydo_pv {
	u64 now;	/* engine: the clock after the last exit, in counter ticks */
	u64 room;	/* engine: reads that may stay in memory */
	u64 reads;	/* guest: reads in memory since the last exit */
	u64 sys;	/* guest: system calls since the last exit or read */
	u64 step;	/* engine: counter ticks per exit */
	u64 sys_k;	/* engine: the k of the system-call clock */
	u64 pad[2];
	char cons[HYDO_PV_CONS];	/* guest: the console's bytes (version 3) */
	char rx[HYDO_PV_RX];		/* engine: typed input (version 3) */
};

#ifdef CONFIG_HYDO_HVM_PV
extern struct hydo_pv *hydo_pv_page;
extern bool hydo_cons_on;

static __always_inline unsigned long hydo_hvc(unsigned long f, unsigned long a)
{
	register unsigned long x0 asm("x0") = f;
	register unsigned long x1 asm("x1") = a;

	asm volatile("hvc #0" : "+r" (x0), "+r" (x1) : : "x2", "x3", "memory");
	return x0;
}

/*
 * A read of the clock from the page: true with the value in *t, or false when
 * the read must be the trapped one. On one vCPU nothing comes between the loads
 * and the stores: an interrupt comes only at an exit, and the engine keeps the
 * room at 0 while it single-steps the guest.
 */
static __always_inline bool hydo_pv_clock(u64 *t)
{
	struct hydo_pv *p = READ_ONCE(hydo_pv_page);
	u64 n;

	if (!p)
		return false;
	n = READ_ONCE(p->reads) + 1;
	if (n > READ_ONCE(p->room))
		return false;
	/* a read counts as an exit, and an exit starts the system calls' count */
	WRITE_ONCE(p->reads, n);
	WRITE_ONCE(p->sys, 0);
	*t = READ_ONCE(p->now) + n * READ_ONCE(p->step);
	return true;
}

/*
 * A system call (el0_svc, interrupts still masked): the sys_k-th one since the
 * last exit or read is the system-call clock's event, an exit that moves the
 * clock.
 */
static __always_inline void hydo_syscall_tick(void)
{
	struct hydo_pv *p = READ_ONCE(hydo_pv_page);
	u64 n;

	if (!p)
		return;
	n = READ_ONCE(p->sys) + 1;
	WRITE_ONCE(p->sys, n);
	if (n >= READ_ONCE(p->sys_k))
		hydo_hvc(HYDO_HVC_SYSCLOCK, 0);
}

/* The engine takes the console's strings (version 3 of HYDO_HVC_PV). */
static inline bool hydo_cons_active(void)
{
	return READ_ONCE(hydo_cons_on);
}
void hydo_cons_write(const char *a, unsigned int na, const char *b,
		     unsigned int nb, bool crlf);
unsigned int hydo_cons_read(const char **b);
#else
static __always_inline bool hydo_pv_clock(u64 *t)
{
	return false;
}

static __always_inline void hydo_syscall_tick(void)
{
}

static inline bool hydo_cons_active(void)
{
	return false;
}

static inline void hydo_cons_write(const char *a, unsigned int na,
				   const char *b, unsigned int nb, bool crlf)
{
}

static inline unsigned int hydo_cons_read(const char **b)
{
	return 0;
}
#endif

#endif /* _LINUX_HYDO_HVM_H */
""")

create("drivers/clocksource/hydo_hvm.c", r"""// SPDX-License-Identifier: GPL-2.0
/*
 * hydo's Mac engine: the clock page and the console's strings
 * (include/linux/hydo_hvm.h, Milestone 574, tentative number).
 */
#include <linux/build_bug.h>
#include <linux/cache.h>
#include <linux/hydo_hvm.h>
#include <linux/init.h>
#include <linux/mm.h>

static struct hydo_pv hydo_pv_area __aligned(PAGE_SIZE);
struct hydo_pv *hydo_pv_page __read_mostly;
bool hydo_cons_on __read_mostly;

/*
 * The clock page, when the engine offers it: the engine fills the page before
 * the vCPU runs again, so before the next read. Until here every read is the
 * trapped one.
 */
static int __init hydo_pv_init(void)
{
	long v;

	BUILD_BUG_ON(sizeof(struct hydo_pv) != 4096);
	v = (long)hydo_hvc(HYDO_HVC_PV, __pa_symbol(&hydo_pv_area));
	if (v < 2)
		return 0;
	hydo_cons_on = v >= 3;
	WRITE_ONCE(hydo_pv_page, &hydo_pv_area);
	return 0;
}
early_initcall(hydo_pv_init);

/*
 * The console's strings: the bytes go to the page's `cons`, and one HVC with
 * their count hands them to the engine. The caller holds the console port's
 * lock with interrupts off. The HVC's "memory" clobber keeps the copy before
 * it. crlf: a '\r' before each '\n', as the 8250 console writes a line.
 */
static void hydo_cons_flush(unsigned int k)
{
	hydo_hvc(HYDO_HVC_CONS_OUT, k);
}

static unsigned int hydo_cons_put(unsigned int k, const char *s, unsigned int n,
				  bool crlf)
{
	char *b = hydo_pv_area.cons;

	while (n--) {
		char c = *s++;

		if (k + 2 > HYDO_PV_CONS) {
			hydo_cons_flush(k);
			k = 0;
		}
		if (crlf && c == '\n')
			b[k++] = '\r';
		b[k++] = c;
	}
	return k;
}

void hydo_cons_write(const char *a, unsigned int na, const char *b,
		     unsigned int nb, bool crlf)
{
	unsigned int k = hydo_cons_put(0, a, na, crlf);

	k = hydo_cons_put(k, b, nb, crlf);
	if (k)
		hydo_cons_flush(k);
}

/*
 * The host's typed input, up to HYDO_PV_RX bytes in one exit: the engine puts
 * them in the page's `rx` and gives their count. The caller holds the console
 * port's lock.
 */
unsigned int hydo_cons_read(const char **b)
{
	unsigned long n = hydo_hvc(HYDO_HVC_CONS_IN, 0);

	*b = hydo_pv_area.rx;
	return n < HYDO_PV_RX ? n : HYDO_PV_RX;
}
""")

edit("drivers/clocksource/Makefile", [(
    "obj-$(CONFIG_ARM_ARCH_TIMER)\t\t+= arm_arch_timer.o\n",
    "obj-$(CONFIG_ARM_ARCH_TIMER)\t\t+= arm_arch_timer.o\n"
    "obj-$(CONFIG_HYDO_HVM_PV)\t\t+= hydo_hvm.o\n",
)])

edit("drivers/clocksource/Kconfig", [(
    "config ARM_ARCH_TIMER_EVTSTREAM\n",
    """config HYDO_HVM_PV
	bool "The clock page and the console's strings of hydo's Mac engine"
	depends on ARM_ARCH_TIMER_FORCE_CNTPCT
	help
	  Read the clock from a page that the VMM keeps, count the system
	  calls there, and hand the 8250 console's strings and typed input
	  through the same page, when hydo's Mac engine offers it (HVC
	  0xC6000021). Each read of the clock is then no VM exit, with the
	  values that the trapped reads give. Say N on real hardware.

config ARM_ARCH_TIMER_EVTSTREAM
""",
)])

edit("drivers/clocksource/arm_arch_timer.c", [
    ("#include <linux/ptp_kvm.h>\n", "#include <linux/ptp_kvm.h>\n#include <linux/hydo_hvm.h>\n"),
    ("""static noinstr u64 arch_counter_get_cntpct(void)
{
	return __arch_counter_get_cntpct();
}""", """static noinstr u64 arch_counter_get_cntpct(void)
{
	u64 t;

	/* hydo: the clock page (CONFIG_HYDO_HVM_PV), else the trapped read */
	if (hydo_pv_clock(&t))
		return t;
	return __arch_counter_get_cntpct();
}"""),
])

edit("arch/arm64/kernel/entry-common.c", [
    ("#include <linux/context_tracking.h>\n", "#include <linux/context_tracking.h>\n#include <linux/hydo_hvm.h>\n"),
    ("""static void noinstr el0_svc(struct pt_regs *regs)
{
	enter_from_user_mode(regs);""", """static void noinstr el0_svc(struct pt_regs *regs)
{
	/* hydo: the system-call clock in the clock page (CONFIG_HYDO_HVM_PV) */
	hydo_syscall_tick();
	enter_from_user_mode(regs);"""),
])

edit("drivers/tty/serial/8250/8250_port.c", [
    ("""#include "8250.h"

""", """#include "8250.h"

#ifdef CONFIG_HYDO_HVM_PV
#include <linux/hydo_hvm.h>

/*
 * hydo's Mac engine takes the console's whole strings (linux/hydo_hvm.h,
 * hydo_cons_write): one VM exit for a string instead of one or more for each
 * byte, and no transmitter interrupt.
 */
static inline bool hydo_cons_port(struct uart_port *port)
{
	return hydo_cons_active() &&
	       (port->iotype == UPIO_MEM || port->iotype == UPIO_MEM32) &&
	       port->mapbase == 0x09000000;
}
#else
static inline bool hydo_cons_port(struct uart_port *port)
{
	return false;
}
#endif

"""),
    ("""	if (up->dma && !up->dma->tx_dma(up))
		return;

	if (serial8250_set_THRI(up)) {""", """	if (up->dma && !up->dma->tx_dma(up))
		return;

	if (hydo_cons_port(port)) {
		/* every pending byte now, without the transmitter's interrupt */
		serial8250_tx_chars(up);
		return;
	}

	if (serial8250_set_THRI(up)) {"""),
    ("""	if (uart_circ_empty(xmit)) {
		__stop_tx(up);
		return;
	}

	count = up->tx_loadsz;""", """	if (uart_circ_empty(xmit)) {
		__stop_tx(up);
		return;
	}

	if (hydo_cons_port(port)) {
		unsigned int n = uart_circ_chars_pending(xmit);
		unsigned int n1 = CIRC_CNT_TO_END(xmit->head, xmit->tail,
						  UART_XMIT_SIZE);

		hydo_cons_write(xmit->buf + xmit->tail, n1, xmit->buf, n - n1,
				false);
		uart_xmit_advance(port, n);
		uart_write_wakeup(port);
		__stop_tx(up);
		return;
	}

	count = up->tx_loadsz;"""),
    ("""	spin_lock_irqsave(&port->lock, flags);

	status = serial_lsr_in(up);

	/*
	 * If port is stopped and there are no error conditions in the""", """	spin_lock_irqsave(&port->lock, flags);

	if (hydo_cons_port(port)) {
		/*
		 * up to HYDO_PV_RX typed bytes in one exit, without LSR and MSR;
		 * the line stays up while more wait, and the next pass takes them.
		 * Each byte has the status of a received one (UART_LSR_DR), so a
		 * tty without CREAD drops it, as serial8250_read_char's caller does.
		 */
		const char *b;
		unsigned int i, n = hydo_cons_read(&b);

		for (i = 0; i < n; i++) {
			port->icount.rx++;
			if (uart_prepare_sysrq_char(port, b[i]))
				continue;
			uart_insert_char(port, UART_LSR_DR, UART_LSR_OE, b[i],
					 TTY_NORMAL);
		}
		if (n)
			tty_flip_buffer_push(&port->state->port);
		uart_unlock_and_check_sysrq_irqrestore(port, flags);
		return 1;
	}

	status = serial_lsr_in(up);

	/*
	 * If port is stopped and there are no error conditions in the"""),
    ("""	else
		spin_lock_irqsave(&port->lock, flags);

	/*
	 *	First save the IER then disable the interrupts
	 */""", """	else
		spin_lock_irqsave(&port->lock, flags);

	if (hydo_cons_port(port)) {
		/* the whole string, without the exits of IER and LSR */
		hydo_cons_write(s, count, NULL, 0, true);
		if (locked)
			spin_unlock_irqrestore(&port->lock, flags);
		return;
	}

	/*
	 *	First save the IER then disable the interrupts
	 */"""),
])
print("applied")
