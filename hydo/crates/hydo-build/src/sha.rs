//! Milestone 456 (tentative number): SHA-256 of a build's long streams (the disk, its file
//! systems, the layers) at the speed of the machine's CPU. The digests are SHA-256's, whatever
//! code computes them.
//!
//! `sha2` uses the CPU's SHA instructions when it has them, and else its portable code. The
//! bare-metal machine's Xeon E3-1270 v6 has no SHA instructions, and there the portable code hashed
//! about 160 to 200 MB/s on one core: about 30 s of the Chatwoot example's build of 3.9 GB. On an
//! x86_64 CPU without them, [`Sha`] is `ring`'s SHA-256 (OpenSSL's code for AVX2 and BMI2),
//! about 450 MB/s there, and [`compress256`] is the assembly of `sha2-asm` (Project Nayuki's),
//! about 275 MB/s. `ring` is already in the `hydo` program for its TLS, and both compile with the
//! release's pinned C compiler. Elsewhere both are `sha2`'s.

/// Whether this CPU hashes faster with [`Sha`]'s and [`compress256`]'s other code than with
/// `sha2`'s: an x86_64 Linux CPU without the SHA instructions. The tests compare the two codes on
/// the same bytes.
#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
fn other_code() -> bool {
    static NO_SHA: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *NO_SHA.get_or_init(|| !std::arch::is_x86_feature_detected!("sha"))
}

/// A SHA-256 of one stream.
pub struct Sha(Inner);

enum Inner {
    Sha2(sha2::Sha256),
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    Ring(ring::digest::Context),
}

impl Default for Sha {
    fn default() -> Self {
        Sha::new()
    }
}

impl Sha {
    /// The fastest code on this CPU.
    pub fn new() -> Sha {
        #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
        if other_code() {
            return Sha(Inner::Ring(ring::digest::Context::new(
                &ring::digest::SHA256,
            )));
        }
        Sha::portable()
    }

    /// `sha2`'s code (the tests' reference).
    pub fn portable() -> Sha {
        use sha2::Digest;
        Sha(Inner::Sha2(sha2::Sha256::new()))
    }

    pub fn update(&mut self, b: &[u8]) {
        use sha2::Digest;
        match &mut self.0 {
            Inner::Sha2(h) => h.update(b),
            #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
            Inner::Ring(c) => c.update(b),
        }
    }

    /// The digest's 32 bytes.
    pub fn finalize(self) -> [u8; 32] {
        use sha2::Digest;
        let mut out = [0u8; 32];
        match self.0 {
            Inner::Sha2(h) => out.copy_from_slice(&h.finalize()),
            #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
            Inner::Ring(c) => out.copy_from_slice(c.finish().as_ref()),
        }
        out
    }

    /// The digest in hex.
    pub fn hex(self) -> String {
        crate::fsx::hex(&self.finalize())
    }

    /// The digest of `b` in hex.
    pub fn hex_of(b: &[u8]) -> String {
        let mut h = Sha::new();
        h.update(b);
        h.hex()
    }
}

impl std::io::Write for Sha {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.update(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// SHA-256's compression of the whole 64-byte blocks of `b` into `state` (a remainder is left
/// out), with the fastest code on this CPU.
pub fn compress256(state: &mut [u32; 8], b: &[u8]) {
    let n = b.len() / 64 * 64;
    #[cfg(all(target_arch = "x86_64", target_os = "linux"))]
    if other_code() {
        let (blocks, _) = b[..n].as_chunks::<64>();
        sha2_asm::compress256(state, blocks);
        return;
    }
    compress256_portable(state, &b[..n]);
}

/// `sha2`'s compression (the tests' reference).
pub fn compress256_portable(state: &mut [u32; 8], b: &[u8]) {
    use sha2::digest::generic_array::GenericArray;
    let n = b.len() / 64 * 64;
    let v: Vec<GenericArray<u8, sha2::digest::consts::U64>> = b[..n]
        .chunks_exact(64)
        .map(GenericArray::clone_from_slice)
        .collect();
    sha2::compress256(state, &v);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bytes of a test: every length up to two blocks and around 1 MiB, of mixed bytes.
    fn bytes(n: usize) -> Vec<u8> {
        (0..n)
            .map(|i| (i as u32).wrapping_mul(2_654_435_761).to_le_bytes()[3])
            .collect()
    }

    /// The fast code gives `sha2`'s digests and states, in one update or in pieces.
    #[test]
    fn the_fast_code_is_sha2s() {
        let mut lens: Vec<usize> = (0..=130).collect();
        lens.extend([1 << 20, (1 << 20) + 17, 3 << 20]);
        for n in lens {
            let b = bytes(n);
            let mut a = Sha::new();
            let mut p = Sha::portable();
            for c in b.chunks(1000) {
                a.update(c);
            }
            p.update(&b);
            assert_eq!(a.hex(), p.hex(), "{n} bytes");
            let (mut s1, mut s2) = ([1u32, 2, 3, 4, 5, 6, 7, 8], [1u32, 2, 3, 4, 5, 6, 7, 8]);
            compress256(&mut s1, &b);
            compress256_portable(&mut s2, &b);
            assert_eq!(s1, s2, "{n} bytes");
        }
        assert_eq!(
            Sha::hex_of(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
