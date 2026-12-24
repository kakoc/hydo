//! `client.partition: true` (Milestone 409): the test client's files on a partition of their
//! own. Checked here without the build tools: what goes on the client partition and what stays
//! in the root, which changes keep the key of the image's system part, and that a quick build's
//! image is byte for byte the image of a full build of the same files (the disk's and the
//! initramfs's assembly). The real builds on both architectures are in docs/HISTORY.md
//! (Milestone 409).

use crate::tmpdir::TmpDir;
use hydo_build::{client, image, prepare, Ctx, Io, Prepared};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../..")
        .canonicalize()
        .unwrap()
}

fn scratch(name: &str) -> TmpDir {
    TmpDir::new(&format!("hydo-build-client-{name}-{}", std::process::id()))
}

fn copy_dir(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for e in std::fs::read_dir(src).unwrap() {
        let e = e.unwrap();
        let (s, d) = (e.path(), dst.join(e.file_name()));
        if s.is_dir() {
            copy_dir(&s, &d);
        } else {
            std::fs::copy(&s, &d).unwrap();
        }
    }
}

/// The guide's composed Redis project in `d/hydo`, with `client:` added to its manifest and a
/// client program `d/bin/loadgen`.
fn project(d: &Path, client_yaml: &str) -> PathBuf {
    copy_dir(
        &repo().join("hydo/guide/examples/example-redis-composed/hydo"),
        &d.join("hydo"),
    );
    std::fs::create_dir_all(d.join("bin")).unwrap();
    std::fs::write(d.join("bin/loadgen"), "#!/bin/sh\necho one\n").unwrap();
    let m = d.join("hydo/hydo.yaml");
    let t = std::fs::read_to_string(&m).unwrap();
    std::fs::write(&m, format!("{t}\n{client_yaml}")).unwrap();
    m
}

const CLIENT: &str = "client:\n  partition: true\n  files:\n    - {src: ../bin/loadgen, dst: /usr/local/bin/loadgen, mode: \"0755\"}\n    - {src: ../bin/loadgen, dst: /hydo/bin/loadgen2}\n";

fn prepared(m: &Path) -> Result<Prepared, String> {
    let ctx = Ctx::standalone(Default::default());
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let mut io = Io {
        out: &mut o,
        err: &mut e,
    };
    prepare(&ctx, &m.display().to_string(), "x86_64", &[], &mut io).map_err(|f| f.message())
}

fn key(m: &Path, bdir: &Path) -> String {
    let p = prepared(m).unwrap();
    let ctx = Ctx::standalone(Default::default());
    client::system_key(
        &ctx,
        &p,
        &m.display().to_string(),
        "x86_64",
        "out",
        bdir,
        "",
        &[],
    )
    .unwrap()
}

#[test]
fn the_client_files_leave_the_root() {
    let d = scratch("stage");
    let m = project(&d, CLIENT);
    let p = prepared(&m).unwrap();
    assert!(client::enabled(&p.data));
    let (r, c) = (d.join("root"), d.join("client"));
    std::fs::create_dir_all(&r).unwrap();
    client::stage_tree(&p.data, &m.display().to_string(), Some(&r), &c, "x86_64").unwrap();
    // the client partition: the folder's directories, the plan, client.files
    for f in [
        "workload/parallel_driver_set",
        "checks/final_total_conserved",
        ".plan/compose.json",
        ".plan/compose.list",
        ".plan/compose.checks",
        ".files/usr/local/bin/loadgen",
        "bin/loadgen2",
    ] {
        assert!(c.join(f).is_file(), "{f}");
    }
    let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&c.join(".files/usr/local/bin/loadgen")), 0o755);
    assert!(
        !c.join("regressions").exists(),
        "the saved regressions stay beside the image"
    );
    // the root: the mount point, the record, the links; nothing that depends on the contents
    assert!(r.join("hydo").is_dir());
    assert_eq!(
        std::fs::read_to_string(r.join(client::MARK)).unwrap(),
        "partition /dev/vda4\n"
    );
    assert_eq!(
        std::fs::read_link(r.join("usr/local/bin/loadgen")).unwrap(),
        Path::new("/hydo/.files/usr/local/bin/loadgen")
    );
    assert!(!r.join("etc/hydo/compose.json").exists());
    assert_eq!(std::fs::read_dir(r.join("hydo")).unwrap().count(), 0);
    // a dst that the root has already is refused
    let r2 = d.join("root2");
    std::fs::create_dir_all(r2.join("usr/local/bin")).unwrap();
    std::fs::write(r2.join("usr/local/bin/loadgen"), "x").unwrap();
    let e = client::stage_tree(&p.data, &m.display().to_string(), Some(&r2), &c, "x86_64")
        .unwrap_err()
        .message();
    assert!(
        e.contains("is also in the guest's root, one of hydo's own files of the guest"),
        "{e}"
    );
}

