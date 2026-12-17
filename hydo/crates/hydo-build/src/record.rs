//! The image records (Milestone 155, crate `hydo-image`): `/etc/hydo/image.json` inside every
//! image (the guest kernel by sha256 and the fingerprint epoch; the same bytes from every hydo of
//! one epoch) and the build record `<image file>.json` next to it (the hydo version and commit,
//! the manifest's sha256, the service images' digests).

use crate::{fsx, oci::OciService, outln, Fail, Io};
use std::path::Path;

/// The kernel variant the manifest `m` asks for (`guest.kernel`, Milestone 256), if any. An
/// image service with `writable: overlay` (Milestone 434) needs overlayfs, which only the Mac and
/// KVM kernels for containers have, so such a manifest boots them without `guest.kernel`.
pub fn kernel_variant(m: &serde_json::Value) -> Option<String> {
    hydo_manifest::Guest::from_value(m)
        .kernel
        .or_else(|| uses_overlay(m).then(|| hydo_image::kernels::CONTAINERS.to_string()))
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

/// The kernel variant of a prepared build: [`kernel_variant`] of its manifest `m`, or the kernels
/// for containers when one of its image services `oci` has `writable: overlay`.
/// `oci::prepare` takes the image keys out of the manifest, so after it only `oci` knows them.
/// Before Milestone 440 (tentative number) the Mac's image of such a service booted the default
/// kernel, which has no overlayfs, and the service's start stopped with status 125.
pub fn kernel_variant_of(m: &serde_json::Value, oci: &[OciService]) -> Option<String> {
    kernel_variant(m).or_else(|| {
        oci.iter()
            .any(|o| o.overlay)
            .then(|| hydo_image::kernels::CONTAINERS.to_string())
    })
}

/// [`record_of`] of a prepared build, whose image services `oci` decide the kernel variant too
/// ([`kernel_variant_of`]).
pub fn record_of_build(
    m: &serde_json::Value,
    arch: &str,
    netns_kernel: bool,
    oci: &[OciService],
) -> hydo_image::ImageRecord {
    hydo_image::kernels::record_opts(
        arch,
        netns_kernel,
        kernel_variant_of(m, oci).as_deref(),
        proc_io(m),
    )
}

/// Whether the manifest `m` keeps the Mac and KVM guest kernels with `/proc/<pid>/io`
/// (`guest.proc_io`, Milestone 376; true unless it says false).
pub fn proc_io(m: &serde_json::Value) -> bool {
    hydo_manifest::Guest::from_value(m).proc_io
}

/// The image record of the manifest `m` for `arch` (`netns_kernel`: an arm64 image that needs the
/// second kernel): its kernel variant and `guest.proc_io` (`hydo_image::kernels::record_opts`).
pub fn record_of(m: &serde_json::Value, arch: &str, netns_kernel: bool) -> hydo_image::ImageRecord {
    hydo_image::kernels::record_opts(arch, netns_kernel, kernel_variant(m).as_deref(), proc_io(m))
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
