//! appendsync: the smallest program that appends to a log the way Redis appends to its
//! append-only file with `appendfsync everysec` (Milestone 554, tentative number). It writes
//! fixed 64-byte records with `write()` to a file opened with `O_APPEND`, and calls
//! `fdatasync()` once a second. After each sync it stores the number of records the sync covered
//! in a second file, synced too, so a later boot knows which records were durable.
//!
//! Modes of `serve`:
//!
//! - `threaded` (Redis's way): the main thread appends a record every 2 ms; a second thread
//!   calls `fdatasync()` once a second, while the main thread keeps appending.
//! - `serial`: one thread appends, and once a second it stops and calls `fdatasync()` itself.
//! - `other`: `serial`, plus a thread that appends to another file and calls `fsync()` every
//!   100 ms, as a database on the same file system does.
//!
//! At start, `serve` reads the file that an earlier boot left: its size, the records that are
//! whole from its start, the zero bytes inside its size, and the count of synced records. It
//! appends one line about that to `boots.txt` (synced), cuts the file back to its whole records,
//! and appends from there.
//!
//! Commands:
//!
//! ```text
//! appendsync serve <dir> <threaded|serial|other>   the service
//! appendsync ready <dir>                           exit 0 when the log exists
//! appendsync step                                  one workload step: wait 800 ms
//! appendsync check <dir> <zeros|synced>            read boots.txt; exit 1 when a boot found
//!                                                  zero bytes inside the size (zeros), or fewer
//!                                                  whole records than were synced (synced)
//! appendsync scan <log> [<synced>]                 print one boot line for a log, change nothing
//! appendsync zeros <file>                          print a file's size and its zero bytes
//! appendsync logwrites <log> list                  the entries of a dm-log-writes log
//! appendsync logwrites <log> apply <img> <a> <b>   write entries a..b (b excluded) to an image
//! ```
//!
//! `zeros` and `logwrites` serve `native/logwrites.sh`, which runs the same program on a real
//! Linux kernel and a real ext4 over the device mapper's log-writes target, and replays the log
//! up to each flush: the states a disk with a volatile write cache can leave at a power loss.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::FileExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const REC: usize = 64;

/// Record `seq`: `R`, ten digits, a space, 51 copies of a letter that depends on `seq`, and a
/// newline. A record has no zero byte.
fn record(seq: u64) -> [u8; REC] {
    let mut r = [0u8; REC];
    let head = format!("R{seq:010} ");
    r[..12].copy_from_slice(head.as_bytes());
    let fill = b'a' + (seq % 26) as u8;
    for b in &mut r[12..REC - 1] {
        *b = fill;
    }
    r[REC - 1] = b'\n';
    r
}

/// What a boot found in the log.
struct Found {
    size: u64,
    whole: u64,
    zeros: u64,
    first_zero: Option<u64>,
    tail: &'static str,
}

fn scan(data: &[u8]) -> Found {
    let mut whole = 0u64;
    while (whole as usize + 1) * REC <= data.len()
        && data[whole as usize * REC..(whole as usize + 1) * REC] == record(whole)
    {
        whole += 1;
    }
    let zeros = data.iter().filter(|b| **b == 0).count() as u64;
    let first_zero = data.iter().position(|b| *b == 0).map(|p| p as u64);
    let rest = &data[whole as usize * REC..];
    let tail = if rest.is_empty() {
        "none"
    } else if rest.iter().all(|b| *b == 0) {
        "zeros"
    } else if rest.len() < REC && rest == &record(whole)[..rest.len()] {
        "part of a record"
    } else {
        "damaged"
    };
    Found {
        size: data.len() as u64,
        whole,
        zeros,
        first_zero,
        tail,
    }
}

fn read_synced(path: &str) -> u64 {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| {
            s.trim_matches(|c: char| c == '\0' || c.is_whitespace())
                .parse()
                .ok()
        })
        .unwrap_or(0)
}

fn line(f: &Found, synced: u64) -> String {
    format!(
        "size {}, {} whole records, synced {}, tail {}, {} zero bytes{}",
        f.size,
        f.whole,
        synced,
        f.tail,
        f.zeros,
        match f.first_zero {
            Some(o) => format!(
                " from offset {o} (synced records end at {})",
                synced * REC as u64
            ),
            None => String::new(),
        }
    )
}

fn say(s: &str) {
    println!("appendsync: {s}");
    let _ = std::io::stdout().flush();
}