/// Milestone 552 (tentative number): a client file at the path of a busybox applet's link
/// (`/bin/svc`, busybox's daemontools applet) takes the link's place, and a client file at a
/// path that `root.text` or `root.files` writes is refused with a message that names that entry.
#[test]
fn a_client_file_replaces_a_busybox_applet_and_names_a_root_entry() {
    let d = scratch("applet");
    let m = project(
        &d,
        "client:\n  partition: true\n  files:\n    - {src: ../bin/loadgen, dst: /bin/svc, mode: \"0755\"}\n",
    );
    let p = prepared(&m).unwrap();
    let (r, c) = (d.join("root"), d.join("client"));
    std::fs::create_dir_all(r.join("bin")).unwrap();
    std::os::unix::fs::symlink("busybox", r.join("bin/svc")).unwrap();
    client::stage_tree(&p.data, &m.display().to_string(), Some(&r), &c, "x86_64").unwrap();
    assert_eq!(
        std::fs::read_link(r.join("bin/svc")).unwrap(),
        Path::new("/hydo/.files/bin/svc")
    );
    // a file of the project's own root is a conflict, named by its entry
    let mut data = p.data.clone();
    data["root"] = serde_json::json!({"text": {"/bin/svc": "#!/bin/sh\n"}});
    let r2 = d.join("root2");
    std::fs::create_dir_all(r2.join("bin")).unwrap();
    std::fs::write(r2.join("bin/svc"), "#!/bin/sh\n").unwrap();
    let e = client::stage_tree(&data, &m.display().to_string(), Some(&r2), &c, "x86_64")
        .unwrap_err()
        .message();
    assert!(
        e.contains("/bin/svc is also in the guest's root, from root.text's /bin/svc"),
        "{e}"
    );
    data["root"] = serde_json::json!({"files": [{"src": "../bin/x", "dst": "/bin/svc/"}]});
    let e = client::stage_tree(&data, &m.display().to_string(), Some(&r2), &c, "x86_64")
        .unwrap_err()
        .message();
    assert!(e.contains("from root.files (src ../bin/x)"), "{e}");
}

