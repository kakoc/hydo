//! Milestone 528 (tentative number): the files of the run's folder that a power cut carries.
//!
//! The recovery boot after a power cut resumes the snapshot S0, from before provisioning, so the
//! run's folder (`/tmp/hydo`, on the guest's root) has none of the files that the first boot's
//! commands wrote there. A check that read a sign-in or a token that a `first_` command kept there
//! found nothing after every power cut, and reported a false loss (campaign T's Flagsmith folder).
//!
//! `hydo build` writes the names of the run's folder that the test names into the image
//! (`hydo_manifest::carry`, the plan's [`crate::plan::Plan::carry`]) when `guest.files_after_cut`
//! is on, the default from the fingerprint epoch 10. At a power cut the controller then lists
//! those files and folders ([`at_cut`]), reads each file, and reports them on one line
//! ([`PREFIX`], a JSON array of `[path, text]` pairs, paths relative to the run's folder), which
//! the recovery conversation is given ([`super::RecoveryInputs::files`]). The recovery boot writes
//! them back before its services start ([`in_recovery`]). At most [`MAX_BYTES`] are carried; a
//! file beyond, or one that is not UTF-8 text, is named in the log and not carried.
//!
//! A plan without names sends no command here and prints no line, so its runs send the same
//! commands as before.

use super::{bb, log, read_all, spawn_wait, write_cmd, Ctx, Step, F};
use hydo_agent_proto::msg::{Command, Read, Reply};

/// The report line that hands the carried files to the recovery boot.
pub const PREFIX: &str = "hydo-explore-files:";
/// The most bytes of files that one cut carries.
pub const MAX_BYTES: usize = 64 << 10;
/// The bytes of one read and one write of a carried file.
const PIECE: usize = 1000;

/// The file the listing goes to (hydo's own: `hydo_manifest::carry::own` names it).
fn list_file(ctx: &Ctx) -> String {
    format!("{}/carry.list", ctx.plan.layout.dir)
}

/// The report line's JSON of `files`.
pub fn line(files: &[(String, String)]) -> String {
    let v: Vec<serde_json::Value> = files
        .iter()
        .map(|(p, t)| serde_json::json!([p, t]))
        .collect();
    format!("{PREFIX} {}", serde_json::Value::Array(v))
}

/// The files of a report line ([`line`]); None for another line.
pub fn of_line(l: &str) -> Option<Vec<(String, String)>> {
    let rest = l.strip_prefix(PREFIX)?.trim();
    let v: Vec<(String, String)> = serde_json::from_str(rest).ok()?;
    Some(v)
}

/// The files of a run's transcript: its last [`PREFIX`] line (none without one).
pub fn of_transcript(t: &crate::Transcript) -> Vec<(String, String)> {
    t.records
        .iter()
        .filter_map(|r| match r {
            crate::Record::Report { line, .. } => of_line(line),
            _ => None,
        })
        .next_back()
        .unwrap_or_default()
}

/// A file read whole as hex and decoded (None when it cannot be read).
fn read_bytes(fx: &mut F<'_>, path: &str, size_left: usize) -> Step<Option<Vec<u8>>> {
    let mut b: Vec<u8> = Vec::new();
    loop {
        let r = super::call(
            fx,
            Command::Read(Read {
                path: path.into(),
                offset: (!b.is_empty()).then_some(b.len() as u64),
                max: PIECE as u32,
                hex: Some(true),
            }),
        )?;
        let Ok(Reply::Read(r)) = r else {
            return Ok(None);
        };
        if r.size as usize > size_left {
            return Ok(None);
        }
        let Some(part) = unhex(&r.data) else {
            return Ok(None);
        };
        let done = r.eof || part.is_empty();
        b.extend(part);
        if done {
            return Ok(Some(b));
        }
    }
}

fn unhex(h: &str) -> Option<Vec<u8>> {
    if !h.len().is_multiple_of(2) {
        return None;
    }
    (0..h.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(h.get(i..i + 2)?, 16).ok())
        .collect()
}

