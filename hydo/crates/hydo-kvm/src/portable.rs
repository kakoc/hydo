//! Fingerprints that do not depend on the host's CPU vendor (Milestone 457, tentative number;
//! docs/design/kvm-engine.md, "Fingerprints across CPU vendors").
//!
//! A run of one schedule makes the same VM exits at the same instructions on an AMD and on an
//! Intel host: the guest sees one CPUID table, one clock and one set of devices everywhere. Its
//! end state still differs in a few bytes that the CPU itself writes, and the guest never decides
//! anything by them:
//!
//! - **MXCSR_MASK.** Every FXSAVE writes the CPU's mask of the MXCSR bits it supports at byte 28
//!   of the image: `0x0000ffff` on Intel, `0x0002ffff` on AMD (bit 17, the misaligned-SSE mode).
//!   The guest kernel copies it into its `mxcsr_feature_mask` at boot, and every task's saved
//!   FPU state, every signal frame and every FXSAVE of a user program holds it.
//! - **The x87 last-instruction and last-operand pointers and the last opcode** (FIP, FDP, FOP,
//!   bytes 6 to 23 of an FXSAVE image). Intel stores the last x87 instruction's address there;
//!   AMD stores zeros unless an x87 exception is pending.
//! - **The hidden parts of unusable segment registers** (a null DS, ES or SS): Intel keeps a
//!   limit of `0xffffffff` and the D/B and G bits, AMD zeros.
//! - **DR6's bits 11 and 16** ([`crate::cpu::DR6_HOST_BITS`], Milestone 252).
//! - **The auxiliary-carry flag AF** (RFLAGS bit 4) after an instruction that leaves it undefined,
//!   such as AND, OR, XOR and TEST: the vendors set it otherwise. The guest kernel saves RFLAGS on
//!   its stacks (`local_irq_save`), so the difference reaches RAM as well as the vCPU's RFLAGS.
//!
//! The portable fingerprint hashes the same parts as the host's form, in a view where each of
//! these reads as one value: every 4-byte aligned word `0x0002ffff` of RAM reads as `0x0000ffff`,
//! bytes 6 to 23 of every FXSAVE image in RAM read as zeros, the vCPU's own FIP, FDP and FOP as
//! zeros, the hidden parts of unusable segments as zeros, and DR6's host bits as set. AF reads as
//! 0 in the vCPU's RFLAGS and in every 8-byte aligned word of RAM that has the shape of RFLAGS
//! ([`flags_shape`]). An FXSAVE
//! image is found by its own bytes ([`image_at`]): 16-byte aligned, MXCSR_MASK one of the two
//! values, MXCSR with no bit outside the larger mask, byte 5 (reserved) zero and FCW's reserved
//! bits 13 to 15 clear. The view is the same function on every host, so two runs that differ
//! only in those bytes give one portable fingerprint, and two runs that differ anywhere else
//! give two. What the view gives up: a difference confined to such a word, to those 18 bytes of a
//! block that looks like an FXSAVE image, or to bit 4 of a small number with the shape of RFLAGS
//! is not seen.

use crate::cpu::{CpuState, DR6_HOST_BITS};

/// A page of guest RAM.
pub const PAGE: usize = 4096;

/// MXCSR_MASK as an Intel CPU's FXSAVE writes it.
pub const MASK_INTEL: u32 = 0x0000_ffff;

/// MXCSR_MASK as an AMD CPU's FXSAVE writes it (bit 17: the misaligned-SSE mode).
pub const MASK_AMD: u32 = 0x0002_ffff;

/// The bytes of an FXSAVE image that the view reads as zeros: FOP (6..8), FIP (8..16) and FDP
/// (16..24), in the 64-bit format; in the 32-bit format the same bytes hold FIP, FCS, FDP and FDS.
pub const POINTERS: std::ops::Range<usize> = 6..24;

/// RFLAGS bit 4, the auxiliary-carry flag AF.
pub const AF: u64 = 1 << 4;

/// The bits that are 0 in every RFLAGS value the guest kernel saves: bits 22 to 63, the reserved
/// bits 3, 5 and 15, IOPL (12 and 13), NT (14), VM (17), VIF and VIP (19 and 20).
const NOT_FLAGS: u64 = !0x3f_ffff
    | (1 << 3)
    | (1 << 5)
    | (1 << 15)
    | (0x3 << 12)
    | (1 << 14)
    | (1 << 17)
    | (0x3 << 19);