/// A change of the client files' contents keeps the key; a change of what the root is made of
/// moves it.
#[test]
fn only_the_client_files_keep_the_key() {
    let d = scratch("key");
    let m = project(&d, CLIENT);
    let bdir = d.join("build");
    std::fs::create_dir_all(&bdir).unwrap();
    let k0 = key(&m, &bdir);
    assert_eq!(k0, key(&m, &bdir), "the key is a function of its inputs");
    // a workload command's contents, a check's contents, a client program
    let w = d.join("hydo/workload/parallel_driver_set");
    let t = std::fs::read_to_string(&w).unwrap();
    std::fs::write(&w, format!("{t}\n# changed\n")).unwrap();
    let c = d.join("hydo/checks/final_total_conserved");
    let t = std::fs::read_to_string(&c).unwrap();
    std::fs::write(&c, format!("{t}\n# changed\n")).unwrap();
    std::fs::write(d.join("bin/loadgen"), "#!/bin/sh\necho two\n").unwrap();
    assert_eq!(k0, key(&m, &bdir));
    // a new driver keeps it; a new command before an `eventually` or `finally` command moves it,
    // because the compiled manifest's composer invariants name those by their place
    let n = d.join("hydo/workload/parallel_driver_more");
    std::fs::write(&n, "#!/bin/sh\ntrue\n").unwrap();
    std::fs::set_permissions(&n, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(k0, key(&m, &bdir));
    let a = d.join("hydo/workload/anytime_aaa");
    std::fs::write(&a, "#!/bin/sh\ntrue\n").unwrap();
    std::fs::set_permissions(&a, std::fs::Permissions::from_mode(0o755)).unwrap();
    let k1 = key(&m, &bdir);
    assert_ne!(k0, k1);
    std::fs::write(&a, "#!/bin/sh\ntrue\n# changed\n").unwrap();
    assert_eq!(k1, key(&m, &bdir));
    std::fs::remove_file(&a).unwrap();
    assert_eq!(k0, key(&m, &bdir));
    // so does a check's header (its message is in the compiled manifest)
    std::fs::write(&c, "#!/bin/sh\nexit 0\n").unwrap();
    assert_ne!(k0, key(&m, &bdir));
    std::fs::write(&c, format!("{t}\n# changed\n")).unwrap();
    // a folder file that names hydo-read puts /bin/hydo-read into the root
    std::fs::write(&n, "#!/bin/sh\nhydo-read redis 127.0.0.1:6379 x\n").unwrap();
    assert_ne!(k0, key(&m, &bdir));
    std::fs::remove_file(&n).unwrap();
    assert_eq!(k0, key(&m, &bdir));
    // the manifest itself
    let t = std::fs::read_to_string(&m).unwrap();
    std::fs::write(&m, t.replace("ACCOUNTS: \"5\"", "ACCOUNTS: \"6\"")).unwrap();
    assert_ne!(k0, key(&m, &bdir));
    std::fs::write(&m, &t).unwrap();
    assert_eq!(k0, key(&m, &bdir));
    // a tool in the build directory
    std::fs::write(bdir.join("hydo-agent"), "agent").unwrap();
    assert_ne!(k0, key(&m, &bdir));
}

fn bytes(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(31) ^ seed).collect()
}

