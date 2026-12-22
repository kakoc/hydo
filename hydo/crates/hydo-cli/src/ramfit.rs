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
//!
//! Milestone 487 (tentative number): every run's resource account reads `MemTotal` and
//! `MemAvailable` from the guest's memory at each stop (`resources.json`, no replay), so `hydo
//! run` and `hydo explore` say when `guest.ram_mib` is far above the need ([`far_above`]), and
//! `hydo onboard --auto` gives a new manifest the suggestion before its first exploration. The
//! services' peaks between the stops are not in the account; the room of a quarter covers them.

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
///
/// Milestone 509 (tentative number): unpacked as the guest's tmpfs holds it, each file in whole
/// pages of 4 KiB ([`cpio_pages`]). The archive's bytes alone left out the last page of every
/// small file: a root of about 889 MiB got "2048 is enough", and at 2048 its boot stopped with
/// `Initramfs unpacking failed`, where `hydo build --check` had asked for 2560.
pub fn initramfs_sizes(image: &std::path::Path) -> Option<(u64, u64)> {
    if !image.to_string_lossy().ends_with(".cpio.gz") {
        return None;
    }
    let f = std::fs::File::open(image).ok()?;
    let zipped = f.metadata().ok()?.len();
    let d = flate2::read::MultiGzDecoder::new(std::io::BufReader::new(f));
    let n = cpio_pages(d)?;
    Some((n.div_ceil(1 << 20), zipped.div_ceil(1 << 20)))
}

/// The bytes that the files of a `newc` cpio stream take in a tmpfs: each entry's data in whole
/// pages of 4 KiB. A stream that is not a cpio archive counts its bytes. None when it cannot be
/// read.
pub fn cpio_pages(mut r: impl std::io::Read) -> Option<u64> {
    use std::io::Read;
    const PAGE: u64 = 4096;
    let pad4 = |n: u64| (4 - n % 4) % 4;
    let mut total = 0u64;
    let mut head = [0u8; 110];
    let mut got = 0usize;
    while got < head.len() {
        match r.read(&mut head[got..]) {
            Ok(0) => break,
            Ok(k) => got += k,
            Err(_) => return None,
        }
    }
    if got < 6 || !(head.starts_with(b"070701") || head.starts_with(b"070702")) {
        // not a cpio archive: its bytes
        let rest = std::io::copy(&mut r, &mut std::io::sink()).ok()?;
        return Some(got as u64 + rest);
    }
    loop {
        if got < head.len() {
            return Some(total);
        }
        let field = |i: usize| -> Option<u64> {
            let t = std::str::from_utf8(&head[6 + 8 * i..14 + 8 * i]).ok()?;
            u64::from_str_radix(t, 16).ok()
        };
        let size = field(6)?;
        let name_len = field(11)?;
        let mut name = vec![0u8; (name_len + pad4(110 + name_len)) as usize];
        r.read_exact(&mut name).ok()?;
        if name.starts_with(b"TRAILER!!!") {
            // the kernel takes concatenated archives: go on after the trailer's padding
            let mut skip = Vec::new();
            r.by_ref().read_to_end(&mut skip).ok()?;
            let rest = skip.iter().position(|b| *b != 0);
            return match rest {
                Some(i) => Some(total + cpio_pages(&skip[i..])?),
                None => Some(total),
            };
        }
        total += size.div_ceil(PAGE) * PAGE;
        let skip = size + pad4(size);
        let n = std::io::copy(&mut r.by_ref().take(skip), &mut std::io::sink()).ok()?;
        if n < skip {
            return None;
        }
        got = 0;
        while got < head.len() {
            match r.read(&mut head[got..]) {
                Ok(0) => break,
                Ok(k) => got += k,
                Err(_) => return None,
            }
        }
        if got > 0 && got < head.len() {
            return None;
        }
    }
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

/// The account of a run's resources (`resources.json`) whose guest used the most memory:
/// (`MemTotal`, `MemAvailable`) in KiB. None when no account read the guest's memory.
pub fn account_memory(resources: &serde_json::Value) -> Option<(u64, u64)> {
    resources["accounts"]
        .as_array()?
        .iter()
        .filter_map(|a| {
            let m = &a["memory"];
            Some((m["total_kib"].as_u64()?, m["available_kib"].as_u64()?))
        })
        .max_by_key(|(t, a)| t.saturating_sub(*a))
}

/// The suggestion for a guest of `ram` MiB from the accounts of its runs: the most memory one
/// stop used, and the root's archive `root` at boot. None without a reading.
pub fn from_accounts<'a>(
    ram: u64,
    accounts: impl IntoIterator<Item = &'a serde_json::Value>,
    root: Option<(u64, u64)>,
) -> Option<RamFit> {
    let (t, a) = accounts
        .into_iter()
        .filter_map(account_memory)
        .max_by_key(|(t, a)| t.saturating_sub(*a))?;
    Some(fit(ram, t, a, 0, root))
}

