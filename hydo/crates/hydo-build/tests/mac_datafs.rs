//! Milestone 475 (tentative number): hydo-build's own empty ext4 file system
//! ([`hydo_build::emptyfs`]) against the static arm64 mke2fs of the Mac release in its helper VM,
//! byte for byte. Each size is made both ways with a UUID and a seed of its own, the time fields
//! are zeroed as `hydo build` zeroes them, and the two files must be equal; then `lost+found` is
//! removed from both (a service's volume, Milestone 422), and they must be equal again.
//!
//! It boots one helper VM for each size, so it runs only on a Mac with an unpacked Mac release and
//! no other VM of the Mac engine:
//!
//! ```text
//! HVM_RAM_SHARE=0 HYDO_TEST_MAC_RELEASE=<release> cargo test -p hydo-build --test it \
//!     mac_datafs:: -- --ignored --nocapture
//! ```
//!
//! `HYDO_TEST_MAC_MIBS` replaces the list of sizes (`64,100-120,1280`), and
//! `HYDO_TEST_MAC_WORK` names the folder for the files (the temporary directory by default; the
//! largest size needs 6 GiB there for a moment).

use crate::tmpdir::TmpDir;
use hydo_build::{emptyfs, image};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// The default sizes: every size from the smallest to 300 MiB (one to three groups, the last
/// group dropped or kept, and the larger tables of the "small" file systems), the boundary of the
/// "small" profile at 512 MiB, the sizes that the examples use, and larger ones to the largest.
fn default_sizes() -> Vec<u64> {
    let mut v: Vec<u64> = (emptyfs::MIN_MIB..=300).collect();
    v.extend(500..=530);
    v.extend([
        640, 768, 1000, 1024, 1025, 1280, 1792, 2047, 2048, 2049, 3000, 3328, 4096, 5000, 6143,
        6144,
    ]);
    v
}

fn sizes() -> Vec<u64> {
    let Ok(s) = std::env::var("HYDO_TEST_MAC_MIBS") else {
        return default_sizes();
    };
    let mut v = Vec::new();
    for part in s.split(',').filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => v.extend(a.parse::<u64>().unwrap()..=b.parse::<u64>().unwrap()),
            None => v.push(part.parse().unwrap()),
        }
    }
    v
}

/// Waits, for an hour at most, until no VM of the Mac engine runs (one VM at a time on a Mac).
fn wait_for_no_vm() {
    let t = Instant::now();
    loop {
        let out = std::process::Command::new("ps")
            .args(["-axo", "comm"])
            .output()
            .expect("ps");
        let running = String::from_utf8_lossy(&out.stdout)
            .lines()
            .any(|l| l == "hydo-hvm" || l.ends_with("/hydo-hvm"));
        if !running {
            return;
        }
        assert!(
            t.elapsed() < Duration::from_secs(3600),
            "another VM of the Mac engine ran for an hour"
        );
        std::thread::sleep(Duration::from_secs(5));
    }
}

/// The first blocks of 4 KiB where `a` and `b` differ (all of them when the sizes differ).
fn differing_blocks(a: &Path, b: &Path) -> Vec<u64> {
    let (mut fa, mut fb) = (
        std::fs::File::open(a).unwrap(),
        std::fs::File::open(b).unwrap(),
    );
    if fa.metadata().unwrap().len() != fb.metadata().unwrap().len() {
        return vec![u64::MAX];
    }
    let (mut ba, mut bb) = (vec![0u8; 1 << 20], vec![0u8; 1 << 20]);
    let (mut at, mut out) = (0u64, Vec::new());
    loop {
        let n = fa.read(&mut ba).unwrap();
        if n == 0 {
            return out;
        }
        fb.read_exact(&mut bb[..n]).unwrap();
        for (k, (x, y)) in ba[..n].chunks(4096).zip(bb[..n].chunks(4096)).enumerate() {
            if x != y && out.len() < 8 {
                out.push(at / 4096 + k as u64);
            }
        }
        at += n as u64;
    }
}

#[test]
#[ignore = "boots the Mac release's helper VM for each size: a Mac with HYDO_TEST_MAC_RELEASE"]
fn the_empty_file_system_has_the_bytes_of_the_helper_vms_mke2fs() {
    let rel = PathBuf::from(std::env::var("HYDO_TEST_MAC_RELEASE").expect(
        "HYDO_TEST_MAC_RELEASE: an unpacked Mac release (guest/mke2fs, bin/hydo-hvm, hv/hvm)",
    ));
    let engine = rel.join("bin/hydo-hvm");
    let dir = match std::env::var("HYDO_TEST_MAC_WORK") {
        Ok(w) => TmpDir::fresh(PathBuf::from(w).join("mac-datafs")),
        Err(_) => TmpDir::new("hydo-mac-datafs"),
    };
    let (vm, own) = (dir.join("vm.img"), dir.join("own.img"));
    let (mut same, mut left, mut differ) = (0, Vec::new(), Vec::new());
    let (mut vm_secs, mut own_secs) = (0f64, 0f64);
    for mib in sizes() {
        let uuid = image::uuid_from(&format!("mac-datafs-{mib}"), "data");
        let seed = image::uuid_from(&format!("mac-datafs-{mib}"), "data-hash");
        let t = Instant::now();
        if !emptyfs::write(&own, mib, &uuid, &seed).unwrap() {
            left.push(mib);
            continue;
        }
        own_secs += t.elapsed().as_secs_f64();
        wait_for_no_vm();
        let t = Instant::now();
        image::mac_mkfs_vm(&rel, &engine, &vm, mib, &uuid, &seed, true)
            .unwrap_or_else(|e| panic!("{mib} MiB: the helper VM failed: {e:?}"));
        vm_secs += t.elapsed().as_secs_f64();
        let mut bad = Vec::new();
        for f in [&vm, &own] {
            image::zero_times(f, true).unwrap();
        }
        bad.extend(differing_blocks(&vm, &own));
        if bad.is_empty() {
            for f in [&vm, &own] {
                image::remove_lost_found(f).unwrap();
                image::zero_times(f, true).unwrap();
            }
            bad.extend(differing_blocks(&vm, &own));
        }
        if bad.is_empty() {
            same += 1;
        } else {
            eprintln!("mac_datafs: {mib} MiB differs in the blocks {bad:?}");
            differ.push(mib);
        }
        let _ = std::fs::remove_file(&vm);
        let _ = std::fs::remove_file(&own);
    }
    eprintln!(
        "mac_datafs: {same} sizes the same ({vm_secs:.1} s in the helper VM, {own_secs:.2} s in hydo-build), {} left to the helper VM {left:?}",
        left.len()
    );
    assert!(differ.is_empty(), "sizes that differ: {differ:?}");
    assert!(same > 0, "no size compared");
}
