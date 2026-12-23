//! The image records (Milestone 155, crate `hydo-image`): `/etc/hydo/image.json` inside every
//! image (the guest kernel by sha256 and the fingerprint epoch; the same bytes from every hydo of
//! one epoch) and the build record `<image file>.json` next to it (the hydo version and commit,
//! the manifest's sha256, the service images' digests).

use crate::{fsx, oci::OciService, outln, Fail, Io};
use std::path::Path;

/// The kernel variant the manifest `m` asks for (`guest.kernel`, Milestone 256), if any. An
/// image service with `writable: overlay` (Milestone 434) needs overlayfs, and one with
/// `pid_namespace: true` (Milestone 443, tentative number) PID namespaces, which only the Mac and
/// KVM kernels for containers have, so such a manifest boots them without `guest.kernel`. So does
/// each service's own host name (`guest.service_hostnames`, Milestone 488, tentative number),
/// which needs UTS namespaces. `oci`
/// are the image services as [`crate::oci::prepare`] read them: it takes their keys out of `m`.
/// The kernel of this hydo's fingerprint epoch for `arch` ([`kernel_variant_at`]).
pub fn kernel_variant(m: &serde_json::Value, oci: &[OciService], arch: &str) -> Option<String> {
    kernel_variant_at(m, oci, arch, hydo_image::EPOCH)
}

/// [`kernel_variant`] of an image built at `epoch`: the image services decide for an arm64 image
/// at every epoch and for an x86_64 one from the fingerprint epoch 8
/// ([`hydo_image::EpochDefaults::kernel_of_services`], Milestone 447, tentative number), because
/// the choice is in the image's record. Before epoch 8 an x86_64 image read the manifest after
/// [`crate::oci::prepare`] had taken the keys out, so it kept the default kernel.
///
/// From the fingerprint epoch 11 ([`hydo_image::EpochDefaults::oci_overlayfs`], Milestone 547,
/// tentative number) an image service with a tmpfs with `copy_up` ([`crate::oci::copy_up_tmpfs`])
/// boots the kernels for containers too, so that the launcher's overlay there works on the Mac
/// and KVM engines also with `network: loopback`.
pub fn kernel_variant_at(
    m: &serde_json::Value,
    oci: &[OciService],
    arch: &str,
    epoch: u64,
) -> Option<String> {
    // Milestone 488 (tentative number): each service's own host name needs UTS namespaces,
    // which the Mac's and KVM's kernels for containers have (hvx's kernel has them too)
    let d = hydo_image::defaults(epoch, arch);
    let services = d.kernel_of_services
        && (oci.iter().any(|o| o.overlay || o.pid_namespace)
            || crate::shell::service_hostnames_on(m));
    // Milestone 547 (tentative number): from the epoch 11 an image service's tmpfs with copy_up
    // needs overlayfs, which the kernels for containers have built in
    let services = services || (d.oci_overlayfs && crate::oci::copy_up_tmpfs(oci));
    hydo_manifest::Guest::from_value(m).kernel.or_else(|| {
        (uses_overlay(m) || services).then(|| hydo_image::kernels::CONTAINERS.to_string())
    })
}

/// Whether a service of the manifest `m` has `writable: overlay` (Milestone 434).
pub fn uses_overlay(m: &serde_json::Value) -> bool {
    m.get("services")
        .and_then(serde_json::Value::as_array)
        .is_some_and(|a| {
            a.iter()
                .any(|s| s.get("writable").and_then(serde_json::Value::as_str) == Some("overlay"))
        })
}

/// Whether the manifest `m` keeps the Mac and KVM guest kernels with `/proc/<pid>/io`
/// (`guest.proc_io`, Milestone 376; true unless it says false).
pub fn proc_io(m: &serde_json::Value) -> bool {
    hydo_manifest::Guest::from_value(m).proc_io
}