/// Whether a guest of `ram` MiB is far above the suggestion `f`: the suggestion is at most two
/// thirds of it and at least 512 MiB less. A guest that is only a little larger is left alone,
/// because a new size changes every fingerprint of the image.
pub fn far_above(ram: u64, f: &RamFit) -> bool {
    f.ram + 512 <= ram && f.ram * 3 <= ram * 2
}

/// The line that `hydo run` prints after a run `run` whose guest is far above its need (without
/// `--memory`); `mac`: on the Mac, whether its engine shares RAM bases (`HVM_RAM_SHARE`), to name
/// the explorer's workers. None when it is not far above or the run read no memory.
pub fn run_note(run: &hydo_results::Run, mac: Option<bool>) -> Option<String> {
    // Milestone 509 (tentative number): only a run that passed measured what the system needs.
    // A run that stopped before a service started used less, and a coding agent that followed
    // "1536 is enough (now 2304)" from such a run got a root that did not fit at the next build.
    if run.verdict.kind != "ok" {
        return None;
    }
    let ram = run.engine.as_ref()?.ram_mib?;
    let res = serde_json::to_value(run.resources.as_ref()?).ok()?;
    let f = from_accounts(ram, [&res], None)?;
    if !far_above(ram, &f) {
        return None;
    }
    // the root's archive only when the run's need leaves the guest far above it
    let root = run
        .image
        .as_ref()
        .and_then(|i| initramfs_sizes(std::path::Path::new(&i.path)));
    let f = from_accounts(ram, [&res], root)?;
    if !far_above(ram, &f) {
        return None;
    }
    Some(format!(
        "{}{}",
        line(&f, ram)?,
        change_note(ram, f.ram, mac)
    ))
}

