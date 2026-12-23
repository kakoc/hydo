//! Milestone 324: the image services' roots against where the engine keeps them. A user's four
//! services of one 1.2 GB image gave four roots in the initramfs, which did not fit in the Mac's
//! guest RAM, and hvx takes at most 4 GiB of root and data disk together. The estimate reads the
//! size of each layer without unpacking it (a gzip layer records its unpacked size in its last 4
//! bytes), so `--check` gives the same warning as a build, before anything is unpacked.

use crate::tmpdir::TmpDir;
use serde_json::{json, Value};
use std::path::Path;
use std::process::Command;

/// A `docker save` archive of one image whose one gzip layer holds a file of `mib` MiB of
/// zeros, for both architectures (`big-amd64.docker.tar`, `big-arm64.docker.tar`).
fn big_image(dir: &Path, mib: u64) {
    let tree = dir.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    // written, not sparse: a tar of a sparse file holds only its data
    std::fs::write(tree.join("blob"), vec![0u8; (mib << 20) as usize]).unwrap();
    // COPYFILE_DISABLE: macOS's tar adds an entry `._blob` with the file's extended attributes
    let st = Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .arg("-C")
        .arg(&tree)
        .arg("-czf")
        .arg(dir.join("layer.tar.gz"))
        .arg("blob")
        .status()
        .unwrap();
    assert!(st.success());
    for (arch, file) in [("amd64", "big-amd64"), ("arm64", "big-arm64")] {
        let a = dir.join(format!("a-{arch}"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::copy(dir.join("layer.tar.gz"), a.join("layer.tar.gz")).unwrap();
        let config = json!({
            "architecture": arch, "os": "linux",
            "config": {"Cmd": ["/bin/sh"]},
            "rootfs": {"type": "layers", "diff_ids": ["sha256:0000"]}
        });
        std::fs::write(a.join("config.json"), config.to_string()).unwrap();
        let man =
            json!([{"Config": "config.json", "RepoTags": ["big:1"], "Layers": ["layer.tar.gz"]}]);
        std::fs::write(a.join("manifest.json"), man.to_string()).unwrap();
        let st = Command::new("tar")
            .arg("-C")
            .arg(&a)
            .arg("-cf")
            .arg(dir.join(format!("{file}.docker.tar")))
            .args(["manifest.json", "config.json", "layer.tar.gz"])
            .status()
            .unwrap();
        assert!(st.success());
    }
}

fn service(name: &str) -> Value {
    json!({
        "name": name,
        "image": {"x86_64": "big-amd64.docker.tar", "arm64": "big-arm64.docker.tar"},
        "image_ref": "big:1",
        "ready": "true"
    })
}

/// The warnings of a manifest of three services of the image, with `extra` merged in.
fn warnings(dir: &Path, arch: &str, extra: Value) -> Vec<String> {
    let mut m = json!({
        "name": "fit",
        "services": [service("scheduler"), service("executor_1"), service("executor_2")]
    });
    for (k, v) in extra.as_object().unwrap() {
        m[k] = v.clone();
    }
    let mpath = dir.join("fit.json");
    std::fs::write(&mpath, m.to_string()).unwrap();
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let mut io = hydo_build::Io {
        out: &mut o,
        err: &mut e,
    };
    let svcs = hydo_build::oci::prepare(&mut m, &mpath.to_string_lossy(), arch, &mut io).unwrap();
    hydo_build::oci::root_fit_warnings(&svcs, &m, arch)
}

#[test]
fn roots_that_do_not_fit_are_named_before_the_build_unpacks_them() {
    // the limit of a module without sparse disks, whichever module the machine has loaded
    hydo_build::image::fix_disk_max_bytes(hydo_build::image::DISK_MAX_BYTES);
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-root-fit-{}", std::process::id())),
    );
    // 48 MiB of content in a tar: a few KiB more than 48 MiB, so 49 MiB rounded up
    big_image(&tmp, 48);
    let got = hydo_build::oci::Image::new(
        &tmp.join("big-arm64.docker.tar").to_string_lossy(),
        Some("big:1"),
        "arm64",
    )
    .unwrap()
    .unpacked_bytes()
    .unwrap();
    assert!((48 << 20..(48 << 20) + 65536).contains(&got), "{got}");

    // the Mac: three roots of 49 MiB in a guest of 256 MiB. Its tmpfs root holds about 82 MiB:
    // half of what the kernel leaves while it holds the compressed root (Milestone 338)
    let ram = json!({"guest": {"ram_mib": 256}});
    let w = warnings(&tmp, "arm64", ram.clone());
    assert_eq!(w.len(), 1, "{w:?}");
    let w = &w[0];
    for part in [
        "the image services' roots need about 147 MiB unpacked (scheduler, executor_1 and \
         executor_2: 49 MiB each)",
        // Milestone 523 (tentative number): the measured trees count whole blocks already, so
        // the 8 % for the pages is not added again (171 MiB before)
        "the whole root about 159 MiB of the guest's RAM with hydo's own files",
        "about 82 MiB of guest.ram_mib: 256",
        "scheduler, executor_1 and executor_2 run one image: root.share_images: true unpacks it \
         once, 49 MiB in all",
    ] {
        assert!(w.contains(part), "{part}\n{w}");
    }
    assert!(!w.contains("or more gives the roots the room"), "{w}");
    // shared, the one tree fits; in a smaller guest only more RAM helps
    let shared = json!({"guest": {"ram_mib": 256}, "root": {"share_images": true}});
    assert_eq!(warnings(&tmp, "arm64", shared), Vec::<String>::new());
    // the root on the disk is the disk's matter, and 147 MiB fit there
    let disk = json!({"guest": {"ram_mib": 256, "root": "disk"}});
    assert_eq!(warnings(&tmp, "arm64", disk), Vec::<String>::new());
    // Milestone 338: three roots of 49 MiB fit in half of 1024 MiB, and also with the archive
    assert_eq!(
        warnings(&tmp, "arm64", json!({"guest": {"ram_mib": 1024}})),
        Vec::<String>::new()
    );

    // hvx: root and data disk together at most 4096 MiB
    let data = json!({"data": {"size_mib": 4000}});
    let w = warnings(&tmp, "x86_64", data);
    assert_eq!(w.len(), 1, "{w:?}");
    let w = &w[0];
    for part in [
        "so the disk would be about 4192 MiB (the root partition at 1.3 times its content, and \
         the data disk of 4000 MiB)",
        "more than the 4096 MiB of root and data disk together that the hvx engine takes",
        "root.share_images: true unpacks it once, a disk of about 4064 MiB",
        "guest.ram_mib does not help",
    ] {
        assert!(w.contains(part), "{part}\n{w}");
    }
    assert_eq!(
        warnings(&tmp, "x86_64", json!({"data": {"size_mib": 3800}})),
        Vec::<String>::new()
    );
}

/// Milestone 338: the room of an initramfs root against what the Mac engine showed. PostgreSQL
/// 16.4's root took 467 MiB of `Shmem` beside a 142 MiB archive: it did not fit in 1,024 MiB of
/// guest RAM (`Initramfs unpacking failed: write error`) and fitted in 2,048. The busybox image's
/// root as epoch 4 wrote it, 446 MiB beside 247 MiB, did not fit in 1,024 either and fitted in
/// 2,048.
#[test]
fn the_room_of_an_initramfs_root() {
    use hydo_build::oci::{initramfs_room, initramfs_warning, ram_for_initramfs};
    assert!(initramfs_room(1024, 142) < 467);
    assert!(initramfs_room(2048, 142) >= 467);
    assert!(initramfs_room(1024, 247) < 446);
    assert!(initramfs_room(2048, 247) >= 446);
    assert_eq!(ram_for_initramfs(467, 142), 1280);
    // the busybox image's root as epoch 5 writes it: 14 MiB beside 7 MiB
    assert_eq!(initramfs_warning(14, 7, 1024, "x"), None);
    let w = initramfs_warning(467, 142, 1024, "measured on the staged root").unwrap();
    for part in [
        "about 467 MiB of the guest's RAM unpacked (measured on the staged root)",
        "about 142 MiB",
        "guest.ram_mib: 1280 or more gives the root the room (now 1024)",
    ] {
        assert!(w.contains(part), "{part}\n{w}");
    }
    let w = initramfs_warning(20000, 9000, 1024, "x").unwrap();
    assert!(w.contains("guest.root: disk"), "{w}");
}

/// Milestone 338: a staged root's tmpfs size counts each file once, in whole pages.
#[test]
fn a_staged_root_counts_each_file_once_in_pages() {
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-tmpfs-mib-{}", std::process::id())),
    );
    let r = tmp.join("root");
    std::fs::create_dir_all(r.join("bin")).unwrap();
    std::fs::write(r.join("bin/busybox"), vec![1u8; 3 << 20]).unwrap();
    for a in 0..100 {
        std::fs::hard_link(r.join("bin/busybox"), r.join(format!("bin/a{a}"))).unwrap();
    }
    for f in 0..512 {
        std::fs::write(r.join(format!("f{f}")), "x").unwrap();
    }
    std::os::unix::fs::symlink("busybox", r.join("bin/sh")).unwrap();
    // 3 MiB once, and 512 files of one byte in a page each: 2 MiB
    assert_eq!(hydo_build::oci::tmpfs_mib(&r).unwrap(), 5);
}

