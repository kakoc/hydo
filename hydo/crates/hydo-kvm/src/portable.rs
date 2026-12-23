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
//! - **The status flags that an instruction leaves undefined** ([`UNDEFINED`]): AF after AND, OR,
//!   XOR and TEST, and SF, ZF, AF and PF after MUL and IMUL. The vendors set them otherwise. The
//!   guest kernel saves RFLAGS on its stacks (`local_irq_save`), so the difference reaches RAM as
//!   well as the vCPU's RFLAGS. Milestone 457 found AF; Milestone 460 (tentative number) found ZF
//!   and PF in the RFLAGS that `remove_entity_load_avg` saved after the scheduler's
//!   multiplications, in runs on four vCPUs. Milestone 474 (tentative number) found AF in a
//!   general register: the guest kernel kept saved RFLAGS in RBP (`0x2` on Intel, `0x12` on
//!   AMD) where the Redis example's runs with a disk fault ended.
//! - **The XSAVE header's XSTATE_BV at x86-64-v3** (`guest.cpu: v3`, Milestone 460, tentative
//!   number). A v3 guest saves its FPU state with plain XSAVE in the standard format. XSAVE writes
//!   each component's state, and writes bit *i* of XSTATE_BV as the core's XINUSE\[*i*\]: whether
//!   the core tracks component *i* as possibly not in its initial state. Which components a core
//!   tracks that way is the core design's choice ([`BV_TRACKED`]), so the same guest saves other
//!   header bits on other CPUs (also on the two core kinds of a hybrid Intel CPU, Milestone 189).
//!
//! - **Stale FXSAVE images** (Milestone 538, tentative number; an image of the fingerprint epoch
//!   10 or later, [`Rules::stale`]). glibc's lazy binding saves the FPU state with FXSAVE on the
//!   thread's stack (`_dl_runtime_resolve_fxsave`: the guest's CPU has no XSAVE at x86-64-v2).
//!   The stack's next frames write over the image's MXCSR and MXCSR_MASK and leave its first 24
//!   bytes, so Intel's FIP stays in RAM where AMD wrote zeros, and no mask marks the block. A
//!   block with the x87 control word that C libraries leave, an empty register stack, a zero
//!   reserved byte, an 11-bit last opcode and zeros at the top of both pointers
//!   ([`stale_image_at`]) reads with zeros at bytes 6 to 23 too. The voting app's runs gave
//!   other fingerprints on Intel and AMD hosts by one such word.
//!
//! The portable fingerprint hashes the same parts as the host's form, in a view where each of
//! these reads as one value: every 4-byte aligned word `0x0002ffff` of RAM reads as `0x0000ffff`,
//! bytes 6 to 23 of every FXSAVE image in RAM read as zeros, the vCPU's own FIP, FDP and FOP as
//! zeros, the hidden parts of unusable segments as zeros, and DR6's host bits as set. The flags
//! [`UNDEFINED`] read as 0 in the vCPU's RFLAGS, and in every general register and every 8-byte
//! aligned word of RAM that has the shape of RFLAGS ([`flags_shape`]). In a v3 guest the bits [`BV_TRACKED`] of XSTATE_BV read as set, in the
//! vCPU's XSAVE image and in every XSAVE image in RAM ([`header_at`]). An FXSAVE
//! image is found by its own bytes ([`image_at`]): 16-byte aligned, MXCSR_MASK one of the two
//! values, MXCSR with no bit outside the larger mask, byte 5 (reserved) zero and FCW's reserved
//! bits 13 to 15 clear. The view is the same function on every host, so two runs that differ
//! only in those bytes give one portable fingerprint, and two runs that differ anywhere else
//! give two. What the view gives up: a difference confined to such a word, to those 18 bytes of a
//! block that looks like an FXSAVE image, or to bit 4 of a small number with the shape of RFLAGS
//! in RAM or in a general register is not seen. With [`Rules::stale`], neither is a difference
//! confined to bytes 6 to 23 of a 16-byte aligned block that has the shape of [`stale_image_at`],
//! for example the number 895 (`0x37f`) followed by two pointers. The voting app's RAM held
//! about 85 such blocks in 2 GiB.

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

