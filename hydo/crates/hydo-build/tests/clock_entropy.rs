//! Milestone 489 (tentative number): programs that gather entropy from the clock, found by
//! `hydo build --check` before the first run. An image service's program is read from the
//! image's layers without unpacking them, through the image's `PATH` and its symbolic links;
//! a `root.files` program is read from the host.

use crate::tmpdir::TmpDir;
use serde_json::json;
use std::path::Path;
use std::process::Command;

/// An ELF file whose bytes carry `marker`.
fn elf(marker: &[u8]) -> Vec<u8> {
    let mut b = b"\x7fELF\x02\x01\x01".to_vec();
    b.extend_from_slice(&[0u8; 4096]);
    b.extend_from_slice(marker);
    b.extend_from_slice(&[0u8; 4096]);
    b
}

/// A gzip layer of the tree `tree` (its entries `names`).
fn layer(tree: &Path, out: &Path, names: &[&str]) {
    // COPYFILE_DISABLE: macOS's tar adds entries `._<name>` with extended attributes
    let st = Command::new("tar")
        .env("COPYFILE_DISABLE", "1")
        .arg("-C")
        .arg(tree)
        .arg("-czf")
        .arg(out)
        .args(names)
        .status()
        .unwrap();
    assert!(st.success());
}

/// A `docker save` archive `signer-<arch>.docker.tar` for both architectures, of two layers:
/// the first has the program `/usr/bin/real-signer` (with `marker`), `/bin` as a link to
/// `usr/bin`, and `/usr/bin/old` that the second layer deletes; the second has
/// `/usr/local/bin/signer`, a link to `/bin/real-signer`. The image runs `signer --serve`.
fn signer_image(dir: &Path, marker: &[u8]) {
    let t1 = dir.join("t1");
    std::fs::create_dir_all(t1.join("usr/bin")).unwrap();
    std::fs::write(t1.join("usr/bin/real-signer"), elf(marker)).unwrap();
    std::fs::write(t1.join("usr/bin/old"), elf(b"jent_entropy_init")).unwrap();
    std::os::unix::fs::symlink("usr/bin", t1.join("bin")).unwrap();
    layer(&t1, &dir.join("l1.tar.gz"), &["usr", "bin"]);
    let t2 = dir.join("t2");
    std::fs::create_dir_all(t2.join("usr/local/bin")).unwrap();
    std::fs::create_dir_all(t2.join("usr/bin")).unwrap();
    std::fs::write(t2.join("usr/bin/.wh.old"), b"").unwrap();
    std::os::unix::fs::symlink("/bin/real-signer", t2.join("usr/local/bin/signer")).unwrap();
    layer(&t2, &dir.join("l2.tar.gz"), &["usr"]);
    for arch in ["amd64", "arm64"] {
        let a = dir.join(format!("a-{arch}"));
        std::fs::create_dir_all(&a).unwrap();
        for l in ["l1.tar.gz", "l2.tar.gz"] {
            std::fs::copy(dir.join(l), a.join(l)).unwrap();
        }
        let config = json!({
            "architecture": arch, "os": "linux",
            "config": {"Cmd": ["signer", "--serve"], "Env": ["PATH=/usr/local/bin:/usr/bin:/bin"]},
            "rootfs": {"type": "layers", "diff_ids": [
                format!("sha256:{:064x}", 1), format!("sha256:{:064x}", marker.len())]}
        });
        std::fs::write(a.join("config.json"), config.to_string()).unwrap();
        let man = json!([{"Config": "config.json", "RepoTags": ["signer:1"],
                          "Layers": ["l1.tar.gz", "l2.tar.gz"]}]);
        std::fs::write(a.join("manifest.json"), man.to_string()).unwrap();
        let st = Command::new("tar")
            .arg("-C")
            .arg(&a)
            .arg("-cf")
            .arg(dir.join(format!("signer-{arch}.docker.tar")))
            .args(["manifest.json", "config.json", "l1.tar.gz", "l2.tar.gz"])
            .status()
            .unwrap();
        assert!(st.success());
    }
}