/// Milestone 367: the services' own file systems come on top of the data disk. The SeaweedFS
/// onboarding gave the data disk 1,792 MiB beside eight file systems; `--check` printed `OK`, and
/// the build stopped after it had unpacked the images.
#[test]
fn the_services_own_file_systems_count_against_the_disk() {
    // the limit of a module without sparse disks, whichever module the machine has loaded
    hydo_build::image::fix_disk_max_bytes(hydo_build::image::DISK_MAX_BYTES);
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-root-fit-vols-{}", std::process::id())),
    );
    big_image(&tmp, 48);
    let with_vols = |data: u64, mib: u64| -> Value {
        let mut m = json!({
            "name": "fit",
            "data": {"size_mib": data},
            "services": [service("scheduler"), service("executor_1"), service("executor_2")]
        });
        for (k, s) in m["services"].as_array_mut().unwrap().iter_mut().enumerate() {
            s["storage"] = json!({"dir": format!("v{k}"), "size_mib": mib});
        }
        m
    };
    let fit = |mut m: Value| -> Vec<String> {
        let mpath = tmp.join("vols.json");
        std::fs::write(&mpath, m.to_string()).unwrap();
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let mut io = hydo_build::Io {
            out: &mut o,
            err: &mut e,
        };
        let svcs =
            hydo_build::oci::prepare(&mut m, &mpath.to_string_lossy(), "x86_64", &mut io).unwrap();
        hydo_build::oci::root_fit_warnings(&svcs, &m, "x86_64")
    };
    // three file systems of 512 MiB, each with 1 MiB before it
    assert_eq!(
        hydo_build::image::volumes_mib(&with_vols(2048, 512)),
        3 * 513
    );
    // the roots (192 MiB at 1.3 times), data 2048 and the file systems fit: 3779 MiB
    assert_eq!(fit(with_vols(2048, 512)), Vec::<String>::new());
    assert_eq!(hydo_build::image::disk_refusal(&with_vols(2048, 512)), None);
    // data 2400: the known parts fit (3941 MiB), the estimate with the roots does not (4131)
    let m = with_vols(2400, 512);
    assert_eq!(hydo_build::image::disk_refusal(&m), None);
    let w = fit(m);
    assert_eq!(w.len(), 1, "{w:?}");
    for part in [
        "so the disk would be about 4131 MiB",
        "and the services' own file systems of 1539 MiB on top of it",
        "smaller storage size_mib values",
    ] {
        assert!(w[0].contains(part), "{part}\n{}", w[0]);
    }
    // without the file systems the same data disk gives no warning
    assert_eq!(
        warnings(&tmp, "x86_64", json!({"data": {"size_mib": 2400}})),
        Vec::<String>::new()
    );
    // the known parts alone pass the disk: the build refuses before it unpacks anything
    let r = hydo_build::image::disk_refusal(&with_vols(1792, 768)).unwrap();
    for part in [
        "is at least 4101 MiB (data.size_mib 1792 and the storage file systems 2307 MiB",
        "more than the 4096 MiB an engine maps",
        "come on top of data.size_mib",
    ] {
        assert!(r.contains(part), "{part}\n{r}");
    }
}