fn store_synced(f: &File, n: u64) {
    let text = format!("{n:>20}\n");
    f.write_at(text.as_bytes(), 0).expect("write synced");
    f.sync_data().expect("fdatasync synced");
}

fn serve(dir: &str, mode: &str) {
    std::fs::create_dir_all(dir).expect("mkdir");
    let log = format!("{dir}/log.aof");
    let sp = format!("{dir}/synced");
    let mut start = 0u64;
    if let Ok(mut f) = File::open(&log) {
        let mut data = Vec::new();
        f.read_to_end(&mut data).expect("read log");
        let found = scan(&data);
        let synced = read_synced(&sp);
        let n = std::fs::read_to_string(format!("{dir}/boots.txt"))
            .map(|s| s.lines().count())
            .unwrap_or(0);
        let l = format!("boot {}: {}", n + 1, line(&found, synced));
        say(&l);
        let mut b = OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{dir}/boots.txt"))
            .expect("boots.txt");
        b.write_all(format!("{l}\n").as_bytes()).expect("boots");
        b.sync_all().expect("fsync boots");
        // cut the log back to its whole records, as redis-check-aof --fix does
        let w = OpenOptions::new().write(true).open(&log).expect("log");
        w.set_len(found.whole * REC as u64).expect("truncate");
        w.sync_all().expect("fsync log");
        start = found.whole;
    }
    let mut f = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log)
        .expect("open log");
    let sf = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(&sp)
        .expect("open synced");
    let synced_now = read_synced(&sp).min(start);
    store_synced(&sf, synced_now);
    File::open(dir)
        .and_then(|d| d.sync_all())
        .expect("fsync dir");
    say(&format!("serving in mode {mode} from record {start}"));
    let written = Arc::new(AtomicU64::new(start));
    let df = f.try_clone().expect("clone");
    match mode {
        "threaded" => {
            let w = written.clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(1));
                let n = w.load(Ordering::SeqCst);
                df.sync_data().expect("fdatasync");
                store_synced(&sf, n);
                say(&format!("synced {n} records"));
            });
            loop {
                let n = written.load(Ordering::SeqCst);
                f.write_all(&record(n)).expect("append");
                written.store(n + 1, Ordering::SeqCst);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        "serial" | "other" => {
            if mode == "other" {
                let op = format!("{dir}/other.log");
                std::thread::spawn(move || {
                    let mut o = OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(op)
                        .expect("other");
                    loop {
                        o.write_all(&[b'o'; REC]).expect("other append");
                        o.sync_all().expect("other fsync");
                        std::thread::sleep(Duration::from_millis(100));
                    }
                });
            }
            let mut last = Instant::now();
            loop {
                let n = written.load(Ordering::SeqCst);
                f.write_all(&record(n)).expect("append");
                written.store(n + 1, Ordering::SeqCst);
                if last.elapsed() >= Duration::from_secs(1) {
                    df.sync_data().expect("fdatasync");
                    store_synced(&sf, n + 1);
                    say(&format!("synced {} records", n + 1));
                    last = Instant::now();
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        m => {
            eprintln!("appendsync: unknown mode {m}");
            std::process::exit(2);
        }
    }
}

fn check(dir: &str, what: &str) -> i32 {
    let boots = std::fs::read_to_string(format!("{dir}/boots.txt")).unwrap_or_default();
    let mut bad = 0;
    for l in boots.lines() {
        // "boot K: size S, W whole records, synced N, tail T, Z zero bytes[ from offset O ...]"
        let parts: Vec<&str> = l.split_once(": ").map_or("", |x| x.1).split(", ").collect();
        let num = |i: usize, w: usize| -> u64 {
            parts
                .get(i)
                .and_then(|p| p.split(' ').nth(w))
                .and_then(|v| v.parse().ok())
                .unwrap_or(0)
        };
        let (whole, synced, zeros) = (num(1, 0), num(2, 1), num(4, 0));
        let failed = match what {
            "zeros" => zeros > 0,
            "synced" => whole < synced,
            _ => {
                eprintln!("appendsync: check zeros|synced");
                return 2;
            }
        };
        println!("{} {l}", if failed { "BAD" } else { "ok " });
        if failed {
            bad += 1;
        }
    }
    if bad > 0 {
        1
    } else {
        0
    }
}

/// The dm-log-writes log (drivers/md/dm-log-writes.c): a super block in sector 0, then one
/// entry per sector-sized header, each followed by its data (none for a discard or a mark).
struct Entry {
    sector: u64,
    nr: u64,
    flags: u64,
    data: Option<u64>,
    mark: String,
}

fn log_entries(log: &File) -> (u64, Vec<Entry>) {
    let mut sb = [0u8; 28];
    log.read_exact_at(&mut sb, 0).expect("log super");
    let u = |b: &[u8], i: usize| u64::from_le_bytes(b[i..i + 8].try_into().unwrap());
    assert_eq!(u(&sb, 0), 0x6a736677736872, "not a dm-log-writes log");
    let n = u(&sb, 16);
    let ss = u32::from_le_bytes(sb[24..28].try_into().unwrap()) as u64;
    let mut pos = ss;
    let mut out = Vec::new();
    for _ in 0..n {
        let mut h = vec![0u8; ss as usize];
        log.read_exact_at(&mut h, pos).expect("log entry");
        let (sector, nr, flags, dlen) = (u(&h, 0), u(&h, 8), u(&h, 16), u(&h, 24));
        let mark = if flags & 8 != 0 {
            String::from_utf8_lossy(&h[32..32 + dlen as usize]).into_owned()
        } else {
            String::new()
        };
        let discard = flags & 4 != 0;
        out.push(Entry {
            sector,
            nr,
            flags,
            data: (!discard && nr > 0).then_some(pos + ss),
            mark,
        });
        pos += ss + if discard { 0 } else { nr * ss };
    }
    (ss, out)
}

fn logwrites(a: &[String]) -> i32 {
    let log = File::open(&a[2]).expect("open log");
    let (ss, es) = log_entries(&log);
    match a[3].as_str() {
        "list" => {
            for (i, e) in es.iter().enumerate() {
                let mut f = Vec::new();
                for (bit, name) in [
                    (1, "flush"),
                    (2, "fua"),
                    (4, "discard"),
                    (8, "mark"),
                    (16, "meta"),
                ] {
                    if e.flags & bit != 0 {
                        f.push(name);
                    }
                }
                println!("{i} {} {} {} {}", e.sector, e.nr, f.join(","), e.mark);
            }
        }
        "apply" => {
            let img = OpenOptions::new().write(true).open(&a[4]).expect("image");
            let (from, to): (usize, usize) = (a[5].parse().unwrap(), a[6].parse().unwrap());
            for e in &es[from..to.min(es.len())] {
                let len = (e.nr * ss) as usize;
                let mut buf = vec![0u8; len];
                if let Some(off) = e.data {
                    log.read_exact_at(&mut buf, off).expect("entry data");
                } else if e.flags & 4 == 0 {
                    continue;
                }
                img.write_all_at(&buf, e.sector * ss).expect("image write");
            }
            img.sync_all().expect("fsync image");
        }
        w => {
            eprintln!("appendsync logwrites <log> list|apply, not {w}");
            return 2;
        }
    }
    0
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let arg = |i: usize| a.get(i).map(String::as_str).unwrap_or("");
    let code = match arg(1) {
        "serve" => {
            serve(arg(2), arg(3));
            0
        }
        "ready" => {
            if std::path::Path::new(&format!("{}/log.aof", arg(2))).exists() {
                0
            } else {
                1
            }
        }
        "step" => {
            std::thread::sleep(Duration::from_millis(800));
            0
        }
        "check" => check(arg(2), arg(3)),
        "scan" => {
            let data = std::fs::read(arg(2)).expect("read log");
            let synced = if arg(3).is_empty() {
                0
            } else {
                read_synced(arg(3))
            };
            println!("{}", line(&scan(&data), synced));
            0
        }
        "zeros" => {
            let data = std::fs::read(arg(2)).expect("read file");
            let zeros = data.iter().filter(|b| **b == 0).count();
            let first = data.iter().position(|b| *b == 0);
            println!(
                "size {}, {} zero bytes{}",
                data.len(),
                zeros,
                first
                    .map(|o| format!(" from offset {o}"))
                    .unwrap_or_default()
            );
            0
        }
        "logwrites" if a.len() >= 4 => logwrites(&a),
        _ => {
            eprintln!("appendsync serve|ready|step|check|scan|zeros|logwrites (see src/main.rs)");
            2
        }
    };
    std::process::exit(code);
}