#[test]
fn an_image_services_program_is_read_from_its_layers() {
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-entropy-img-{}", std::process::id())),
    );
    signer_image(&tmp, b"aws_lc_0_48_0_jent_entropy_init_ex");
    let img = hydo_build::oci::Image::new(
        &tmp.join("signer-arm64.docker.tar").to_string_lossy(),
        Some("signer:1"),
        "arm64",
    )
    .unwrap();
    let words = hydo_build::entropy::command_words("'signer' '--serve'");
    let path = "/usr/local/bin:/usr/bin:/bin";
    // signer -> /bin/real-signer -> (bin -> usr/bin) /usr/bin/real-signer
    assert_eq!(
        img.scan_command(&words, path, false).unwrap(),
        Some((
            "/usr/bin/real-signer".to_string(),
            hydo_build::entropy::Carries::Jitter
        ))
    );
    // the program the second layer deleted is gone
    let old = vec!["/usr/bin/old".to_string()];
    assert_eq!(img.scan_command(&old, path, false).unwrap(), None);
    // a program without a marker, and a name that is not in PATH
    let plain = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-entropy-plain-{}", std::process::id())),
    );
    signer_image(&plain, b"openssl");
    let img = hydo_build::oci::Image::new(
        &plain.join("signer-amd64.docker.tar").to_string_lossy(),
        Some("signer:1"),
        "x86_64",
    )
    .unwrap();
    assert_eq!(img.scan_command(&words, path, false).unwrap(), None);
    assert_eq!(
        img.scan_command(&["nosuch".to_string()], path, false)
            .unwrap(),
        None
    );
}

/// `hydo-build --check` warns with the program and the key, keeps the answer in the build
/// folder, and says nothing for a manifest with `guest.clock_jitter: true`.
#[test]
fn the_check_names_the_program_and_the_key() {
    let tmp = TmpDir::fresh(
        std::env::temp_dir().join(format!("hydo-build-entropy-check-{}", std::process::id())),
    );
    let proj = tmp.join("proj");
    std::fs::create_dir_all(&proj).unwrap();
    signer_image(
        &proj,
        b"/registry/aws-lc-sys-0.48.0/aws-lc/crypto/fipsmodule/bcm.c",
    );
    std::fs::write(proj.join("tool.bin"), elf(b"jent_entropy_init")).unwrap();
    let manifest = |guest: &str| {
        format!(
            "name: ent\n{guest}root:\n  files:\n    - {{src: tool.bin, dst: /bin/tool, mode: \"0755\"}}\n\
             data:\n  size_mib: 64\nservices:\n  - name: signer\n    image:\n      x86_64: \
             signer-amd64.docker.tar\n      arm64: signer-arm64.docker.tar\n    image_ref: \
             signer:1\n    ready: \"true\"\nworkload:\n  steps: 1\n  run: /bin/tool\n\
             invariants:\n  - id: ent.ok\n    msg: nothing\n    cmd: \"true\"\n"
        )
    };
    std::fs::write(proj.join("hydo.yaml"), manifest("")).unwrap();
    std::fs::write(
        proj.join("keyed.yaml"),
        manifest("guest:\n  clock_jitter: true\n"),
    )
    .unwrap();
    let b = tmp.join("b");
    let check = |m: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_hydo-build"))
            .arg(proj.join(m))
            .args(["--check", "--arch", "arm64", "--build-dir"])
            .arg(&b)
            .output()
            .unwrap();
        let out = format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(o.status.success(), "{out}");
        out
    };
    let out = check("hydo.yaml");
    let line = out
        .lines()
        .find(|l| l.contains(hydo_build::entropy::MARK))
        .unwrap_or_else(|| panic!("{out}"));
    assert!(
        line.starts_with(
            "hydo-build: warning: programs that gather entropy from the clock: root.files: \
             /bin/tool carries AWS-LC's CPU jitter entropy source; services: signer: \
             /usr/bin/real-signer carries AWS-LC, whose recent versions"
        ),
        "{line}"
    );
    assert!(
        line.contains("Set guest.clock_jitter: true in hydo.yaml"),
        "{line}"
    );
    // the answer for the image is kept, and a second check gives the same line
    assert_eq!(
        std::fs::read_dir(b.join("clock-entropy")).unwrap().count(),
        1
    );
    assert_eq!(check("hydo.yaml"), out);
    let keyed = check("keyed.yaml");
    assert!(!keyed.contains(hydo_build::entropy::MARK), "{keyed}");
}