/// Milestone 374: an image service that runs as another user and keeps its data on a file system
/// of its own gets a warning that names the `chown` fix (rqlite, open item 189); root, a
/// `setup:` with `chown`, and a storage directory without its own file system get none.
#[test]
fn a_storage_file_system_its_user_cannot_write_is_named() {
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-storage-owner-{}", std::process::id())),
    );
    big_image(&tmp, 1);
    let owners = |svc: Value| -> Vec<String> {
        let mut m = json!({"name": "own", "services": [svc]});
        let mpath = tmp.join("own.json");
        std::fs::write(&mpath, m.to_string()).unwrap();
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let mut io = hydo_build::Io {
            out: &mut o,
            err: &mut e,
        };
        let svcs =
            hydo_build::oci::prepare(&mut m, &mpath.to_string_lossy(), "x86_64", &mut io).unwrap();
        hydo_build::oci::storage_owner_warnings(&svcs, &m)
    };
    let mut rq = service("rq1");
    rq["user"] = json!("1000:1000");
    rq["storage"] = json!({"dir": "vol/rq1", "size_mib": 256});
    rq["mounts"] = json!([{"src": "/data/vol/rq1", "dst": "/rqlite/file"}]);
    let w = owners(rq.clone());
    assert_eq!(w.len(), 1, "{w:?}");
    for part in [
        "rq1: the image runs as the user 1000:1000.",
        "Its storage /data/vol/rq1 (the service's /rqlite/file) is a file system of its own, \
         which starts empty and owned by root",
        "`setup: chown 1000:1000 /data/vol/rq1`",
    ] {
        assert!(w[0].contains(part), "{part:?} not in {:?}", w[0]);
    }
    let mut named = rq.clone();
    named["user"] = json!("rqlite");
    let w = owners(named);
    assert!(
        w[0].contains(
            "`setup: chown <uid>:<gid> /data/vol/rq1`, with the numbers of the user rqlite"
        ),
        "{w:?}"
    );
    let mut fixed = rq.clone();
    fixed["setup"] = json!("chown 1000:1000 /data/vol/rq1");
    assert!(owners(fixed).is_empty());
    let mut root = rq.clone();
    root["user"] = json!("root");
    assert!(owners(root).is_empty());
    let mut plain = rq;
    plain["storage"] = json!("vol/rq1");
    assert!(owners(plain).is_empty());
}

