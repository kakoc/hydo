//! Which hvx device and module a run used (Milestone 494, tentative number).
//!
//! A module change is proven on a side module with its own device (`/dev/hvxsb` next to the
//! main `/dev/hvx`), chosen with `HVX_DEV`. Before Milestone 494 nothing in a run's record said
//! which device the engine opened: `sudo` resets the environment, so an engine started through
//! `sudo env` without `HVX_DEV` among its words opened the main module, and `result.json` named
//! the main module's srcversion either way. The engine now prints one line, [`Device::note`], the
//! first time it opens the device; `hydo run` and the explorer read it back ([`Device::of_output`])
//! into `result.json` (`engine.device`, `engine.module_srcversion`).
//!
//! Every builder of hvx modules names the module as its device (`obj-m := NAME.o` with
//! `-DHVX_DEVNAME=NAME`), and the module registers a misc device of that name. So the device's
//! number leads to its misc name (`/sys/dev/char/<major>:<minor>` links to `.../misc/<name>`), and
//! the name leads to the module's srcversion (`/sys/module/<name>/srcversion`).

use std::path::Path;

/// The start of the engine's line that names its device.
pub const NOTE_PREFIX: &str = "hydo-hvx: the device ";

/// The main module's device.
pub const DEFAULT_DEV: &str = "/dev/hvx";

/// A device the engine opened, and the module behind it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    /// The path the engine opened (`HVX_DEV`, default `/dev/hvx`).
    pub path: String,
    /// The misc device's name, which is the module's name (`hvx`, `hvxsb`).
    pub module: String,
    /// The module's srcversion; None when `/sys/module/<module>/srcversion` cannot be read.
    pub srcversion: Option<String>,
}

impl Device {
    /// The engine's line: `hydo-hvx: the device /dev/hvxsb (module hvxsb, srcversion 38C8…)`.
    pub fn note(&self) -> String {
        format!(
            "{NOTE_PREFIX}{} (module {}, srcversion {})",
            self.path,
            self.module,
            self.srcversion.as_deref().unwrap_or("unknown")
        )
    }

    /// The device of one [`Device::note`] line.
    pub fn parse(line: &str) -> Option<Device> {
        let rest = line.trim_end().strip_prefix(NOTE_PREFIX)?;
        let (path, rest) = rest.split_once(" (module ")?;
        let (module, rest) = rest.split_once(", srcversion ")?;
        let sv = rest.strip_suffix(')')?;
        Some(Device {
            path: path.to_string(),
            module: module.to_string(),
            srcversion: (sv != "unknown" && !sv.is_empty()).then(|| sv.to_string()),
        })
    }

    /// The first device an engine's output names; None for an engine older than Milestone 494.
    pub fn of_output(output: &str) -> Option<Device> {
        output.lines().find_map(Device::parse)
    }

    /// Whether this is the main module's device.
    pub fn is_default(&self) -> bool {
        self.path == DEFAULT_DEV && self.module == "hvx"
    }

    /// The device at `path` on this host (see the module comment).
    pub fn of_path(path: &str) -> Device {
        identify(Path::new("/sys"), path, rdev_of(path))
    }
}

/// The device number of the character device at `path`.
#[cfg(unix)]
fn rdev_of(path: &str) -> Option<u64> {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let m = std::fs::metadata(path).ok()?;
    m.file_type().is_char_device().then(|| m.rdev())
}

#[cfg(not(unix))]
fn rdev_of(_path: &str) -> Option<u64> {
    None
}

/// Linux's major and minor numbers of a `dev_t` (glibc's `gnu_dev_major` and `gnu_dev_minor`).
pub fn major_minor(rdev: u64) -> (u64, u64) {
    let major = ((rdev >> 8) & 0xfff) | ((rdev >> 32) & !0xfff);
    let minor = (rdev & 0xff) | ((rdev >> 12) & !0xff);
    (major, minor)
}

/// The device at `path` with the number `rdev`, under the sysfs root `sys`. The module is the
/// misc device's name when sysfs names it, else the last part of the path.
pub fn identify(sys: &Path, path: &str, rdev: Option<u64>) -> Device {
    let from_sysfs = rdev.and_then(|r| {
        let (ma, mi) = major_minor(r);
        let link = std::fs::read_link(sys.join("dev/char").join(format!("{ma}:{mi}"))).ok()?;
        link.file_name().map(|n| n.to_string_lossy().into_owned())
    });
    let module = from_sysfs.unwrap_or_else(|| {
        Path::new(path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string())
    });
    let srcversion = std::fs::read_to_string(sys.join("module").join(&module).join("srcversion"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    Device {
        path: path.to_string(),
        module,
        srcversion,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_reads_back() {
        let d = Device {
            path: "/dev/hvxsb".into(),
            module: "hvxsb".into(),
            srcversion: Some("38C8E5602054A73BF3D8EFC".into()),
        };
        assert_eq!(
            d.note(),
            "hydo-hvx: the device /dev/hvxsb (module hvxsb, srcversion 38C8E5602054A73BF3D8EFC)"
        );
        assert_eq!(Device::parse(&d.note()), Some(d.clone()));
        let out = format!("hvx_boot: bzImage v2.15\n{}\nRESULT one fp=0\n", d.note());
        assert_eq!(Device::of_output(&out), Some(d.clone()));
        assert!(!d.is_default());
        let none = Device {
            srcversion: None,
            ..d
        };
        assert!(none.note().ends_with("srcversion unknown)"));
        assert_eq!(Device::parse(&none.note()), Some(none));
        assert_eq!(Device::of_output("RESULT one fp=0\n"), None);
    }

    #[test]
    fn major_minor_of_misc_devices() {
        // makedev(10, 261) as glibc encodes it
        let rdev = (10u64 << 8) | (261 & 0xff) | ((261 & !0xff) << 12);
        assert_eq!(major_minor(rdev), (10, 261));
        assert_eq!(major_minor((10 << 8) | 62), (10, 62));
    }

    #[cfg(unix)]
    #[test]
    fn identify_follows_sysfs() {
        let t = std::env::temp_dir().join(format!("hydo-hvx-device-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        std::fs::create_dir_all(t.join("dev/char")).unwrap();
        std::fs::create_dir_all(t.join("module/hvxsb")).unwrap();
        std::fs::create_dir_all(t.join("module/hvx")).unwrap();
        std::fs::write(
            t.join("module/hvxsb/srcversion"),
            "38C8E5602054A73BF3D8EFC\n",
        )
        .unwrap();
        std::fs::write(t.join("module/hvx/srcversion"), "50189A3BAE396F349F4F6A8\n").unwrap();
        std::os::unix::fs::symlink(
            "../../devices/virtual/misc/hvxsb",
            t.join("dev/char/10:262"),
        )
        .unwrap();
        let rdev = (10u64 << 8) | (262 & 0xff) | ((262 & !0xff) << 12);
        // a node under another path still names the module behind its number
        let d = identify(&t, "/tmp/side-node", Some(rdev));
        assert_eq!(d.module, "hvxsb");
        assert_eq!(d.srcversion.as_deref(), Some("38C8E5602054A73BF3D8EFC"));
        // without the number: the path's last part
        let d = identify(&t, "/dev/hvx", None);
        assert_eq!(d.module, "hvx");
        assert_eq!(d.srcversion.as_deref(), Some("50189A3BAE396F349F4F6A8"));
        assert!(d.is_default());
        let d = identify(&t, "/dev/hvxnone", None);
        assert_eq!(d.srcversion, None);
        let _ = std::fs::remove_dir_all(&t);
    }
}