/// Whether the word `v` has the shape of an RFLAGS value that the guest saved: bit 1 (always 1)
/// set and every bit of [`NOT_FLAGS`] clear.
pub fn flags_shape(v: u64) -> bool {
    v & 2 != 0 && v & NOT_FLAGS == 0
}

/// The portable fingerprint's name, at the start of its hash (the host's form starts with
/// `hydo-kvm-v1`), so that no portable fingerprint equals a fingerprint of the host's form.
pub const PREFIX: &[u8] = b"hydo-kvm-p1";

fn rd16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}

fn rd32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]])
}

/// Whether the 32 bytes at `b[o..o + 32]` begin an FXSAVE image (`o` must be 16-byte aligned in
/// guest RAM).
pub fn image_at(b: &[u8], o: usize) -> bool {
    if o + 32 > b.len() {
        return false;
    }
    let mask = rd32(b, o + 28);
    (mask == MASK_INTEL || mask == MASK_AMD)
        && rd32(b, o + 24) & !MASK_AMD == 0
        && b[o + 5] == 0
        && rd16(b, o) & 0xe000 == 0
}

/// Whether the page can read otherwise in the view: some 4-byte aligned word of it, or of the
/// 16 bytes before and after it, holds one of the two masks, or an 8-byte aligned word of it has
/// the shape of RFLAGS with AF set. The common case (no such word) costs
/// one pass of word compares and no copy.
fn may_change(prev: Option<&[u8]>, page: &[u8], next: Option<&[u8]>) -> bool {
    let has = |b: &[u8]| {
        b.chunks_exact(4).any(|w| {
            let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            v == MASK_INTEL || v == MASK_AMD
        })
    };
    let af = page.chunks_exact(8).any(|w| {
        let v = u64::from_le_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]]);
        v & AF != 0 && flags_shape(v)
    });
    af || has(page)
        || prev.is_some_and(|p| has(&p[p.len() - 16..]))
        || next.is_some_and(|n| has(&n[..16]))
}

/// The page `page` of guest RAM as the portable fingerprint reads it, given the last 16 bytes of
/// the page before (`prev`, None for the first page or a zero page) and the first 16 bytes of
/// the page after (`next`): an FXSAVE image can begin 16 bytes before a page or end its first
/// 32 bytes 16 bytes after it. Returns false when the page reads as it is (`out` is then
/// untouched), true when `out` holds the view.
pub fn view(prev: Option<&[u8]>, page: &[u8], next: Option<&[u8]>, out: &mut [u8]) -> bool {
    debug_assert_eq!(page.len(), PAGE);
    debug_assert_eq!(out.len(), PAGE);
    if !may_change(prev, page, next) {
        return false;
    }
    // the window: 16 bytes before the page, the page, 16 bytes after (zeros where there is none)
    let mut w = [0u8; PAGE + 32];
    if let Some(p) = prev {
        w[..16].copy_from_slice(&p[p.len() - 16..]);
    }
    w[16..16 + PAGE].copy_from_slice(page);
    if let Some(n) = next {
        w[16 + PAGE..].copy_from_slice(&n[..16]);
    }
    out.copy_from_slice(page);
    let mut changed = false;
    // the images that begin from 16 bytes before the page to 16 bytes before its end
    for o in (0..=PAGE).step_by(16) {
        if image_at(&w, o) {
            for i in POINTERS {
                let x = o + i; // in the window
                if (16..16 + PAGE).contains(&x) && out[x - 16] != 0 {
                    out[x - 16] = 0;
                    changed = true;
                }
            }
        }
    }
    for k in (0..PAGE).step_by(4) {
        if rd32(out, k) == MASK_AMD {
            out[k..k + 4].copy_from_slice(&MASK_INTEL.to_le_bytes());
            changed = true;
        }
    }
    // RFLAGS that the guest saved: AF reads as 0 (after the mask rule, which no such word meets)
    for k in (0..PAGE).step_by(8) {
        let v = u64::from_le_bytes(out[k..k + 8].try_into().unwrap());
        if v & AF != 0 && flags_shape(v) {
            out[k..k + 8].copy_from_slice(&(v & !AF).to_le_bytes());
            changed = true;
        }
    }
    changed
}