/// Milestone 407: `--check` sizes the x86_64 disk as the build does, with the 1 MiB partition
/// table and hydo's own files. Gitea's root of 3,584 MiB beside 512 MiB of data was 1 MiB over,
/// and RocketMQ's root of 640 MiB (471 MiB of content) beside 1,792 MiB of data and 1,668 MiB
/// of own file systems 5 MiB over; both passed `--check` before.
#[test]
fn the_x86_disk_counts_the_partition_table_and_hydos_own_files() {
    // the limit of a module without sparse disks, whichever module the machine has loaded
    hydo_build::image::fix_disk_max_bytes(hydo_build::image::DISK_MAX_BYTES);
    let refusal = hydo_build::oci::x86_disk_refusal;
    // Gitea: root.size_mib 3584 and data 512 are 4097 MiB with the partition table
    let m = json!({"name": "g", "root": {"size_mib": 3584}, "data": {"size_mib": 512}});
    let r = refusal(&[], &m, 0).expect("refused");
    for part in [
        "the disk would be about 4097 MiB (1 MiB of partition table, the root partition of \
         root.size_mib 3584 and data.size_mib 512)",
        "more than the 4096 MiB that the hvx engine maps",
        "a smaller root.size_mib, or none",
    ] {
        assert!(r.contains(part), "{part}\n{r}");
    }
    let m = json!({"name": "g", "root": {"size_mib": 3583}, "data": {"size_mib": 512}});
    assert_eq!(refusal(&[], &m, 0), None);
    // RocketMQ: 471 MiB of content is a root of 640 MiB (1.3 times, in steps of 64)
    let rmq = |data: u64, sizes: [u64; 4]| {
        let svcs: Vec<Value> = sizes
            .iter()
            .enumerate()
            .map(|(k, s)| json!({"name": format!("s{k}"), "storage": {"dir": format!("v{k}"), "size_mib": s}}))
            .collect();
        json!({"name": "r", "data": {"size_mib": data}, "services": svcs})
    };
    let r = refusal(&[], &rmq(1792, [64, 533, 533, 534]), 471 << 20).expect("refused");
    for part in [
        "the disk would be about 4101 MiB",
        "the root partition of 640 MiB (1.3 times its content of about 471 MiB",
        "the services' own file systems of 1668 MiB with 1 MiB before each",
        "smaller storage size_mib values",
    ] {
        assert!(r.contains(part), "{part}\n{r}");
    }
    // the example's sizes fit: 1 + 640 + 1408 + 1220
    assert_eq!(
        refusal(&[], &rmq(1408, [64, 384, 384, 384]), 471 << 20),
        None
    );
}

