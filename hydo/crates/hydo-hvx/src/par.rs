//! Milestone 467: the large copies and scans of guest RAM and of a disk (a VM's making, a
//! snapshot, a restore), on several threads. Each thread takes its own part of the bytes, so the
//! result is the same bytes in the same order as one thread's; only the host's time changes. A
//! copy into the module's pages also takes the pages' first-touch faults, which the threads take
//! side by side.

/// Below this many bytes one thread does the work.
pub const PAR_MIN: usize = 64 << 20;

/// At most this many threads for one copy or scan.
pub const PAR_MAX: usize = 4;

/// The threads for `len` bytes: 1 below [`PAR_MIN`], else the machine's threads up to
/// [`PAR_MAX`].
pub fn threads(len: usize) -> usize {
    if len < PAR_MIN {
        return 1;
    }
    std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, PAR_MAX)
}

/// Copy the byte ranges `runs` (`(offset, length)`, ascending, apart) of `src` into the same
/// places of `dst`, as `dst[o..o + n].copy_from_slice(&src[o..o + n])` for each would.
pub fn copy_runs(dst: &mut [u8], src: &[u8], runs: &[(usize, usize)]) {
    let total: usize = runs.iter().map(|r| r.1).sum();
    copy_runs_on(dst, src, runs, threads(total));
}

/// [`copy_runs`] on `n` threads (1: in this thread).
pub fn copy_runs_on(dst: &mut [u8], src: &[u8], runs: &[(usize, usize)], n: usize) {
    if n <= 1 {
        for &(o, len) in runs {
            dst[o..o + len].copy_from_slice(&src[o..o + len]);
        }
        return;
    }
    // equal parts of dst, cut at 4 KiB; each thread copies the pieces of the runs in its part
    let part = dst.len().div_ceil(n).next_multiple_of(4096).max(4096);
    std::thread::scope(|s| {
        for (k, d) in dst.chunks_mut(part).enumerate() {
            let lo = k * part;
            let hi = lo + d.len();
            s.spawn(move || {
                for &(o, len) in runs {
                    let (a, b) = (o.max(lo), (o + len).min(hi));
                    if a < b {
                        d[a - lo..b - lo].copy_from_slice(&src[a..b]);
                    }
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_on_threads_is_the_copy_on_one() {
        let len = PAR_MIN + 3 * 4096 + 77;
        let src: Vec<u8> = (0..len).map(|i| (i * 7 + i / 4096) as u8).collect();
        let runs = vec![
            (0, 5),
            (4096, 4096 * 9),
            (len / 4 - 100, 300),
            (len / 2, len / 3),
            (len - 50, 50),
        ];
        let mut one = vec![0u8; len];
        for &(o, n) in &runs {
            one[o..o + n].copy_from_slice(&src[o..o + n]);
        }
        let mut many = vec![0u8; len];
        copy_runs(&mut many, &src, &runs);
        assert!(one == many);
    }
}
