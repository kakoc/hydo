//! `DUMP <path>` (docs/design/inspect-stacks.md, Milestone 418, tentative number): the state of a
//! stop for `hydo inspect stacks` and the resource account, written to a file in the format of
//! the hvx and KVM engines' dumps, which `hydo_contracts::stacks::mem::Dump` reads:
//!
//! ```text
//! HYDODUMP 1\n
//! {"arch":"arm64","engine":"hvm","vcpus":[{"pc":...,"ttbr1_el1":...},...],"ram":[{"gpa":1073741824,"len":...,"off":4096}]}\n
//! (zero bytes up to the first range's offset)
//! the guest's RAM at its offset; a page of zeros is a hole of the file
//! ```
//!
//! It only reads: the vCPU's registers (`Vmm::vtake`, as the fingerprint reads them) and the
//! guest RAM this process maps. The guest, its clock and the run's stops stay as they were. A read
//! of a page that the guest never touched maps a page of zeros on the host, whose bytes the
//! fingerprint hashes as before, so nothing of it reaches a fingerprint.

use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt;

/// The page size of the holes: a page of zeros is not written.
const PAGE: usize = 4096;

/// The names of arm64's general registers in the dump.
const X: [&str; 31] = [
    "x0", "x1", "x2", "x3", "x4", "x5", "x6", "x7", "x8", "x9", "x10", "x11", "x12", "x13", "x14",
    "x15", "x16", "x17", "x18", "x19", "x20", "x21", "x22", "x23", "x24", "x25", "x26", "x27",
    "x28", "x29", "x30",
];

/// The registers of one vCPU that the dump keeps, besides x0 to x30.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Regs {
    pub x: [u64; 31],
    pub pc: u64,
    pub cpsr: u64,
    pub sp_el0: u64,
    pub sp_el1: u64,
    pub ttbr0_el1: u64,
    pub ttbr1_el1: u64,
    pub tcr_el1: u64,
    pub tpidr_el1: u64,
    pub elr_el1: u64,
    pub spsr_el1: u64,
    pub esr_el1: u64,
    pub far_el1: u64,
}

/// One vCPU's registers as the dump's JSON names them. `sp` is the stack pointer the vCPU uses
/// (SP_EL1 at EL1 with `SPSel` set, else SP_EL0); `exits` is the engine's clock.
pub fn vcpu_json(r: &Regs, exits: u64) -> String {
    let el = (r.cpsr >> 2) & 3;
    let sp = if el >= 1 && r.cpsr & 1 == 1 {
        r.sp_el1
    } else {
        r.sp_el0
    };
    let mut pairs: Vec<(&str, u64)> = X.iter().copied().zip(r.x).collect();
    pairs.extend([
        ("sp", sp),
        ("pc", r.pc),
        ("cpsr", r.cpsr),
        ("sp_el0", r.sp_el0),
        ("sp_el1", r.sp_el1),
        ("ttbr0_el1", r.ttbr0_el1),
        ("ttbr1_el1", r.ttbr1_el1),
        ("tcr_el1", r.tcr_el1),
        ("tpidr_el1", r.tpidr_el1),
        ("elr_el1", r.elr_el1),
        ("spsr_el1", r.spsr_el1),
        ("esr_el1", r.esr_el1),
        ("far_el1", r.far_el1),
        ("exits", exits),
    ]);
    let body: Vec<String> = pairs.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
    format!("{{{}}}", body.join(","))
}

/// The dump's header: its first two lines, for guest RAM `ram` at guest-physical `base` and the
/// vCPUs `cpus`.
pub fn header(ram: &[u8], base: u64, cpus: &[String]) -> Result<String, String> {
    let off = PAGE as u64;
    let len = ram.len() as u64;
    let head = format!(
        "HYDODUMP 1\n{{\"arch\":\"arm64\",\"engine\":\"hvm\",\"vcpus\":[{}],\"ram\":[{{\"gpa\":{base},\"len\":{len},\"off\":{off}}}]}}\n",
        cpus.join(",")
    );
    if head.len() > PAGE {
        return Err(format!("a header of {} bytes", head.len()));
    }
    Ok(head)
}

/// Milestone 511 (tentative number): the resource account of the stop of guest RAM `ram` (at
/// `base`) and the vCPUs `cpus`, read from the RAM in this process with the guest kernel's
/// `System.map` and BTF (`kernel`, parsed once per engine) and written to `path` as JSON; the
/// file's length. It reads the bytes that [`write`] would write, so the account is the one the
/// host reads from the dump file, and nothing is written but the account.
pub fn resources(
    ram: &[u8],
    base: u64,
    cpus: &[String],
    kernel: &hydo_contracts::stacks::Parsed,
    path: &str,
) -> Result<u64, String> {
    let head = header(ram, base, cpus)?;
    let d = hydo_contracts::stacks::mem::Dump::in_memory(head.as_bytes(), ram)?;
    let a = hydo_contracts::stacks::resources::read_parsed(&d, kernel)?;
    let text = serde_json::to_string(&a).map_err(|e| format!("the account: {e}"))?;
    std::fs::write(path, &text).map_err(|e| format!("{path}: {e}"))?;
    Ok(text.len() as u64)
}