/// The image record of the manifest `m` for `arch` (`netns_kernel`: an arm64 image that needs the
/// second kernel): its kernel variant and `guest.proc_io` (`hydo_image::kernels::record_opts`).
pub fn record_of(
    m: &serde_json::Value,
    oci: &[OciService],
    arch: &str,
    netns_kernel: bool,
) -> hydo_image::ImageRecord {
    hydo_image::kernels::record_opts(
        arch,
        netns_kernel,
        kernel_variant(m, oci, arch).as_deref(),
        proc_io(m),
    )
}

/// Write `/etc/hydo/image.json` into the staged root `r` (the record [`record_of`] gives).
pub fn write_inside(r: &Path, rec: &hydo_image::ImageRecord) -> Result<(), Fail> {
    fsx::makedirs(&r.join("etc/hydo"))?;
    fsx::write_text(
        &r.join(hydo_image::RECORD_PATH),
        &hydo_image::canonical(rec),
    )
}

/// The file's record; `known`: (file name, sha256) the build computed already.
fn file_ref(p: &Path, known: &[(String, String)]) -> Result<hydo_image::FileRef, Fail> {
    let file = fsx::basename_str(p).to_string();
    let sha256 = match known.iter().find(|(n, _)| *n == file) {
        Some((_, h)) => h.clone(),
        None => fsx::sha(p)?,
    };
    Ok(hydo_image::FileRef { file, sha256 })
}