impl CpuState {
    /// The vCPU state as the portable fingerprint reads it (see the module): the x87 pointers and
    /// last opcode zero, the hidden parts of unusable segments zero, DR6's host bits set, AF clear. The
    /// fingerprint leaves MXCSR_MASK out of every form.
    pub fn portable(mut self) -> CpuState {
        self.debugregs.dr6 |= DR6_HOST_BITS;
        let s = &mut self.sregs;
        for g in [
            &mut s.cs, &mut s.ds, &mut s.es, &mut s.fs, &mut s.gs, &mut s.ss, &mut s.tr, &mut s.ldt,
        ] {
            if g.unusable != 0 {
                g.limit = 0;
                g.type_ = 0;
                g.present = 0;
                g.dpl = 0;
                g.db = 0;
                g.s = 0;
                g.l = 0;
                g.g = 0;
                g.avl = 0;
            }
        }
        self.regs.rflags &= !AF;
        self.fpu.last_opcode = 0;
        self.fpu.last_ip = 0;
        self.fpu.last_dp = 0;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An FXSAVE image as `mask`'s CPU writes it, with `fip` as FIP.
    fn image(mask: u32, fip: u64) -> [u8; 512] {
        let mut b = [0u8; 512];
        b[0..2].copy_from_slice(&0x037fu16.to_le_bytes());
        b[6..8].copy_from_slice(&0x0559u16.to_le_bytes());
        b[8..16].copy_from_slice(&fip.to_le_bytes());
        b[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
        b[28..32].copy_from_slice(&mask.to_le_bytes());
        b[160..176].copy_from_slice(&[0x5a; 16]);
        b
    }

    fn page_with(at: usize, img: &[u8]) -> Vec<u8> {
        let mut p: Vec<u8> = (0..PAGE).map(|i| (i * 7 % 251) as u8 | 1).collect();
        let n = img.len().min(PAGE - at);
        p[at..at + n].copy_from_slice(&img[..n]);
        p
    }

    fn read(prev: Option<&[u8]>, page: &[u8], next: Option<&[u8]>) -> Vec<u8> {
        let mut out = vec![0u8; PAGE];
        if view(prev, page, next, &mut out) {
            out
        } else {
            page.to_vec()
        }
    }

    #[test]
    fn an_amd_and_an_intel_image_read_alike() {
        for at in [0, 16, 64, 2048, PAGE - 512] {
            let amd = page_with(at, &image(MASK_AMD, 0));
            let intel = page_with(at, &image(MASK_INTEL, 0x617fb2));
            assert_ne!(amd, intel);
            assert_eq!(read(None, &amd, None), read(None, &intel, None), "at {at}");
            // the rest of the image stays in the view
            let mut other = page_with(at, &image(MASK_INTEL, 0x617fb2));
            other[at + 160] ^= 1;
            assert_ne!(read(None, &other, None), read(None, &intel, None));
        }
    }

    #[test]
    fn a_lone_mask_word_reads_as_intels() {
        // the guest kernel's mxcsr_feature_mask
        let mut a = page_with(0, &[]);
        let mut b = a.clone();
        a[400..404].copy_from_slice(&MASK_AMD.to_le_bytes());
        b[400..404].copy_from_slice(&MASK_INTEL.to_le_bytes());
        assert_eq!(read(None, &a, None), read(None, &b, None));
        assert_eq!(read(None, &a, None)[400..404], MASK_INTEL.to_le_bytes());
    }

    #[test]
    fn other_bytes_still_count() {
        let a = page_with(0, &image(MASK_INTEL, 5));
        let mut b = a.clone();
        b[4] ^= 0x80; // FTW
        assert_ne!(read(None, &a, None), read(None, &b, None));
        let mut c = a.clone();
        c[24] ^= 1; // MXCSR
        assert_ne!(read(None, &a, None), read(None, &c, None));
        // a page without either mask is read as it is, with no copy
        let plain = page_with(0, &[]);
        let mut out = vec![0u8; PAGE];
        assert!(!view(None, &plain, None, &mut out));
    }

    #[test]
    fn what_is_no_image_keeps_its_pointer_bytes() {
        // MXCSR with a bit outside the masks: no image, so bytes 6..24 count
        let mut i = image(MASK_INTEL, 0x617fb2);
        i[27] = 0x80;
        let mut j = i;
        j[8..16].copy_from_slice(&0u64.to_le_bytes());
        assert_ne!(
            read(None, &page_with(0, &i), None),
            read(None, &page_with(0, &j), None)
        );
        // not 16-byte aligned: no image
        let a = page_with(8, &image(MASK_INTEL, 0x617fb2));
        let b = page_with(8, &image(MASK_INTEL, 0));
        assert_ne!(read(None, &a, None), read(None, &b, None));
    }

    #[test]
    fn an_image_across_two_pages() {
        // an image 16 bytes before the end of a page: FOP and FIP in the first page, FDP, MXCSR
        // and the mask in the second
        let mut ram_a = vec![0x11u8; 2 * PAGE];
        let mut ram_b = ram_a.clone();
        ram_a[PAGE - 16..PAGE + 496].copy_from_slice(&image(MASK_AMD, 0));
        let mut ib = image(MASK_INTEL, 0x617fb2);
        ib[16..24].copy_from_slice(&0x1234u64.to_le_bytes());
        ram_b[PAGE - 16..PAGE + 496].copy_from_slice(&ib);
        let (a0, a1) = ram_a.split_at(PAGE);
        let (b0, b1) = ram_b.split_at(PAGE);
        assert_eq!(read(None, a0, Some(a1)), read(None, b0, Some(b1)));
        assert_eq!(read(Some(a0), a1, None), read(Some(b0), b1, None));
        // without the neighbours the pages differ
        assert_ne!(read(None, a0, None), read(None, b0, None));
    }

    #[test]
    fn saved_rflags_read_alike_but_other_words_do_not() {
        // the words of Milestone 457's runs: AMD and Intel saved these on the guest's stacks
        for (amd, intel) in [(0x16u64, 0x06u64), (0x56, 0x46), (0x256, 0x246)] {
            let mut a = page_with(0, &[]);
            let mut b = a.clone();
            a[0x828..0x830].copy_from_slice(&amd.to_le_bytes());
            b[0x828..0x830].copy_from_slice(&intel.to_le_bytes());
            assert_eq!(read(None, &a, None), read(None, &b, None), "{amd:#x}");
        }
        // other flags, and words that are no RFLAGS, still count
        for (x, y) in [
            (0x46u64, 0x06u64),
            (0x18, 0x08),
            (0x1_0000_0016, 0x1_0000_0006),
        ] {
            let mut a = page_with(0, &[]);
            let mut b = a.clone();
            a[0x828..0x830].copy_from_slice(&x.to_le_bytes());
            b[0x828..0x830].copy_from_slice(&y.to_le_bytes());
            assert_ne!(read(None, &a, None), read(None, &b, None), "{x:#x}");
        }
        assert!(flags_shape(0x246) && flags_shape(0x2) && !flags_shape(0x10) && !flags_shape(0x2e));
    }

    #[test]
    fn the_vcpu_reads_alike() {
        let mut intel = CpuState::default();
        intel.fpu.last_ip = 0x617fb2;
        intel.fpu.last_opcode = 0x559;
        intel.sregs.ds.unusable = 1;
        intel.sregs.ds.limit = 0xffff_ffff;
        intel.sregs.ds.db = 1;
        intel.sregs.ds.g = 1;
        intel.debugregs.dr6 = 0xfffe_07f0;
        intel.regs.rflags = 0x6;
        let mut amd = CpuState::default();
        amd.regs.rflags = 0x16;
        amd.sregs.ds.unusable = 1;
        amd.debugregs.dr6 = 0xffff_0ff0;
        assert_ne!(intel.hash(0), amd.hash(0));
        assert_eq!(intel.portable().hash(0), amd.portable().hash(0));
        // a usable segment keeps its hidden parts
        let mut a = CpuState::default();
        a.sregs.cs.limit = 0xffff_ffff;
        assert_ne!(
            a.clone().portable().hash(0),
            CpuState::default().portable().hash(0)
        );
    }
}