/// Milestone 407: an image's tree size from its layers' members, without unpacking them: the
/// 48 MiB file in whole blocks, and the root directory.
#[test]
fn the_tree_of_an_image_from_its_members() {
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-tree-bytes-{}", std::process::id())),
    );
    big_image(&tmp, 48);
    let img = hydo_build::oci::Image::new(
        &tmp.join("big-arm64.docker.tar").to_string_lossy(),
        Some("big:1"),
        "arm64",
    )
    .unwrap();
    assert_eq!(img.tree_bytes().unwrap(), (48 << 20) + 4096);
}

/// Milestone 456 (tentative number): `hydo-build --check` without `--build-dir` makes no folder
/// in the current folder. Since Milestone 450 it wrote the trees' counts into a new
/// `build/tree-bytes/` there. With `--build-dir`, the check keeps them there for the build after
/// it. The root of 3,700 MiB makes the disk close to the hvx limit, so the check counts the
/// layers' members.
#[test]
fn a_check_makes_no_folder_where_it_runs() {
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-check-cwd-{}", std::process::id())),
    );
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    big_image(&proj, 1);
    std::fs::write(
        proj.join("hydo.yaml"),
        "name: fit\nroot:\n  size_mib: 3700\ndata:\n  size_mib: 64\nservices:\n  - name: big\n    \
         image:\n      x86_64: big-amd64.docker.tar\n      arm64: big-arm64.docker.tar\n    \
         image_ref: big:1\n    cmd: /bin/sh\n    ready: \"true\"\nworkload:\n  steps: 1\n  \
         run: \"true\"\ninvariants:\n  - id: fit.ok\n    msg: nothing\n    cmd: \"true\"\n",
    )
    .unwrap();
    let manifest = proj.join("hydo.yaml").display().to_string();
    let check = |cwd: &Path, extra: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_hydo-build"))
            .arg(&manifest)
            .arg("--check")
            .args(extra)
            .current_dir(cwd)
            // the hvx limit of 4,096 MiB, whatever module this machine has loaded; HYDO_BACKEND
            // because a machine without that device and with /dev/kvm builds for KVM
            // (Milestone 535, tentative number)
            .env("HVX_DEV", "/dev/hvx-none-a-check-test")
            .env("HYDO_BACKEND", "hvx")
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
    };
    let empty = tmp.join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    check(&empty, &[]);
    let left: Vec<_> = std::fs::read_dir(&empty).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
    // a named build folder keeps the count for the build after the check
    let b = tmp.join("b");
    check(&empty, &["--build-dir", &b.display().to_string()]);
    // the tree's count, and (Milestone 485) the known unused parts' counts in one file
    let kept = std::fs::read_dir(b.join("tree-bytes")).unwrap().count();
    assert_eq!(kept, 2);
    assert!(std::fs::read_dir(&empty).unwrap().next().is_none());
}