/// At a power cut, with every service and the workload frozen: the carried files of the plan's
/// names, reported on the [`PREFIX`] line. Nothing (no command, no line) without names.
pub(super) fn at_cut(fx: &mut F<'_>, ctx: &Ctx) -> Step<Vec<(String, String)>> {
    if ctx.plan.carry.is_empty() {
        return Ok(Vec::new());
    }
    let dir = &ctx.plan.layout.dir;
    let mut argv = vec![bb(ctx), "find".to_string()];
    argv.extend(ctx.plan.carry.iter().map(|n| format!("{dir}/{n}")));
    argv.extend(["-type".to_string(), "f".to_string()]);
    let out = list_file(ctx);
    spawn_wait(fx, "carry-list", argv, Vec::new(), &out, false)?;
    let listed = read_all(fx, &out)?;
    let mut paths: Vec<String> = listed
        .lines()
        .filter_map(|l| l.strip_prefix(&format!("{dir}/")))
        .filter(|p| !p.is_empty() && !p.split('/').any(|c| c == ".." || c == "."))
        .map(str::to_string)
        .collect();
    paths.sort();
    paths.dedup();
    let mut files = Vec::new();
    let mut left = MAX_BYTES;
    for p in paths {
        let full = format!("{dir}/{p}");
        match read_bytes(fx, &full, left)? {
            None => log(
                fx,
                format!(
                    "a power cut does not carry {full}: it cannot be read, or the files carried \
                     would pass {MAX_BYTES} bytes"
                ),
            ),
            Some(b) => match String::from_utf8(b) {
                Ok(t) => {
                    left -= t.len();
                    files.push((p, t));
                }
                Err(_) => log(
                    fx,
                    format!("a power cut does not carry {full}: it is not UTF-8 text"),
                ),
            },
        }
    }
    let names: Vec<&str> = files.iter().map(|(p, _)| p.as_str()).collect();
    log(
        fx,
        format!(
            "the files of {dir} carried into the recovery boot: {}",
            if names.is_empty() {
                "none".to_string()
            } else {
                names.join(" ")
            }
        ),
    );
    fx.report(line(&files));
    Ok(files)
}

/// Text cut into pieces of at most [`PIECE`] bytes on character boundaries.
fn pieces(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while rest.len() > PIECE {
        let mut i = PIECE;
        while !rest.is_char_boundary(i) {
            i -= 1;
        }
        let (a, b) = rest.split_at(i);
        out.push(a);
        rest = b;
    }
    out.push(rest);
    out
}

/// In the recovery boot, before its services start: the carried files, back in the run's folder
/// (the agent makes their folders). Nothing when the cut carried none.
pub(super) fn in_recovery(fx: &mut F<'_>, ctx: &Ctx) -> Step<()> {
    let dir = &ctx.plan.layout.dir;
    for (p, t) in &ctx.carried.files {
        let path = format!("{dir}/{p}");
        for (i, piece) in pieces(t).into_iter().enumerate() {
            super::post(fx, write_cmd(&path, piece, i > 0))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_gives_the_files_back() {
        let f = vec![
            ("api.session".to_string(), "tok 1 2\n".to_string()),
            ("st/a b".to_string(), "\"q\"\n\u{e9}".to_string()),
        ];
        let l = line(&f);
        assert!(l.starts_with("hydo-explore-files: [[\"api.session\",\"tok 1 2\\n\"]"));
        assert_eq!(of_line(&l), Some(f));
        assert_eq!(of_line(&line(&[])), Some(Vec::new()));
        assert_eq!(of_line("hydo-explore-acked: 1 2"), None);
    }

    #[test]
    fn pieces_keep_characters_whole() {
        let t = "\u{e9}".repeat(PIECE);
        let p = pieces(&t);
        assert_eq!(p.concat(), t);
        assert!(p.iter().all(|x| x.len() <= PIECE));
        assert_eq!(pieces(""), [""]);
        assert_eq!(unhex("74ff"), Some(vec![0x74, 0xff]));
        assert_eq!(unhex("7"), None);
    }
}
