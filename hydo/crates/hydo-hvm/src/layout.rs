//! The guest's physical layout and the machine's constants (hvm.c).

pub const RAM_BASE: u64 = 0x4000_0000;
pub const KERNEL_IPA: u64 = RAM_BASE + 0x20_0000;
pub const DTB_IPA: u64 = RAM_BASE + 0x0800_0000;
pub const INITRD_IPA: u64 = RAM_BASE + 0x0820_0000;
pub const GICD_BASE: u64 = 0x0800_0000;
pub const GICC_BASE: u64 = 0x0801_0000;
pub const UART_BASE: u64 = 0x0900_0000;
/// non-secure physical timer: INTID 30
pub const TIMER_PPI: u32 = 14;
pub const TIMER_INTID: usize = 16 + TIMER_PPI as usize;
/// INTID 33
pub const UART_SPI: u32 = 1;
pub const UART_INTID: usize = 32 + UART_SPI as usize;
pub const NIRQ: usize = 64;
/// what the guest reads from CNTFRQ_EL0 (host value, constant)
pub const CNTFRQ: u64 = 24_000_000;
/// the console capture: 32 MiB since Milestone 334 (4 MiB before), so that a walk's filmstrip
/// and traces fit as the agent's hex lines after the verdict (hydo-control's
/// `screens::BOOT_BYTES`). Only a boot that writes more than 4 MiB of console sees the change,
/// and such a boot lost the agent's later lines before and never reached its verdict.
pub const CONSOLE_MAX: usize = 1 << 25;
/// tick jitter's tick period: CONFIG_HZ_250
pub const TJ_PERIOD: u64 = CNTFRQ / 250;
pub const TJ_MAX_EXPLICIT: usize = 32;
/// How long a due timer interrupt may wait for an exit where the guest has interrupts unmasked
/// before the engine single-steps the guest to its unmask instruction (Milestone 459, tentative
/// number; [`crate::machine::timer_starved`]), for an image built at the fingerprint epoch 8 or
/// later: one tick period, 4 ms of virtual time (1,500 exits of 64 ticks).
pub const IRQ_STARVED_TICKS: u64 = TJ_PERIOD;
/// The same for an image built at the fingerprint epoch 7 or before: one second of virtual time.
/// No recorded run of such an image has its timer interrupt wait that long, so their values stay;
/// a guest that waits so long only spins, and now goes on.
pub const IRQ_STARVED_TICKS_OLD: u64 = CNTFRQ;
pub const PCT_MAX: usize = 64;
/// the UART receive queue
pub const RXQ: usize = 4096;
/// the stage-2 protection granule (16 KiB host pages)
pub const PG: u64 = 0x4000;
/// the base of the kernel's linear map of the image (the single-step exclusive-load check) in a
/// guest kernel with 39 bits of virtual address (`KIMAGE_VADDR`: the end of the 2 GiB of modules
/// above `PAGE_END`), the kernels before the fingerprint epoch 10
pub const KIMAGE_VA: u64 = 0xffff_ffc0_8000_0000;
/// the same in a guest kernel with 48 bits of virtual address, the kernels of the fingerprint
/// epoch 10 and later (Milestone 519, tentative number)
pub const KIMAGE_VA_48: u64 = 0xffff_8000_8000_0000;

/// The guest RAM offset of the kernel image's instruction at virtual address `pc`, for the guest
/// kernels with 39 and with 48 bits of virtual address: the kernel image lies at the base of its
/// kind, and a 39-bit kernel has no address between the two bases that runs code of its image.
pub fn kimage_offset(pc: u64) -> Option<u64> {
    let base = if pc >= KIMAGE_VA {
        KIMAGE_VA
    } else if pc >= KIMAGE_VA_48 {
        KIMAGE_VA_48
    } else {
        return None;
    };
    Some(pc - base + (KERNEL_IPA - RAM_BASE))
}

pub const BOOTARGS: &str =
    "console=ttyS0 earlycon=uart8250,mmio,0x09000000 clocksource.arm_arch_timer.evtstrm=0 \
nokaslr rdinit=/init loglevel=7 random.trust_bootloader=on";

/// Stop reasons of the run loop (`STOP_*`).
pub const STOP_MARKER: i32 = 1;
pub const STOP_HALT: i32 = 2;
pub const STOP_IDLE: i32 = 3;
pub const STOP_LIMIT: i32 = 4;
pub const STOP_SPIN: i32 = 5;
/// Milestone 313: a data disk request of `hang=` without a release waited `HANG_LIMIT_S` of
/// guest time.
pub const STOP_HUNG: i32 = 6;
/// Milestone 449: a counter loop proven infinite outside the rewind mode. It ends the run as a
/// SPIN that only the rewind mode resolves, so the host runs the schedule again in that mode; a
/// plain [`STOP_SPIN`] (no loop proven) it does not run again.
pub const STOP_SPIN_COUNTER: i32 = 7;
/// Milestone 462 (tentative number): a phase of a run used up its host time (`HVM_WALL_SECS`,
/// `--run-limit SECS`; off by default). The run ends there with no end state.
pub const STOP_HOST_TIME: i32 = 8;
/// Milestone 514 (tentative number): a SPIN with the vCPU in a loop of user code whose address
/// the engine found ([`crate::loops`]); the host runs the schedule again with the address in
/// `loop=`. The addresses are `Vmm::loops_found`.
pub const STOP_SPIN_LOOP: i32 = 9;

#[cfg(test)]
mod tests {
    use super::*;

    /// Milestone 519 (tentative number): the kernel's `_text` of the kernels with 39 and with 48
    /// bits of virtual address is the first byte of the image in RAM, and an address of neither
    /// image has no offset.
    #[test]
    fn kimage_offset_of_both_kernels() {
        let text = KERNEL_IPA - RAM_BASE;
        assert_eq!(kimage_offset(0xffff_ffc0_8000_0000), Some(text));
        assert_eq!(kimage_offset(0xffff_ffc0_8001_0010), Some(text + 0x1_0010));
        assert_eq!(kimage_offset(0xffff_8000_8000_0000), Some(text));
        assert_eq!(kimage_offset(0xffff_8000_8001_0010), Some(text + 0x1_0010));
        assert_eq!(kimage_offset(0x0000_ffff_8000_0000), None);
        assert_eq!(kimage_offset(0xffff_0000_0000_0000), None);
    }
}