/// The status flags of RFLAGS that the view reads as 0: PF (bit 2), AF (bit 4), ZF (bit 6) and
/// SF (bit 7), which MUL and IMUL leave undefined (AND, OR, XOR and TEST leave AF undefined). CF
/// and OF still count.
pub const UNDEFINED: u64 = (1 << 2) | AF | (1 << 6) | (1 << 7);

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

/// A word as the view reads it when it can hold saved RFLAGS: the flags [`UNDEFINED`] clear in a
/// word with the shape of RFLAGS ([`flags_shape`]), any other word as it is (the rule of RAM's
/// 8-byte words and, since Milestone 474, tentative number, of the vCPU's general registers).
pub fn flags_word(v: u64) -> u64 {
    if v & UNDEFINED != 0 && flags_shape(v) {
        v & !UNDEFINED
    } else {
        v
    }
}

/// The bits of an XSAVE header's XSTATE_BV that the view reads as set in a v3 guest: the
/// components whose initial state cores track otherwise, x87 (bit 0) and SSE (bit 1). XSAVE
/// writes their whole state either way (the legacy area), so the bits say only how the core
/// tracks them. AVX (bit 2) stays as it is: the guest decides it with VZEROUPPER.
pub const BV_TRACKED: u8 = 0x3;

/// The offset of the XSAVE header in a standard-format XSAVE image (after the 512-byte legacy
/// area, which is an FXSAVE image).
pub const HEADER: usize = 512;

/// Whether the 64 bytes at `b[h..h + 64]` have the shape of the header of a v3 guest's XSAVE
/// image: XSTATE_BV with no bit outside x87, SSE and AVX, XCOMP_BV zero (the standard format)
/// and the reserved bytes zero. The image itself is found by its legacy area ([`image_at`]),
/// [`HEADER`] bytes before.
pub fn header_at(b: &[u8], h: usize) -> bool {
    h + 64 <= b.len() && b[h] & !0x7 == 0 && b[h + 1..h + 64].iter().all(|&x| x == 0)
}

/// The page offsets of the XSAVE headers in `page` whose XSTATE_BV the view changes: a header
/// ([`header_at`], 64-byte aligned) with a bit of [`BV_TRACKED`] clear, whose image's legacy area
/// begins [`HEADER`] bytes before it, in this page or in the page before (`prev`).
fn headers<'a>(prev: Option<&'a [u8]>, page: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    all_headers(prev, page).filter(move |&h| page[h] & BV_TRACKED != BV_TRACKED)
}

/// The page offsets of every XSAVE header in `page` ([`header_at`] after an image's legacy area,
/// as [`headers`] finds them). Their XSTATE_BV words can have the shape of RFLAGS (7: x87, SSE
/// and AVX), so the flags rule leaves them alone.
fn all_headers<'a>(prev: Option<&'a [u8]>, page: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    (0..PAGE).step_by(64).filter(move |&h| {
        header_at(page, h)
            && if h >= HEADER {
                image_at(page, h - HEADER)
            } else {
                prev.is_some_and(|p| image_at(p, PAGE + h - HEADER))
            }
    })
}

/// The rules of the view that depend on the guest and on the image's fingerprint epoch.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rules {
    /// The guest is at x86-64-v3 and saves XSAVE images: their headers read as [`headers`] says.
    pub xsave: bool,
    /// Stale FXSAVE images ([`stale_image_at`]) read with zero x87 pointers, as FXSAVE images do
    /// (an image of the fingerprint epoch 10 or later, `hydo_image::EpochDefaults::kvm_stale_fxsave`,
    /// Milestone 538, tentative number).
    pub stale: bool,
}

impl Rules {
    /// The number of distinct [`Rules`] values (a RAM base keeps its portable leaves for each).
    pub const COUNT: usize = 4;

