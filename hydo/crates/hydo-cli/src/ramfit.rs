//! The `guest.ram_mib` that `hydo run --memory` suggests (Milestone 485). On the Mac engine a
//! smaller guest makes each run faster: one run of MySQL 8.4 took 36 s of host time at 1,024 MiB
//! and 50 s to 54 s at 3,072 MiB, the same schedule with the same work. A smaller guest also lets
//! `hydo explore` run more workers, which count twice the guest's RAM each while the Mac's RAM
//! bases are not shared. The sum of the services' peaks alone is too little: on the Mac the root
//! lives in guest RAM, and at boot the kernel needs room to unpack it.
//!
//! The suggestion is the larger of two needs, in steps of 256 MiB:
//!
//! - the run's: what the guest used at the run's end (`MemTotal - MemAvailable`, the root in
//!   RAM, the services, and the memory the kernel cannot give back), what the services' peaks
//!   add to that, what the kernel keeps of the RAM (`ram_mib - MemTotal`), and room of a quarter
//!   of the use, at least 256 MiB, for the page cache and the workload;
//! - the boot's, for a root in an initramfs: [`hydo_build::oci::ram_for_initramfs`] of the
//!   archive's size unpacked and compressed.

/// What the guest used, in MiB, and the suggestion that follows from it.
#[derive(Debug, PartialEq, Eq)]
pub struct RamFit {
    /// The suggested `guest.ram_mib`.
    pub ram: u64,
    /// `MemTotal - MemAvailable` at the run's end.
    pub used: u64,
    /// What the services' peaks add to their use at the end.
    pub peaks_more: u64,
    /// What the kernel keeps of the guest's RAM (`ram_mib - MemTotal`).
    pub kernel: u64,
    /// The room for the page cache and the workload.
    pub room: u64,
    /// The RAM that the root's archive needs at boot (0: no root in an initramfs).
    pub boot: u64,
}

/// The suggestion for a guest of `ram` MiB whose `MemTotal` and `MemAvailable` were `total_kib`
/// and `avail_kib` at the run's end, whose services' peaks were `peaks_more_kib` above their use
/// then, and whose initramfs root is `root` = (unpacked MiB, compressed MiB), if any.
pub fn fit(
    ram: u64,
    total_kib: u64,
    avail_kib: u64,
    peaks_more_kib: u64,
    root: Option<(u64, u64)>,
) -> RamFit {
    let used = total_kib.saturating_sub(avail_kib).div_ceil(1024);
    let peaks_more = peaks_more_kib.div_ceil(1024);
    let kernel = ram.saturating_sub(total_kib / 1024);
    let room = ((used + peaks_more) / 4).max(256);
    let boot = root
        .map(|(u, z)| hydo_build::oci::ram_for_initramfs(u, z))
        .unwrap_or(0);
    let need = (kernel + used + peaks_more + room).max(boot);
    let max = hydo_manifest::RAM_MIB_MAX as u64;
    RamFit {
        ram: (need.div_ceil(256) * 256).clamp(512, max),
        used,
        peaks_more,
        kernel,
        room,
        boot,
    }
}

/// The sizes of an initramfs archive `image` (a `.cpio.gz`) in MiB: unpacked and compressed.
/// None for another image, or when it cannot be read.
pub fn initramfs_sizes(image: &std::path::Path) -> Option<(u64, u64)> {
    use std::io::Read;
    if !image.to_string_lossy().ends_with(".cpio.gz") {
        return None;
    }
    let f = std::fs::File::open(image).ok()?;
    let zipped = f.metadata().ok()?.len();
    let mut d = flate2::read::MultiGzDecoder::new(std::io::BufReader::new(f));
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        match d.read(&mut buf) {
            Ok(0) => break,
            Ok(k) => n += k as u64,
            Err(_) => return None,
        }
    }
    Some((n.div_ceil(1 << 20), zipped.div_ceil(1 << 20)))
}

/// The line that `hydo run --memory` prints for `f` in a guest of `ram` MiB; None when the
/// suggestion is the guest's own size.
pub fn line(f: &RamFit, ram: u64) -> Option<String> {
    if f.ram == ram {
        return None;
    }
    let boot = if f.boot > 0 {
        format!(
            "; the root's archive needs {} MiB to unpack at boot (the root lives in guest RAM)",
            f.boot
        )
    } else {
        String::new()
    };
    let parts = format!(
        "the guest used {} MiB at the run's end, the services' peaks add {} MiB, the kernel keeps \
         {} MiB, and {} MiB is room for the page cache and the workload{boot}",
        f.used, f.peaks_more, f.kernel, f.room
    );
    Some(if f.ram < ram {
        format!(
            "hydo: memory: guest.ram_mib: {} is enough (now {ram}): {parts}. On the Mac engine a \
             smaller guest makes each run faster and lets hydo explore run more workers",
            f.ram
        )
    } else {
        format!(
            "hydo: memory: give the guest guest.ram_mib: {} or more (now {ram}): {parts}",
            f.ram
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_and_the_boot_both_count() {
        // a 3,072 MiB guest with a root of 300 MiB in RAM, 500 MiB in use at the end and 100 MiB
        // more at the peaks: about 1,000 MiB at run time, and the root unpacks in 1,024
        let f = fit(
            3072,
            2_960 * 1024,
            2_460 * 1024,
            100 * 1024,
            Some((300, 100)),
        );
        assert_eq!(
            (f.used, f.peaks_more, f.kernel, f.room),
            (500, 100, 112, 256)
        );
        assert_eq!(f.boot, 1024);
        assert_eq!(f.ram, 1024);
        let l = line(&f, 3072).unwrap();
        assert!(
            l.starts_with("hydo: memory: guest.ram_mib: 1024 is enough (now 3072)"),
            "{l}"
        );
        assert!(
            l.contains("the root's archive needs 1024 MiB to unpack at boot"),
            "{l}"
        );
        // a root of 800 MiB: the boot decides
        let f = fit(3072, 2_960 * 1024, 2_460 * 1024, 0, Some((800, 220)));
        assert_eq!(
            f.ram,
            hydo_build::oci::ram_for_initramfs(800, 220).div_ceil(256) * 256
        );
        assert!(f.ram > 1024);
        // the guest's own size: no line; a guest too small is told to grow
        let f = fit(1024, 950 * 1024, 900 * 1024, 0, None);
        assert_eq!(f.ram, 512);
        let f = fit(1024, 950 * 1024, 100 * 1024, 300 * 1024, None);
        assert_eq!(f.ram, 1536);
        assert!(line(&f, 1024).unwrap().contains("or more (now 1024)"));
        assert_eq!(line(&f, 1536), None);
    }

    #[test]
    fn an_initramfs_is_measured_unpacked_and_compressed() {
        use std::io::Write;
        let d = std::env::temp_dir().join(format!("hydo-ramfit-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let p = d.join("x-arm64.cpio.gz");
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        e.write_all(&vec![7u8; 3 << 20]).unwrap();
        std::fs::write(&p, e.finish().unwrap()).unwrap();
        assert_eq!(initramfs_sizes(&p), Some((3, 1)));
        std::fs::write(d.join("x.img"), b"x").unwrap();
        assert_eq!(initramfs_sizes(&d.join("x.img")), None);
        let _ = std::fs::remove_dir_all(&d);
    }
}