/// What a new size gives and costs: the explorer's workers on this Mac, and the fingerprints.
pub fn change_note(now: u64, then: u64, mac: Option<bool>) -> String {
    let workers = if let Some(shared) = mac {
        let (a, b) = mac_workers(now, then, shared);
        if b > a {
            format!(" ({b} workers at {then} MiB on this Mac now, {a} at {now} MiB)")
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    format!(
        "{workers}. A new guest.ram_mib changes the image's fingerprints, so set it before you \
         record any (hydo guide services)"
    )
}

/// The Mac engine's workers that this machine fits at the guest sizes `now` and `then` MiB, by
/// memory and hardware threads ([`hydo_engine::hvm::worker_memory`]); `shared` as the engine's
/// `HVM_RAM_SHARE`.
pub fn mac_workers(now: u64, then: u64, shared: bool) -> (usize, usize) {
    (
        hydo_engine::hvm::worker_memory(now, shared).machine_workers(),
        hydo_engine::hvm::worker_memory(then, shared).machine_workers(),
    )
}

/// The line that `hydo explore` prints at its end when its guest is far above what its runs used
/// (the accounts in `<out>/consoles/*resources.json`); `mac` as for [`run_note`]. None when it is
/// not far above, or no run read the guest's memory.
pub fn explore_note(out: &std::path::Path, mac: Option<bool>) -> Option<String> {
    let Ok(hydo_results::Results::Exploration { doc: Some(doc), .. }) = hydo_results::read_dir(out)
    else {
        return None;
    };
    let ram = doc.engine.ram_mib?;
    let mut res = Vec::new();
    for e in std::fs::read_dir(out.join("consoles")).ok()?.flatten() {
        if e.file_name().to_string_lossy().ends_with("resources.json") {
            if let Some(v) = std::fs::read(e.path())
                .ok()
                .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
            {
                res.push(v);
            }
        }
    }
    let f = from_accounts(ram, &res, None)?;
    if !far_above(ram, &f) {
        return None;
    }
    let root = initramfs_sizes(std::path::Path::new(&doc.image.path));
    let f = from_accounts(ram, &res, root)?;
    if !far_above(ram, &f) {
        return None;
    }
    let l = line(&f, ram)?.replacen(
        "hydo: memory: ",
        &format!("hydo explore: memory ({} runs read): ", res.len()),
        1,
    );
    Some(format!("{l}{}", change_note(ram, f.ram, mac)))
}

/// On the Mac, whether its engine shares RAM bases (`HVM_RAM_SHARE`); None elsewhere.
pub fn mac_sharing(ctx: &crate::ctx::Ctx) -> Option<bool> {
    (ctx.platform != crate::ctx::Platform::Linux)
        .then(|| !hydo_config::hvm::Options::from_env(&ctx.config.env).no_ram_share)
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

    /// Milestone 487 (tentative number): the accounts' largest use decides, and only a guest
    /// far above it is named.
    #[test]
    fn the_accounts_give_the_suggestion() {
        let acc =
            |t: u64, a: u64| serde_json::json!({"memory": {"total_kib": t, "available_kib": a}});
        let r1 = serde_json::json!({"accounts": [acc(2_960 * 1024, 2_660 * 1024), {"at": "end"}]});
        let r2 = serde_json::json!({"accounts": [acc(2_960 * 1024, 2_460 * 1024)]});
        assert_eq!(account_memory(&r1), Some((2_960 * 1024, 2_660 * 1024)));
        assert_eq!(
            account_memory(&serde_json::json!({"accounts": [{"at": "end"}]})),
            None
        );
        let f = from_accounts(3072, [&r1, &r2], None).unwrap();
        // 500 MiB used, the kernel's 112, the room's 256
        assert_eq!((f.used, f.kernel, f.room, f.ram), (500, 112, 256, 1024));
        assert!(far_above(3072, &f));
        assert!(!far_above(1280, &f));
        assert!(far_above(1536, &f));
        assert!(!far_above(1400, &f), "less than 512 MiB above");
        let g = fit(4096, 3_960 * 1024, 2_460 * 1024, 0, None);
        assert_eq!(g.ram, 2048);
        assert!(
            !far_above(2816, &g),
            "512 MiB above but more than two thirds"
        );
        assert!(from_accounts(3072, [&serde_json::json!({})], None).is_none());
    }

    /// Milestone 509 (tentative number): a failed run says nothing about a smaller guest.
    #[test]
    fn only_a_run_that_passed_suggests_a_smaller_guest() {
        let run = |kind: &str| -> hydo_results::Run {
            serde_json::from_value(serde_json::json!({
                "v": 1, "type": "run", "schedule": "disk=none | run",
                "engine": {"backend": "hvm", "ram_mib": 3072},
                "verdict": {"kind": kind, "text": "HYDO-ORACLE"},
                "fingerprints": {"fp": "0", "wfp": "0"},
                "resources": {"accounts": [{"at": "end", "point": "end", "memory":
                    {"total_kib": 2_960 * 1024, "available_kib": 2_660 * 1024}}]}
            }))
            .unwrap()
        };
        let ok = run_note(&run("ok"), None).expect("a run that passed far above its use");
        assert!(
            ok.starts_with("hydo: memory: guest.ram_mib: 768 is enough (now 3072)"),
            "{ok}"
        );
        assert_eq!(run_note(&run("error"), None), None);
        assert_eq!(run_note(&run("violation"), None), None);
    }

    /// Milestone 509 (tentative number): a cpio archive counts each file in whole pages.
    #[test]
    fn a_cpio_root_counts_whole_pages() {
        fn entry(out: &mut Vec<u8>, name: &str, data: &[u8]) {
            let pad4 = |n: usize| (4 - n % 4) % 4;
            let n = name.len() + 1;
            let mut h = String::from("070701");
            for v in [0, 0o100644, 0, 0, 1, 0, data.len(), 0, 0, 0, 0, n, 0] {
                h.push_str(&format!("{v:08X}"));
            }
            out.extend_from_slice(h.as_bytes());
            out.extend_from_slice(name.as_bytes());
            out.push(0);
            out.extend(std::iter::repeat_n(0u8, pad4(110 + n)));
            out.extend_from_slice(data);
            out.extend(std::iter::repeat_n(0u8, pad4(data.len())));
        }
        let mut a = Vec::new();
        entry(&mut a, "etc", b"");
        entry(&mut a, "etc/a", b"x");
        entry(&mut a, "etc/b", &[1u8; 5000]);
        entry(&mut a, "TRAILER!!!", b"");
        a.extend([0u8; 512]);
        // one page for a byte, two for 5,000 bytes, none for the directory
        assert_eq!(cpio_pages(&a[..]), Some(3 * 4096));
        // a second archive after the first one's trailer counts too
        let mut two = a.clone();
        let mut b = Vec::new();
        entry(&mut b, "big", &[2u8; 9000]);
        entry(&mut b, "TRAILER!!!", b"");
        two.extend(b);
        assert_eq!(cpio_pages(&two[..]), Some(6 * 4096));
        // bytes that are no archive count as they are
        assert_eq!(cpio_pages(&[7u8; 300][..]), Some(300));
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