    /// This value's index below [`Rules::COUNT`].
    pub fn index(self) -> usize {
        self.xsave as usize | (self.stale as usize) << 1
    }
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

/// The x87 control word's bits that [`stale_image_at`] reads: the six exception masks (bits 0 to
/// 5, set), bit 6 (reserved, set), bit 7 (reserved, clear), the high bit of the precision
/// control (bit 9, set: double or extended precision) and bits 12 to 15 (clear). The rounding
/// control (bits 10 and 11) and the low bit of the precision control (bit 8) can be anything.
const FCW_BITS: u16 = 0xf2ff;

/// The value of [`FCW_BITS`] in a control word that [`stale_image_at`] takes: `0x037f` (the value
/// FNINIT and every C library leave), `0x027f` (double precision), and those values with
/// another rounding control.
const FCW_VALUE: u16 = 0x027f;

/// Whether the 8 bytes at `b[o..o + 8]` can begin a stale FXSAVE image ([`stale_image_at`]): an
/// x87 control word as [`FCW_BITS`] reads it, any status word, an empty register stack (the tag
/// byte 0, as the calling convention leaves it at every call, where glibc's lazy binding saves
/// the image), a zero reserved byte 5, and a last opcode of 11 bits.
fn stale_head(b: &[u8], o: usize) -> bool {
    o + 8 <= b.len()
        && rd16(b, o) & FCW_BITS == FCW_VALUE
        && b[o + 4] == 0
        && b[o + 5] == 0
        && rd16(b, o + 6) & 0xf800 == 0
}

/// Whether the 24 bytes at `b[o..o + 24]` are what is left of an FXSAVE image after its MXCSR and
/// MXCSR_MASK were written over (`o` must be 16-byte aligned in guest RAM; Milestone 538,
/// tentative number): its first 8 bytes as [`stale_head`] says, and bytes 14, 15, 22 and 23 zero.
/// Those bytes are the top of the last-instruction and last-operand pointers, which a program's
/// addresses below 2^47 leave zero in the 64-bit format, and reserved bytes in the 32-bit format.
pub fn stale_image_at(b: &[u8], o: usize) -> bool {
    o + 24 <= b.len()
        && stale_head(b, o)
        && b[o + 14..o + 16] == [0, 0]
        && b[o + 22..o + 24] == [0, 0]
}

/// Whether the page can read otherwise in the view: some 4-byte aligned word of it, or of the
/// 16 bytes before and after it, holds one of the two masks, or an 8-byte aligned word of it has
/// the shape of RFLAGS with a flag of [`UNDEFINED`] set. The common case (no such word) costs
/// one pass of word compares and no copy.
fn may_change(prev: Option<&[u8]>, page: &[u8], next: Option<&[u8]>, rules: Rules) -> bool {
    let has = |b: &[u8]| {
        b.chunks_exact(4).any(|w| {
            let v = u32::from_le_bytes([w[0], w[1], w[2], w[3]]);
            v == MASK_INTEL || v == MASK_AMD
        })
    };
    let af = page.chunks_exact(8).any(|w| {
        let v = u64::from_le_bytes([w[0], w[1], w[2], w[3], w[4], w[5], w[6], w[7]]);
        v & UNDEFINED != 0 && flags_shape(v)
    });
    // a block that can begin a stale image in the page, or in the 16 bytes before it, with a
    // pointer byte in the page (its first 8 bytes decide here; the view checks the rest)
    let stale = || {
        (0..PAGE)
            .step_by(16)
            .any(|o| stale_head(page, o) && page[o + 6..(o + 24).min(PAGE)].iter().any(|&x| x != 0))
            || prev.is_some_and(|p| {
                let e = &p[p.len() - 16..];
                stale_head(e, 0) && page[..8].iter().any(|&x| x != 0)
            })
    };
    af || has(page)
        || prev.is_some_and(|p| has(&p[p.len() - 16..]))
        || next.is_some_and(|n| has(&n[..16]))
        || (rules.xsave && headers(prev, page).next().is_some())
        || (rules.stale && stale())
}

/// The page `page` of guest RAM as the portable fingerprint reads it, given the last 16 bytes of
/// the page before (`prev`, None for the first page or a zero page) and the first 16 bytes of
/// the page after (`next`): an FXSAVE image can begin 16 bytes before a page or end its first
/// 32 bytes 16 bytes after it. `prev` is the whole page before: an XSAVE image's header can be
/// in this page and its legacy area in that one. `rules`: the guest's and the epoch's rules
/// ([`Rules`]). Returns false when the page reads as it is (`out` is then untouched), true when
/// `out` holds the view.
pub fn view(
    prev: Option<&[u8]>,
    page: &[u8],
    next: Option<&[u8]>,
    rules: Rules,
    out: &mut [u8],
) -> bool {
    let xsave = rules.xsave;
    debug_assert_eq!(page.len(), PAGE);
    debug_assert_eq!(out.len(), PAGE);
    if !may_change(prev, page, next, rules) {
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
    // the images that begin from 16 bytes before the page to 16 bytes before its end, and with
    // the epoch 10's rule what is left of an image whose mask was written over
    for o in (0..=PAGE).step_by(16) {
        if image_at(&w, o) || (rules.stale && stale_image_at(&w, o)) {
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
    // a v3 guest's XSAVE headers: the bits that cores track otherwise read as set (no such
    // header byte is a mask or has the shape of RFLAGS)
    let mut skip = Vec::new();
    if xsave {
        for h in all_headers(prev, page) {
            skip.push(h);
            if page[h] & BV_TRACKED != BV_TRACKED {
                out[h] |= BV_TRACKED;
                changed = true;
            }
        }
    }
    // RFLAGS that the guest saved: the undefined flags read as 0 (after the mask rule, which no
    // such word meets)
    for k in (0..PAGE).step_by(8) {
        if skip.contains(&k) {
            continue;
        }
        let v = u64::from_le_bytes(out[k..k + 8].try_into().unwrap());
        if v & UNDEFINED != 0 && flags_shape(v) {
            out[k..k + 8].copy_from_slice(&(v & !UNDEFINED).to_le_bytes());
            changed = true;
        }
    }
    changed
}

impl CpuState {
    /// The vCPU state as the portable fingerprint reads it (see the module): the x87 pointers and
    /// last opcode zero, the hidden parts of unusable segments zero, DR6's host bits set, the
    /// flags [`UNDEFINED`] clear in RFLAGS and in every general register with the shape of RFLAGS
    /// ([`flags_word`]), and at x86-64-v3 the bits [`BV_TRACKED`] of the XSAVE header set. The fingerprint
    /// leaves MXCSR_MASK out of every form.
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
        self.regs.rflags &= !UNDEFINED;
        // saved RFLAGS that the guest keeps in a register (Milestone 474, tentative number)
        let r = &mut self.regs;
        for v in [
            &mut r.rax, &mut r.rbx, &mut r.rcx, &mut r.rdx, &mut r.rsi, &mut r.rdi, &mut r.rsp,
            &mut r.rbp, &mut r.r8, &mut r.r9, &mut r.r10, &mut r.r11, &mut r.r12, &mut r.r13,
            &mut r.r14, &mut r.r15,
        ] {
            *v = flags_word(*v);
        }
        if self.xcr0 != 0 {
            // a v3 vCPU: its XSAVE image's header as the guest's own XSAVE images read
            if let Some(w) = self.xsave.get_mut(crate::cpu::XSTATE_BV_WORD) {
                *w |= BV_TRACKED as u32;
            }
        }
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
        read_x(prev, page, next, false)
    }

    fn read_x(prev: Option<&[u8]>, page: &[u8], next: Option<&[u8]>, xsave: bool) -> Vec<u8> {
        read_r(
            prev,
            page,
            next,
            Rules {
                xsave,
                stale: false,
            },
        )
    }

    fn read_r(prev: Option<&[u8]>, page: &[u8], next: Option<&[u8]>, rules: Rules) -> Vec<u8> {
        let mut out = vec![0u8; PAGE];
        if view(prev, page, next, rules, &mut out) {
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
        for xsave in [false, true] {
            for stale in [false, true] {
                let rules = Rules { xsave, stale };
                assert!(!view(None, &plain, None, rules, &mut out), "{rules:?}");
            }
        }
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
        // the words of Milestone 457's runs (AF) and of Milestone 460's on four vCPUs (ZF and
        // PF): AMD and Intel saved these on the guest's stacks
        for (amd, intel) in [
            (0x16u64, 0x06u64),
            (0x56, 0x46),
            (0x256, 0x246),
            (0x02, 0x46),
            (0x282, 0x202),
        ] {
            let mut a = page_with(0, &[]);
            let mut b = a.clone();
            a[0x828..0x830].copy_from_slice(&amd.to_le_bytes());
            b[0x828..0x830].copy_from_slice(&intel.to_le_bytes());
            assert_eq!(read(None, &a, None), read(None, &b, None), "{amd:#x}");
        }
        // CF, OF, IF, and words that are no RFLAGS, still count
        for (x, y) in [
            (0x47u64, 0x46u64),
            (0x846, 0x46),
            (0x246, 0x46),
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

    /// A v3 guest's XSAVE image (standard format): the legacy area as `mask`'s CPU writes it,
    /// then the header with XSTATE_BV `bv`, then the AVX state.
    fn xsave_image(mask: u32, fip: u64, bv: u8) -> [u8; 832] {
        let mut b = [0u8; 832];
        b[..512].copy_from_slice(&image(mask, fip));
        b[HEADER] = bv;
        b[576..592].copy_from_slice(&[0x77; 16]);
        b
    }

    #[test]
    fn a_v3_guests_xsave_headers_read_alike() {
        // Milestone 460 (tentative number): one core tracks the x87 state as initial (XSTATE_BV
        // 2 or 6), another does not (3 or 7)
        for (a_bv, b_bv) in [(2u8, 3u8), (6, 7), (0, 3), (4, 7), (1, 2)] {
            for at in [0, 64, 1024, PAGE - 832] {
                let a = page_with(at, &xsave_image(MASK_AMD, 0, a_bv));
                let b = page_with(at, &xsave_image(MASK_INTEL, 0x617fb2, b_bv));
                assert_eq!(
                    read_x(None, &a, None, true),
                    read_x(None, &b, None, true),
                    "bv {a_bv:#x} and {b_bv:#x} at {at}"
                );
                // a v2 guest has no XSAVE images: the header bytes count as they are
                assert_ne!(read(None, &a, None), read(None, &b, None));
            }
        }
        // AVX's bit and the AVX state still count
        let a = page_with(0, &xsave_image(MASK_INTEL, 0, 3));
        let b = page_with(0, &xsave_image(MASK_INTEL, 0, 7));
        assert_ne!(read_x(None, &a, None, true), read_x(None, &b, None, true));
        let mut c = a.clone();
        c[580] ^= 1;
        assert_ne!(read_x(None, &a, None, true), read_x(None, &c, None, true));
    }

    #[test]
    fn a_header_reads_alike_only_after_its_legacy_area() {
        // the legacy area at the end of one page, the header at the start of the next
        let mut ram_a = vec![0x11u8; 2 * PAGE];
        let mut ram_b = ram_a.clone();
        let at = PAGE - HEADER;
        ram_a[at..at + 832].copy_from_slice(&xsave_image(MASK_AMD, 0, 2));
        ram_b[at..at + 832].copy_from_slice(&xsave_image(MASK_INTEL, 0x617fb2, 3));
        let (a0, a1) = ram_a.split_at(PAGE);
        let (b0, b1) = ram_b.split_at(PAGE);
        assert_eq!(
            read_x(Some(a0), a1, None, true),
            read_x(Some(b0), b1, None, true)
        );
        assert_eq!(
            read_x(None, a0, Some(a1), true),
            read_x(None, b0, Some(b1), true)
        );
        // without the page before, the header is no header
        assert_ne!(read_x(None, a1, None, true), read_x(None, b1, None, true));
        // 64 bytes that look like a header, with no legacy area before them, read as they are
        let mut z = page_with(0, &[]);
        z[2048..2112].fill(0);
        z[2048] = 2;
        let mut out = vec![0u8; PAGE];
        assert!(!view(None, &z, None, X, &mut out));
        // a reserved byte or XCOMP_BV that is not zero: no header
        for k in [8, 63] {
            let mut a = page_with(0, &xsave_image(MASK_AMD, 0, 2));
            let mut b = page_with(0, &xsave_image(MASK_AMD, 0, 3));
            a[HEADER + k] = 1;
            b[HEADER + k] = 1;
            assert_ne!(
                read_x(None, &a, None, true),
                read_x(None, &b, None, true),
                "{k}"
            );
        }
        let mut h = [0u8; 64];
        assert!(header_at(&h, 0));
        h[0] = 7;
        assert!(header_at(&h, 0));
        h[0] = 8;
        assert!(!header_at(&h, 0));
    }

    #[test]
    fn a_v3_vcpus_header_reads_alike() {
        let v3 = |bv: u32| {
            let mut s = CpuState {
                xcr0: 7,
                xsave: vec![0u32; 1024],
                ..CpuState::default()
            };
            s.xsave[crate::cpu::XSTATE_BV_WORD] = bv;
            s
        };
        assert_ne!(v3(2).hash(0), v3(3).hash(0));
        assert_eq!(v3(2).portable().hash(0), v3(3).portable().hash(0));
        assert_eq!(v3(6).portable().hash(0), v3(7).portable().hash(0));
        assert_ne!(v3(3).portable().hash(0), v3(7).portable().hash(0));
        // a v2 vCPU's XSAVE image is not hashed beyond its legacy area, and is not changed
        let mut v2 = CpuState {
            xsave: vec![0u32; 1024],
            ..CpuState::default()
        };
        v2.xsave[crate::cpu::XSTATE_BV_WORD] = 1;
        assert_eq!(v2.clone().portable().xsave, v2.xsave);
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
        intel.regs.rflags = 0x46;
        let mut amd = CpuState::default();
        amd.regs.rflags = 0x12;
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

    /// Milestone 474 (tentative number): saved RFLAGS that the guest kernel keeps in a general
    /// register read alike (RBP `0x2` on an Intel host, `0x12` on an AMD host, where the Redis
    /// example's runs with a disk fault ended); a register that is no RFLAGS word stays.
    #[test]
    fn saved_rflags_in_a_register_read_alike() {
        let (mut intel, mut amd) = (CpuState::default(), CpuState::default());
        intel.regs.rbp = 0x2;
        amd.regs.rbp = 0x12;
        assert_ne!(intel.hash(0), amd.hash(0));
        assert_eq!(intel.clone().portable().hash(0), amd.portable().hash(0));
        for (v, want) in [(0x46, 0x2), (0x246, 0x202), (0x12, 0x2), (0x16, 0x2)] {
            assert_eq!(flags_word(v), want, "{v:#x}");
        }
        // no RFLAGS word: bit 1 clear, or a bit that RFLAGS never has
        for v in [
            0x10,
            0x14,
            0x1012,
            0x7fff_ffff_ffff_0012,
            0xffff_ffff_8100_0016,
        ] {
            assert_eq!(flags_word(v), v, "{v:#x}");
        }
        let mut other = CpuState::default();
        other.regs.r12 = 0x1000;
        assert_ne!(other.portable().hash(0), intel.portable().hash(0));
    }

    /// What is left of an FXSAVE image after the stack's next frames wrote over its MXCSR and
    /// MXCSR_MASK (Milestone 538, tentative number): bytes 24 to 31 hold a return address.
    fn stale(mask: u32, fip: u64) -> [u8; 512] {
        let mut b = image(mask, fip);
        b[24..32].copy_from_slice(&0x7f47_5198_3e4cu64.to_le_bytes());
        b
    }

    const STALE: Rules = Rules {
        xsave: false,
        stale: true,
    };

    const X: Rules = Rules {
        xsave: true,
        stale: false,
    };

    #[test]
    fn a_stale_image_reads_alike_with_the_epoch_10s_rule() {
        for at in [0, 16, 0xce0, PAGE - 512] {
            let amd = page_with(at, &stale(MASK_AMD, 0));
            let mut amd = amd;
            amd[at + 6..at + 8].fill(0); // AMD writes no last opcode either
            let intel = page_with(at, &stale(MASK_INTEL, 0x51cf_e74b));
            // the epoch 9's view: no mask, so the pointers count
            assert_ne!(read(None, &amd, None), read(None, &intel, None), "at {at}");
            assert_eq!(
                read_r(None, &amd, None, STALE),
                read_r(None, &intel, None, STALE),
                "at {at}"
            );
            // the bytes after the pointers still count
            let mut other = intel.clone();
            other[at + 24] ^= 1;
            assert_ne!(
                read_r(None, &other, None, STALE),
                read_r(None, &intel, None, STALE)
            );
        }
    }

    #[test]
    fn only_a_block_with_an_x87_control_word_is_a_stale_image() {
        // control words that the rule takes: precision double or extended, any rounding
        for fcw in [0x037fu16, 0x027f, 0x0f7f, 0x0e7f] {
            let mut i = stale(MASK_INTEL, 0x617fb2);
            i[0..2].copy_from_slice(&fcw.to_le_bytes());
            let mut j = i;
            j[8..16].fill(0);
            assert_eq!(
                read_r(None, &page_with(0, &i), None, STALE),
                read_r(None, &page_with(0, &j), None, STALE),
                "{fcw:#x}"
            );
        }
        // what the rule leaves: single precision, an exception unmasked, a reserved bit, a
        // nonzero byte 5, an opcode of more than 11 bits, a block that is not 16-byte aligned, a
        // tag byte that says a register holds a value, and the top bytes of FIP or FDP
        let cases: [(usize, usize, u8); 9] = [
            (0, 1, 0x00),  // FCW 0x007f
            (0, 0, 0x7e),  // FCW 0x037e
            (0, 1, 0x83),  // FCW 0x837f
            (0, 5, 0x01),  // byte 5
            (0, 7, 0x08),  // FOP 0x0859
            (8, 0, 0x7f),  // at 8
            (0, 4, 0x01),  // a register in the x87 stack
            (0, 15, 0x01), // the top of FIP
            (0, 22, 0x01), // the top of FDP
        ];
        for (at, k, v) in cases {
            let mut i = stale(MASK_INTEL, 0x617fb2);
            i[k] = v;
            let mut j = i;
            j[8..12].fill(0); // FIP only: the byte under test stays
            assert_ne!(
                read_r(None, &page_with(at, &i), None, STALE),
                read_r(None, &page_with(at, &j), None, STALE),
                "at {at} byte {k} {v:#x}"
            );
        }
    }

    #[test]
    fn a_stale_image_across_two_pages() {
        // the image begins 16 bytes before the end of a page: FOP and FIP in the first page,
        // FDP in the second
        let mut ram_a = vec![0x11u8; 2 * PAGE];
        let mut ram_b = ram_a.clone();
        let mut ia = stale(MASK_AMD, 0);
        ia[6..8].fill(0);
        ram_a[PAGE - 16..PAGE + 496].copy_from_slice(&ia);
        let mut ib = stale(MASK_INTEL, 0x617fb2);
        ib[16..24].copy_from_slice(&0x1234u64.to_le_bytes());
        ram_b[PAGE - 16..PAGE + 496].copy_from_slice(&ib);
        let (a0, a1) = ram_a.split_at(PAGE);
        let (b0, b1) = ram_b.split_at(PAGE);
        assert_eq!(
            read_r(None, a0, Some(a1), STALE),
            read_r(None, b0, Some(b1), STALE)
        );
        assert_eq!(
            read_r(Some(a0), a1, None, STALE),
            read_r(Some(b0), b1, None, STALE)
        );
        assert_ne!(read_r(None, a1, None, STALE), read_r(None, b1, None, STALE));
    }
}