/// Milestone 485: a known large part that a server does not run (MySQL Shell in the MySQL 8.4
/// image, 491 MiB of its 787) is named with its size and the `drop:` entry that leaves it out;
/// a manifest that runs the part's program, or drops it already, gets no warning.
#[test]
fn a_known_unused_part_of_an_image_is_named_with_its_drop_entry() {
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-unused-{}", std::process::id())),
    );
    let tree = tmp.join("tree");
    std::fs::create_dir_all(tree.join("usr/lib/mysqlsh/lib")).unwrap();
    std::fs::create_dir_all(tree.join("usr/bin")).unwrap();
    std::fs::create_dir_all(tree.join("usr/sbin")).unwrap();
    std::fs::write(tree.join("usr/lib/mysqlsh/lib/big.so"), vec![1u8; 40 << 20]).unwrap();
    std::fs::write(tree.join("usr/bin/mysqlsh"), vec![1u8; 2 << 20]).unwrap();
    std::fs::write(tree.join("usr/sbin/mysqld"), vec![1u8; 8 << 20]).unwrap();
    let st = Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .arg("-C")
        .arg(&tree)
        .arg("-czf")
        .arg(tmp.join("layer.tar.gz"))
        .arg("usr")
        .status()
        .unwrap();
    assert!(st.success());
    let a = tmp.join("a");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::copy(tmp.join("layer.tar.gz"), a.join("layer.tar.gz")).unwrap();
    let config = json!({
        "architecture": "arm64", "os": "linux",
        "config": {"Cmd": ["/usr/sbin/mysqld"]},
        "rootfs": {"type": "layers", "diff_ids": ["sha256:0001"]}
    });
    std::fs::write(a.join("config.json"), config.to_string()).unwrap();
    let man = json!([{"Config": "config.json", "RepoTags": ["db:1"], "Layers": ["layer.tar.gz"]}]);
    std::fs::write(a.join("manifest.json"), man.to_string()).unwrap();
    let st = Command::new("tar")
        .arg("-C")
        .arg(&a)
        .arg("-cf")
        .arg(tmp.join("db-arm64.docker.tar"))
        .args(["manifest.json", "config.json", "layer.tar.gz"])
        .status()
        .unwrap();
    assert!(st.success());
    let warn = |svc: Value| -> Vec<String> {
        let mut m = json!({"name": "u", "services": [svc]});
        let mpath = tmp.join("u.json");
        std::fs::write(&mpath, m.to_string()).unwrap();
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let mut io = hydo_build::Io {
            out: &mut o,
            err: &mut e,
        };
        let svcs =
            hydo_build::oci::prepare(&mut m, &mpath.to_string_lossy(), "arm64", &mut io).unwrap();
        hydo_build::unused::warnings(&svcs, &m)
    };
    let db = |extra: Value| {
        let mut s = json!({"name": "db", "image": {"arm64": "db-arm64.docker.tar"},
                           "image_ref": "db:1", "ready": "true"});
        for (k, v) in extra.as_object().unwrap() {
            s[k] = v.clone();
        }
        s
    };
    let w = warn(db(json!({})));
    assert_eq!(w.len(), 1, "{w:?}");
    assert!(
        w[0].starts_with(
            "services: db: the image carries MySQL Shell, an interactive client that the MySQL \
             server and the image's entrypoint do not run: \
             /usr/lib/mysqlsh and /usr/bin/mysqlsh, 42 MiB of its 50 MiB tree."
        ),
        "{w:?}"
    );
    assert!(
        w[0].contains("`drop: [/usr/lib/mysqlsh, /usr/bin/mysqlsh]` on the service"),
        "{w:?}"
    );
    // a readiness check that runs mysqlsh needs it
    assert!(warn(db(
        json!({"ready": "hydo-oci db mysqlsh --sql -e 'select 1'"})
    ))
    .is_empty());
    // dropped already: nothing to name
    assert!(warn(db(
        json!({"drop": ["/usr/lib/mysqlsh", "/usr/bin/mysqlsh"]})
    ))
    .is_empty());
    // under the least size: dropping the library leaves 2 MiB, which is not named
    assert!(warn(db(json!({"drop": ["/usr/lib/mysqlsh"]}))).is_empty());
}

