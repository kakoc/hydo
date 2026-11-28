//! `DUMP <path>` (docs/design/inspect-stacks.md): the state of a stop for `hydo inspect stacks`,
//! written to a file in the format of the hvx engine's dump (`hydo_hvx::dump`), which
//! `hydo_contracts::stacks::mem::Dump` reads:
//!
//! ```text
//! HYDODUMP 1\n
//! {"arch":"x86_64","engine":"kvm","vcpus":[{"rip":...,"cr3":...},...],"ram":[{"gpa":0,"len":...,"off":4096}]}\n
//! (zero bytes up to the first range's offset)
//! the guest's RAM, range after range, each at its offset; a page of zeros is a hole of the file
//! ```
//!
//! It only reads: each vCPU's registers (`KVM_GET_REGS`, `KVM_GET_SREGS`) and the guest RAM this
//! process maps. The guest, its clock and the run's stops stay as they were. A read of a page
//! that the guest never touched maps the zero page, whose bytes the fingerprint hashes as before
//! (`crate::mem::Mem::tree_hash` hashes a page by its bytes), so nothing of it reaches a
//! fingerprint.

use crate::abi::{kvm_regs, kvm_sregs};
use crate::layout::ram_blocks;
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::FileExt;

/// The page size of the holes: a page of zeros is not written.
const PAGE: usize = 4096;

/// One vCPU's registers as the dump's JSON names them (the keys of hvx's dump; `exits` is the
/// engine's clock where hvx writes its `icount`).
pub fn vcpu_json(r: &kvm_regs, sr: &kvm_sregs, exits: u64) -> String {
    let pairs: [(&str, u64); 26] = [
        ("rax", r.rax),
        ("rbx", r.rbx),
        ("rcx", r.rcx),
        ("rdx", r.rdx),
        ("rsi", r.rsi),
        ("rdi", r.rdi),
        ("rbp", r.rbp),
        ("rsp", r.rsp),
        ("r8", r.r8),
        ("r9", r.r9),
        ("r10", r.r10),
        ("r11", r.r11),
        ("r12", r.r12),
        ("r13", r.r13),
        ("r14", r.r14),
        ("r15", r.r15),
        ("rip", r.rip),
        ("rflags", r.rflags),
        ("cr0", sr.cr0),
        ("cr3", sr.cr3),
        ("cr4", sr.cr4),
        ("efer", sr.efer),
        ("cs", sr.cs.selector as u64),
        ("fs_base", sr.fs.base),
        ("gs_base", sr.gs.base),
        ("exits", exits),
    ];
    let body: Vec<String> = pairs.iter().map(|(k, v)| format!("\"{k}\":{v}")).collect();
    format!("{{{}}}", body.join(","))
}

/// Write the dump of guest RAM `ram` (the engine's buffer, laid out by [`ram_blocks`]) and of the
/// vCPUs `cpus` (vCPU 0 first, as JSON objects of [`vcpu_json`]) to `path`; the file's length.
pub fn write(ram: &[u8], cpus: &[String], path: &str) -> Result<u64, String> {
    let mut off = PAGE as u64;
    let mut ranges = Vec::new();
    let mut place = Vec::new();
    for (gpa, at, len) in ram_blocks(ram.len() as u64) {
        ranges.push(format!("{{\"gpa\":{gpa},\"len\":{len},\"off\":{off}}}"));
        place.push((at, len, off));
        off += len.div_ceil(PAGE as u64) * PAGE as u64;
    }
    let head = format!(
        "HYDODUMP 1\n{{\"arch\":\"x86_64\",\"engine\":\"kvm\",\"vcpus\":[{}],\"ram\":[{}]}}\n",
        cpus.join(","),
        ranges.join(",")
    );
    if head.len() > PAGE {
        return Err(format!("{path}: a header of {} bytes", head.len()));
    }
    let mut f = File::create(path).map_err(|e| format!("{path}: {e}"))?;
    f.write_all(head.as_bytes())
        .map_err(|e| format!("{path}: {e}"))?;
    for (at, len, foff) in place {
        let src = &ram[at as usize..(at + len) as usize];
        for (i, page) in src.chunks(PAGE).enumerate() {
            if page.iter().all(|&b| b == 0) {
                continue;
            }
            f.write_all_at(page, foff + (i * PAGE) as u64)
                .map_err(|e| format!("{path}: {e}"))?;
        }
    }
    f.set_len(off).map_err(|e| format!("{path}: {e}"))?;
    Ok(off)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hydo_contracts::stacks::mem::{Dump, Phys};

    #[test]
    fn the_stacks_reader_reads_a_kvm_dump() {
        let d = std::env::temp_dir().join(format!("hydo-kvm-dump-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let p = d.join("x.dump");
        let mut ram = vec![0u8; 4 * PAGE];
        ram[PAGE + 5] = 7;
        let r = kvm_regs {
            rip: 0xffff_ffff_8100_0000,
            rsp: 0x1000,
            ..kvm_regs::default()
        };
        let mut s = kvm_sregs {
            cr3: 0x5000,
            ..kvm_sregs::default()
        };
        s.cs.selector = 0x33;
        let cpus = vec![vcpu_json(&r, &s, 42), vcpu_json(&r, &s, 42)];
        let n = write(&ram, &cpus, p.to_str().unwrap()).unwrap();
        assert_eq!(n, (PAGE + 4 * PAGE) as u64);
        let dump = Dump::open(&p).unwrap();
        assert_eq!(
            (dump.arch.as_str(), dump.engine.as_str()),
            ("x86_64", "kvm")
        );
        assert_eq!(dump.vcpus.len(), 2);
        let c = &dump.vcpus[0];
        assert_eq!(c.get("rip"), 0xffff_ffff_8100_0000);
        assert_eq!(
            (c.get("cr3"), c.get("cs"), c.get("rsp")),
            (0x5000, 0x33, 0x1000)
        );
        assert_eq!(c.get("exits"), 42);
        let mut b = [0u8; 8];
        assert!(dump.read(PAGE as u64, &mut b));
        assert_eq!(b, [0, 0, 0, 0, 0, 7, 0, 0]);
        assert!(!dump.read(4 * PAGE as u64, &mut b), "past guest RAM");
        // a page of zeros is a hole of the file
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::MetadataExt;
            assert!(std::fs::metadata(&p).unwrap().blocks() * 512 < n);
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