/// A quick build's disk is the full build's: the system part of the last disk, the new client
/// file system after it, its MBR entry, and nothing of the old client partition.
#[test]
fn a_quick_disk_is_the_full_builds_disk() {
    let d = scratch("disk");
    let w = |n: &str, b: &[u8]| {
        let p = d.join(n);
        std::fs::write(&p, b).unwrap();
        p
    };
    let (root, data) = (w("root", &bytes(1 << 20, 1)), w("data", &bytes(2 << 20, 2)));
    let (ca, cb) = (w("ca", &bytes(1 << 20, 3)), w("cb", &bytes(3 << 20, 4)));
    let full = |c: &Path, mib: u64, out: &str| {
        let disk = d.join(out);
        image::assemble_disk(
            &disk,
            2048 + 2048 + 4096,
            &[(2048, 2048), (4096, 4096)],
            &[(&root, 2048), (&data, 4096)],
        )
        .unwrap();
        let (last, sha) = client::append_x86(&disk, c, mib).unwrap();
        // Milestone 450 (tentative number): the disk's sha256 from the kept state
        assert_eq!(sha, hydo_build::fsx::sha(&disk).unwrap());
        (disk.clone(), last)
    };
    let (disk_a, last) = full(&ca, 1, "a.img");
    let (disk_b, last_b) = full(&cb, 3, "b.img");
    assert_eq!(last.prefix, 8192 * 512);
    assert_eq!(last.prefix_sha256, last_b.prefix_sha256);
    let img = std::fs::read(&disk_a).unwrap();
    let ent = &img[client::MBR_ENTRY..client::MBR_ENTRY + 16];
    assert_eq!(ent[4], 0x83);
    assert_eq!(u32::from_le_bytes(ent[8..12].try_into().unwrap()), 8192);
    assert_eq!(u32::from_le_bytes(ent[12..16].try_into().unwrap()), 2048);
    // the quick build: disk a's system part with client b
    let (sha, next, _) = client::replace_x86(&disk_a, &last, &cb, 3)
        .unwrap()
        .unwrap();
    let (qa, fb) = (
        std::fs::read(&disk_a).unwrap(),
        std::fs::read(&disk_b).unwrap(),
    );
    assert!(qa == fb, "the quick disk differs from the full build's");
    assert_eq!(sha, hydo_build::fsx::sha(&disk_b).unwrap());
    // a smaller client again; and a disk whose system part is not the record's is refused
    let (_, next, _) = client::replace_x86(&disk_a, &next, &ca, 1)
        .unwrap()
        .unwrap();
    let (disk_a2, _) = full(&ca, 1, "a2.img");
    assert!(std::fs::read(&disk_a).unwrap() == std::fs::read(&disk_a2).unwrap());
    // a client of the same size again: the kept state, no read of the system part, the same
    // bytes and digest as a full build
    assert!(next.mid.as_ref().is_some_and(|m| m.mib == 1));
    let cc = w("cc", &bytes(1 << 20, 5));
    let (sha_c, _, read) = client::replace_x86(&disk_a, &next, &cc, 1)
        .unwrap()
        .unwrap();
    let (disk_c, _) = full(&cc, 1, "c.img");
    assert!(std::fs::read(&disk_a).unwrap() == std::fs::read(&disk_c).unwrap());
    assert_eq!(sha_c, hydo_build::fsx::sha(&disk_c).unwrap());
    assert!(!read, "the kept state, not a read");
    let mut bad = std::fs::read(&disk_a).unwrap();
    bad[5000] ^= 1;
    std::fs::write(&disk_a, &bad).unwrap();
    assert!(client::replace_x86(&disk_a, &last, &cb, 3)
        .unwrap()
        .is_none());
    assert!(
        std::fs::read(&disk_a).unwrap() == bad,
        "a refused disk is left as it was"
    );
}

/// The arm64 initramfs: the root's archive and the client's after it.
#[test]
fn a_quick_initramfs_is_the_full_builds() {
    let d = scratch("cpio");
    let rootgz = bytes(5000, 7);
    let (a, b) = (bytes(300, 8), bytes(900, 9));
    let full = |c: &[u8], out: &str| {
        let p = d.join(out);
        std::fs::write(&p, &rootgz).unwrap();
        (p.clone(), client::append_arm64(&p, c).unwrap())
    };
    let (pa, last) = full(&a, "a.cpio.gz");
    let (pb, _) = full(&b, "b.cpio.gz");
    assert_eq!(last.prefix, 5000);
    let sha = client::replace_arm64(&pa, &last, &b).unwrap().unwrap();
    assert!(std::fs::read(&pa).unwrap() == std::fs::read(&pb).unwrap());
    assert_eq!(sha, hydo_build::fsx::sha(&pb).unwrap());
}

#[test]
fn the_manifest_says_what_client_takes() {
    let d = scratch("refuse");
    for (y, want) in [
        (
            "client:\n  files:\n    - {src: ../bin/loadgen, dst: /bin/x}\n",
            "client.files: needs client.partition: true",
        ),
        ("client:\n  partition: yes please\n", "client.partition: must be true or false"),
        (
            "client:\n  partition: true\n  files:\n    - {src: ../bin/loadgen, dst: bin/x}\n",
            "must be an absolute path",
        ),
        (
            "client:\n  partition: true\n  files:\n    - {src: ../bin/loadgen, dst: /hydo/.plan/x}\n",
            "hydo's own",
        ),
        ("client:\n  partition: true\n  color: red\n", "client: unknown field(s) color"),
    ] {
        let dd = d.join(format!("p{}", want.len()));
        let m = project(&dd, y);
        let e = prepared(&m).err().unwrap_or_default();
        assert!(e.contains(want), "{y}: {e}");
    }
    let m = project(&d.join("ok"), "client:\n  partition: false\n");
    assert!(!client::enabled(&prepared(&m).unwrap().data));
}