/// Milestone 523 (tentative number): an image whose second layer deletes the first layer's file
/// and adds another of the same size. Its layers as stored hold both files, and its root only
/// the second: the archive that the kernel holds at boot is about the root's. The check counted
/// every stored layer and asked for more guest RAM than the root needed (Leantime's image).
#[test]
fn the_archive_holds_the_tree_not_every_layer() {
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-root-fit-layers-{}", std::process::id())),
    );
    // 40 MiB that gzip cannot shrink, from a small generator
    let noise = |seed: u64| {
        let mut x = seed | 1;
        let mut v = vec![0u8; 40 << 20];
        for c in v.chunks_mut(8) {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            c.copy_from_slice(&x.to_le_bytes()[..c.len()]);
        }
        v
    };
    let layer = |name: &str, files: &[(&str, Vec<u8>)]| {
        let d = tmp.join(name);
        std::fs::create_dir_all(&d).unwrap();
        for (f, b) in files {
            std::fs::write(d.join(f), b).unwrap();
        }
        let names: Vec<&str> = files.iter().map(|x| x.0).collect();
        let st = Command::new("tar")
            .env("COPYFILE_DISABLE", "1")
            .arg("-C")
            .arg(&d)
            .arg("-czf")
            .arg(tmp.join(format!("{name}.tar.gz")))
            .args(&names)
            .status()
            .unwrap();
        assert!(st.success());
    };
    layer("l1", &[("a", noise(1))]);
    layer("l2", &[(".wh.a", Vec::new()), ("b", noise(2))]);
    let a = tmp.join("img");
    std::fs::create_dir_all(&a).unwrap();
    for l in ["l1.tar.gz", "l2.tar.gz"] {
        std::fs::copy(tmp.join(l), a.join(l)).unwrap();
    }
    let config = json!({
        "architecture": "arm64", "os": "linux",
        "config": {"Cmd": ["/bin/sh"]},
        "rootfs": {"type": "layers", "diff_ids": ["sha256:1111", "sha256:2222"]}
    });
    std::fs::write(a.join("config.json"), config.to_string()).unwrap();
    let man = json!([{"Config": "config.json", "RepoTags": ["two:1"], "Layers": ["l1.tar.gz", "l2.tar.gz"]}]);
    std::fs::write(a.join("manifest.json"), man.to_string()).unwrap();
    let st = Command::new("tar")
        .arg("-C")
        .arg(&a)
        .arg("-cf")
        .arg(tmp.join("two-arm64.docker.tar"))
        .args(["manifest.json", "config.json", "l1.tar.gz", "l2.tar.gz"])
        .status()
        .unwrap();
    assert!(st.success());
    let fit = |ram: u64| {
        let mut m = json!({
            "name": "two",
            "guest": {"ram_mib": ram},
            "services": [{"name": "app", "image": {"arm64": "two-arm64.docker.tar"}, "image_ref": "two:1", "ready": "true"}]
        });
        let mpath = tmp.join("two.json");
        std::fs::write(&mpath, m.to_string()).unwrap();
        let (mut o, mut e) = (Vec::new(), Vec::new());
        let mut io = hydo_build::Io {
            out: &mut o,
            err: &mut e,
        };
        let svcs =
            hydo_build::oci::prepare(&mut m, &mpath.to_string_lossy(), "arm64", &mut io).unwrap();
        hydo_build::oci::root_fit_warnings(&svcs, &m, "arm64")
    };
    // a root of about 41 MiB beside an archive of about 41 MiB fits in 256 MiB: (256 - 84 -
    // 46) / 2 is 63 MiB of room for 53 MiB; the stored layers' 81 MiB left 43 MiB
    assert_eq!(fit(256), Vec::<String>::new());
    let w = fit(192);
    assert_eq!(w.len(), 1, "{w:?}");
    let zipped: u64 = w[0]
        .split("the kernel holds the compressed root, about ")
        .nth(1)
        .and_then(|r| r.split(' ').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    assert!((41..=48).contains(&zipped), "{}", w[0]);
}