/// Write the dump of guest RAM `ram` (at guest-physical `base`) and of the vCPUs `cpus` (vCPU 0
/// first, as JSON objects of [`vcpu_json`]) to `path`; the file's length.
pub fn write(ram: &[u8], base: u64, cpus: &[String], path: &str) -> Result<u64, String> {
    let off = PAGE as u64;
    let len = ram.len() as u64;
    let head = header(ram, base, cpus).map_err(|e| format!("{path}: {e}"))?;
    let mut f = File::create(path).map_err(|e| format!("{path}: {e}"))?;
    f.write_all(head.as_bytes())
        .map_err(|e| format!("{path}: {e}"))?;
    // each run of pages that are not zero in one write, its zero pages holes of the file. A
    // write per page and a byte-wise compare took about 10 s for a guest of 5,888 MiB at a run's
    // end (Milestones 486 and 487, tentative numbers)
    let mut run: Option<usize> = None;
    let pages = ram.len().div_ceil(PAGE);
    for i in 0..=pages {
        let zero =
            i == pages || hydo_hvx::fnv::is_zero(&ram[i * PAGE..((i + 1) * PAGE).min(ram.len())]);
        match (zero, run) {
            (false, None) => run = Some(i),
            (true, Some(s)) => {
                let bytes = &ram[s * PAGE..(i * PAGE).min(ram.len())];
                f.write_all_at(bytes, off + (s * PAGE) as u64)
                    .map_err(|e| format!("{path}: {e}"))?;
                run = None;
            }
            _ => {}
        }
    }
    let end = off + len.div_ceil(PAGE as u64) * PAGE as u64;
    f.set_len(end).map_err(|e| format!("{path}: {e}"))?;
    Ok(end)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydo_contracts::stacks::mem::{Arch, Dump, Phys};

    /// Milestone 487 (tentative number): runs of pages written at once read back as the RAM.
    #[test]
    fn runs_of_pages_read_back() {
        let d = std::env::temp_dir().join(format!("hydo-hvm-dump-runs-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("x.dump");
        let base = 0x4000_0000u64;
        let mut ram = vec![0u8; 7 * PAGE];
        for (i, v) in [(1usize, 1u8), (2, 2), (4, 4), (6, 6)] {
            ram[i * PAGE + 3] = v;
        }
        write(
            &ram,
            base,
            &[vcpu_json(&Regs::default(), 0)],
            p.to_str().unwrap(),
        )
        .unwrap();
        let dump = Dump::open(&p).unwrap();
        for i in 0..7 {
            let mut b = [9u8; PAGE];
            assert!(dump.read(base + (i * PAGE) as u64, &mut b));
            assert_eq!(&b[..], &ram[i * PAGE..(i + 1) * PAGE], "page {i}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_stacks_reader_reads_a_mac_dump() {
        let d = std::env::temp_dir().join(format!("hydo-hvm-dump-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("x.dump");
        let base = 0x4000_0000u64;
        let mut ram = vec![0u8; 4 * PAGE];
        ram[PAGE + 5] = 7;
        let mut r = Regs {
            pc: 0xffff_ffc0_8001_0000,
            cpsr: 0x3c5, // EL1h
            sp_el0: 0xffff_ff80_0123_0000,
            sp_el1: 0xffff_ff80_0456_0000,
            ttbr1_el1: 0x4123_4000,
            tcr_el1: 25 << 16 | 25,
            ..Regs::default()
        };
        r.x[29] = 0xffff_ff80_0456_0100;
        let n = write(&ram, base, &[vcpu_json(&r, 42)], p.to_str().unwrap()).unwrap();
        assert_eq!(n, (PAGE + 4 * PAGE) as u64);
        let dump = Dump::open(&p).unwrap();
        assert_eq!((dump.arch.as_str(), dump.engine.as_str()), ("arm64", "hvm"));
        let c = &dump.vcpus[0];
        assert_eq!(c.get("pc"), 0xffff_ffc0_8001_0000);
        assert_eq!(c.get("sp"), 0xffff_ff80_0456_0000, "EL1h uses SP_EL1");
        assert_eq!(c.get("x29"), 0xffff_ff80_0456_0100);
        assert_eq!(c.get("ttbr1_el1"), 0x4123_4000);
        assert_eq!(
            Arch::arm64_of_tcr(c.get("tcr_el1")),
            Arch::Arm64 { va_bits: 39 }
        );
        assert_eq!(c.get("exits"), 42);
        let mut b = [0u8; 8];
        assert!(dump.read(base + PAGE as u64, &mut b));
        assert_eq!(b, [0, 0, 0, 0, 0, 7, 0, 0]);
        assert!(!dump.read(0, &mut b), "below guest RAM");
        assert!(!dump.read(base + 4 * PAGE as u64, &mut b), "past guest RAM");
        // at EL0 the stack pointer is SP_EL0
        r.cpsr = 0;
        assert!(vcpu_json(&r, 0).contains(&format!("\"sp\":{}", r.sp_el0)));
        let _ = std::fs::remove_dir_all(&d);
    }
}