/// Write `<image>.json` next to the finished image (`disk`: arm64's data disk; `record`: the image
/// record [`write_inside`] wrote, [`record_of`]; `known`: the files' sha256 the build printed).
pub fn write_sidecar(
    image: &Path,
    disk: Option<&Path>,
    record: hydo_image::ImageRecord,
    manifest_path: &str,
    oci: &[OciService],
    known: &[(String, String)],
    io: &mut Io,
) -> Result<(), Fail> {
    // an image file next to the manifest is named relative to it (no build machine's paths)
    let mdir = crate::abspath(Path::new(manifest_path));
    let mdir = if mdir.is_dir() {
        mdir
    } else {
        mdir.parent().map(Path::to_path_buf).unwrap_or_default()
    };
    let services = oci
        .iter()
        .map(|s| hydo_image::ServiceImage {
            service: s.svc.clone(),
            image: crate::abspath(Path::new(&s.path))
                .strip_prefix(&mdir)
                .map(|r| r.display().to_string())
                .unwrap_or_else(|_| s.path.clone()),
            digest: s.img.manifest_digest.clone(),
            config_digest: Some(s.img.config_digest.clone()).filter(|d| !d.is_empty()),
        })
        .collect();
    let rec = hydo_image::BuildRecord {
        image: file_ref(image, known)?,
        disk: disk.map(|d| file_ref(d, known)).transpose()?,
        record,
        hydo: hydo_image::Hydo {
            version: hydo_image::hydo_version().into(),
            commit: hydo_image::hydo_commit().map(str::to_string),
        },
        manifest: hydo_image::Manifest {
            path: manifest_path.to_string(),
            sha256: {
                let m = Path::new(manifest_path);
                fsx::sha(&if m.is_dir() {
                    m.join("hydo.yaml")
                } else {
                    m.to_path_buf()
                })?
            },
        },
        services,
        ..hydo_image::BuildRecord::default()
    };
    let p = hydo_image::sidecar_path(image);
    fsx::write_text(&p, &hydo_image::document(&rec))?;
    outln(
        io,
        &format!(
            "hydo-build: {} (the build record; the image records guest kernel {} sha256 {}{}, fingerprint epoch {})",
            p.display(),
            rec.record.kernel.file,
            &rec.record.kernel.sha256[..16],
            rec.record
                .kernel_variant
                .as_deref()
                .map(|v| format!(", variant {v}"))
                .unwrap_or_default(),
            rec.record.epoch
        ),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Milestone 443 (tentative number): a service with `pid_namespace: true` boots the kernels
    /// for containers, as `writable: overlay` does, also when `oci::prepare` took the keys out
    /// of the manifest; `guest.kernel` still decides when it is set, and a manifest without
    /// either keeps the default kernel.
    #[test]
    fn a_pid_namespace_boots_the_kernels_for_containers() {
        let c = Some(hydo_image::kernels::CONTAINERS.to_string());
        let m = json!({"services": [{"name": "web"}]});
        let svc = |pidns: bool, overlay: bool| {
            let mut o = crate::oci::test_service("web", json!({}), serde_json::Value::Null, false);
            o.pid_namespace = pidns;
            o.overlay = overlay;
            o
        };
        for arch in ["x86_64", "arm64"] {
            assert_eq!(kernel_variant(&m, &[svc(true, false)], arch), c);
            assert_eq!(kernel_variant(&m, &[svc(false, true)], arch), c);
            assert_eq!(kernel_variant(&m, &[svc(false, false)], arch), None);
            assert_eq!(kernel_variant(&m, &[], arch), None);
            let overlay = json!({"services": [{"name": "web", "writable": "overlay"}]});
            assert_eq!(kernel_variant(&overlay, &[], arch), c);
            // Milestone 488 (tentative number): each service's own host name (UTS namespaces)
            let own = json!({"network": "bridge", "guest": {"service_hostnames": true},
                             "services": [{"name": "web"}]});
            assert_eq!(kernel_variant(&own, &[], arch), c);
            let loopback = json!({"guest": {"service_hostnames": true}, "services": []});
            assert_eq!(kernel_variant(&loopback, &[], arch), None);
            let named = json!({"guest": {"kernel": "default"}, "services": []});
            assert_eq!(
                kernel_variant(&named, &[svc(true, false)], arch).as_deref(),
                Some("default")
            );
        }
        // Milestone 447 (tentative number): the choice is in the image's record, so an x86_64
        // image reads its image services from the fingerprint epoch 8 only; arm64 at every epoch
        for e in 1..=7 {
            assert_eq!(
                kernel_variant_at(&m, &[svc(true, false)], "x86_64", e),
                None
            );
            assert_eq!(
                kernel_variant_at(&m, &[svc(false, true)], "x86_64", e),
                None
            );
            assert_eq!(kernel_variant_at(&m, &[svc(true, false)], "arm64", e), c);
        }
        assert_eq!(kernel_variant_at(&m, &[svc(true, false)], "x86_64", 8), c);
    }

    /// Milestone 547 (tentative number): from the fingerprint epoch 11 an image service with a
    /// tmpfs with `copy_up` boots the kernels for containers, which have overlayfs built in, on
    /// both architectures and also with `network: loopback`; a tmpfs without `copy_up` and the
    /// epochs before keep the default kernel, and `guest.kernel` still decides.
    #[test]
    fn a_tmpfs_with_copy_up_boots_the_kernels_for_containers_from_epoch_11() {
        let c = Some(hydo_image::kernels::CONTAINERS.to_string());
        let m = json!({"network": "loopback", "services": [{"name": "web"}]});
        let with = |copy_up: bool| {
            crate::oci::test_service(
                "web",
                json!({}),
                json!([{"dst": "~", "tmpfs": true, "copy_up": copy_up}]),
                false,
            )
        };
        for arch in ["x86_64", "arm64"] {
            for e in 8..=10 {
                assert_eq!(kernel_variant_at(&m, &[with(true)], arch, e), None, "{e}");
            }
            assert_eq!(kernel_variant_at(&m, &[with(true)], arch, 11), c, "{arch}");
            assert_eq!(kernel_variant_at(&m, &[with(false)], arch, 11), None);
            assert!(crate::oci::copy_up_tmpfs(&[with(true)]));
            assert!(!crate::oci::copy_up_tmpfs(&[with(false)]));
            let named = json!({"guest": {"kernel": "default"}, "services": []});
            assert_eq!(
                kernel_variant_at(&named, &[with(true)], arch, 11).as_deref(),
                Some("default")
            );
        }
    }
}
