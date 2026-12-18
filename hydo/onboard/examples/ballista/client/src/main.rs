//! bq: hydo's test client for Apache DataFusion Ballista.
//!
//! The data set is known in advance: `bq setup` writes it as CSV files to the shared data disk,
//! and every query's right answer is computed here in plain Rust. The promise under test: a query
//! either returns the right answer or fails with an error, never a wrong or partial answer, and
//! every job that the scheduler accepted ends (succeeds or fails) once the faults are over.
//!
//!   bq setup                 write the data set to /data/t (once)
//!   bq settle SECS           wait for two executors and a first right answer
//!   bq query [ID]            one query (ID 1..5, or one picked by HYDO_SEED); exit 100 on a wrong answer
//!   bq check final           every query once; exit 100 on a wrong answer, 1 on an error
//!   bq check jobs            every job the scheduler lists has ended; exit 1 otherwise
//!
//! Exit status 100 is a violation for hydo. An error answer is allowed, and so is no answer in
//! time while the job still runs. No answer for a job that the scheduler accepted and then
//! finished or forgot is a violation: the client would wait for ever.

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use ballista::datafusion::arrow::array::RecordBatch;
use ballista::datafusion::arrow::util::display::{ArrayFormatter, FormatOptions};
use ballista::datafusion::execution::SessionStateBuilder;
use ballista::datafusion::prelude::{SessionConfig, SessionContext};
use ballista::prelude::*;

const DIR: &str = "/data/t";
const N: i64 = 1_200_000; // rows of fact
const FILES: i64 = 8; // CSV files of fact
const SCHEDULER: &str = "scheduler:50050";
const QUERY_TIMEOUT: Duration = Duration::from_secs(150);

fn g(id: i64) -> i64 {
    id % 97
}
fn d(id: i64) -> i64 {
    id % 13
}
fn v(id: i64) -> i64 {
    (id * 7919) % 10007
}
fn w(d: i64) -> i64 {
    d * 3 + 1
}

struct Query {
    id: u32,
    sql: &'static str,
    expect: fn() -> Vec<String>,
}

const QUERIES: &[Query] = &[
    Query {
        id: 1,
        sql: "SELECT g, count(*) AS c, sum(v) AS s, min(id) AS lo, max(id) AS hi FROM fact GROUP BY g ORDER BY g",
        expect: expect_q1,
    },
    Query {
        id: 2,
        sql: "SELECT f.d, s.w, count(*) AS c, sum(f.v * s.w) AS s FROM fact f JOIN dims s ON f.d = s.d WHERE s.w > 5 GROUP BY f.d, s.w ORDER BY f.d",
        expect: expect_q2,
    },
    Query {
        id: 3,
        sql: "SELECT id, v FROM fact WHERE v > 9990 ORDER BY v DESC, id ASC LIMIT 40",
        expect: expect_q3,
    },
    Query {
        id: 4,
        sql: "SELECT count(*) AS c, sum(v) AS s, count(DISTINCT g) AS dg FROM fact",
        expect: expect_q4,
    },
    Query {
        id: 5,
        sql: "SELECT a.g, count(*) AS c, sum(b.v) AS s FROM fact a JOIN fact b ON a.id = b.id + 1 WHERE a.g < 5 GROUP BY a.g ORDER BY a.g",
        expect: expect_q5,
    },
];

fn expect_q1() -> Vec<String> {
    let mut c = [0i64; 97];
    let mut s = [0i64; 97];
    let mut lo = [i64::MAX; 97];
    let mut hi = [i64::MIN; 97];
    for id in 0..N {
        let k = g(id) as usize;
        c[k] += 1;
        s[k] += v(id);
        lo[k] = lo[k].min(id);
        hi[k] = hi[k].max(id);
    }
    (0..97).map(|k| format!("{k}|{}|{}|{}|{}", c[k], s[k], lo[k], hi[k])).collect()
}

fn expect_q2() -> Vec<String> {
    let mut c = [0i64; 13];
    let mut s = [0i64; 13];
    for id in 0..N {
        let k = d(id) as usize;
        c[k] += 1;
        s[k] += v(id) * w(d(id));
    }
    (0..13i64)
        .filter(|&k| w(k) > 5)
        .map(|k| format!("{k}|{}|{}|{}", w(k), c[k as usize], s[k as usize]))
        .collect()
}

fn expect_q3() -> Vec<String> {
    let mut rows: Vec<(i64, i64)> = (0..N).filter(|&id| v(id) > 9990).map(|id| (id, v(id))).collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    rows.truncate(40);
    rows.into_iter().map(|(id, v)| format!("{id}|{v}")).collect()
}

fn expect_q4() -> Vec<String> {
    let s: i64 = (0..N).map(v).sum();
    vec![format!("{N}|{s}|97")]
}

fn expect_q5() -> Vec<String> {
    let mut c = [0i64; 5];
    let mut s = [0i64; 5];
    for id in 1..N {
        let k = g(id);
        if k < 5 {
            c[k as usize] += 1;
            s[k as usize] += v(id - 1);
        }
    }
    (0..5).map(|k| format!("{k}|{}|{}", c[k], s[k])).collect()
}

fn setup() -> std::io::Result<()> {
    let done = Path::new(DIR).join("ready");
    if done.exists() {
        println!("bq setup: the data set is already in {DIR}");
        return Ok(());
    }
    std::fs::create_dir_all(format!("{DIR}/fact"))?;
    std::fs::create_dir_all(format!("{DIR}/dims"))?;
    let per = N / FILES;
    for f in 0..FILES {
        let mut out = String::from("id,g,d,v\n");
        for id in f * per..(f + 1) * per {
            let _ = writeln!(out, "{id},{},{},{}", g(id), d(id), v(id));
        }
        std::fs::write(format!("{DIR}/fact/part-{f}.csv"), out)?;
    }
    let mut out = String::from("d,w,name\n");
    for k in 0..13 {
        let _ = writeln!(out, "{k},{},n{k}", w(k));
    }
    std::fs::write(format!("{DIR}/dims/part-0.csv"), out)?;
    std::fs::write(&done, "ok\n")?;
    println!("bq setup: {N} rows of fact in {FILES} files, 13 rows of dims, in {DIR}");
    Ok(())
}

async fn connect(job: &str) -> datafusion::error::Result<SessionContext> {
    let config = SessionConfig::new_with_ballista()
        .with_target_partitions(4)
        .with_ballista_job_name(job);
    let state = SessionStateBuilder::new().with_config(config).with_default_features().build();
    let ctx = SessionContext::remote_with_state(&format!("df://{SCHEDULER}"), state).await?;
    ctx.sql(&format!(
        "CREATE EXTERNAL TABLE fact (id BIGINT, g BIGINT, d BIGINT, v BIGINT) STORED AS CSV LOCATION '{DIR}/fact/' OPTIONS ('format.has_header' 'true')"
    ))
    .await?;
    ctx.sql(&format!(
        "CREATE EXTERNAL TABLE dims (d BIGINT, w BIGINT, name VARCHAR) STORED AS CSV LOCATION '{DIR}/dims/' OPTIONS ('format.has_header' 'true')"
    ))
    .await?;
    Ok(ctx)
}

fn rows(batches: &[RecordBatch]) -> Vec<String> {
    let opts = FormatOptions::default();
    let mut out = Vec::new();
    for b in batches {
        let fmts: Vec<_> = b.columns().iter().map(|c| ArrayFormatter::try_new(c.as_ref(), &opts).unwrap()).collect();
        for r in 0..b.num_rows() {
            out.push(fmts.iter().map(|f| f.value(r).to_string()).collect::<Vec<_>>().join("|"));
        }
    }
    out
}

enum Outcome {
    Right(usize),
    Wrong(String),
    Error(String),
    /// No answer within QUERY_TIMEOUT: what the scheduler said about the job then, and whether
    /// that breaks the promise (the job was accepted and then ended or vanished while the client
    /// still waited).
    NoAnswer(String, bool),
}

/// One job of /api/jobs: id, name and the plain status word.
struct Job {
    id: String,
    name: String,
    status: String,
}

fn jobs(body: &str) -> Vec<Job> {
    // The answer is a JSON array of objects with "job_id", "job_name" and "status" (Queued,
    // Running, Completed, Failed or Invalid); a small scan is enough, so the client needs no
    // JSON library.
    let mut out = Vec::new();
    for obj in body.split("{\"job_id\"").skip(1) {
        let field = |k: &str| -> String {
            obj.split(&format!("\"{k}\":")).nth(1).map(|r| r.trim_start().trim_start_matches('"').chars().take_while(|c| *c != '"' && *c != ',').collect()).unwrap_or_default()
        };
        let id: String = obj.trim_start_matches(':').trim_start().trim_start_matches('"').chars().take_while(|c| *c != '"').collect();
        out.push(Job { id, name: field("job_name"), status: field("status") });
    }
    out
}

/// One assertion record on the console: hydo reads it as an event, and a reaction of a schedule
/// can act at it.
fn record(id: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().write(true).open("/dev/console") {
        let _ = writeln!(f, "HYDO-ASSERT {{\"t\":\"sometimes\",\"id\":\"{id}\",\"ok\":true}}");
    }
}

fn ended(status: &str) -> bool {
    status == "Completed" || status == "Failed"
}

async fn scheduler_jobs() -> Option<Vec<Job>> {
    tokio::task::spawn_blocking(|| http_get("/api/jobs").ok().map(|b| jobs(&b))).await.ok().flatten()
}

async fn run(q: &Query) -> Outcome {
    // A name of its own for each job, so the job list tells which job is this query's.
    let tag = std::env::var("HYDO_CMD_ID").unwrap_or_else(|_| std::process::id().to_string());
    let job = format!("hydo q{} {tag}", q.id);
    let work = async {
        let ctx = connect(&job).await?;
        let df = ctx.sql(q.sql).await?;
        df.collect().await
    };
    // While the query runs, watch the scheduler's job list for this job (every 100 ms): the id it
    // gets, and the moment it runs.
    let seen: std::sync::Arc<std::sync::Mutex<Option<String>>> = Default::default();
    let watch = {
        let (seen, job) = (seen.clone(), job.clone());
        tokio::spawn(async move {
            loop {
                if let Some(list) = scheduler_jobs().await {
                    if let Some(j) = list.iter().find(|j| j.name == job) {
                        let first = seen.lock().unwrap().is_none();
                        seen.lock().unwrap().get_or_insert(j.id.clone());
                        if first && j.status == "Running" {
                            // An event for hydo's reactions (A=bq.job_running+<ms>:kill-now-scheduler).
                            record("bq.job_running");
                        }
                    }
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        })
    };
    let result = tokio::time::timeout(QUERY_TIMEOUT, work).await;
    watch.abort();
    match result {
        Err(_) => {
            let id = seen.lock().unwrap().clone();
            let Some(id) = id else {
                return Outcome::NoAnswer(format!("job '{job}' never appeared in the scheduler's job list"), false);
            };
            match scheduler_jobs().await {
                None => Outcome::NoAnswer(format!("job {id} ('{job}'); the scheduler's job list does not answer"), false),
                Some(list) => match list.iter().find(|j| j.id == id) {
                    None => Outcome::NoAnswer(
                        format!("the scheduler accepted job {id} ('{job}') and no longer knows it, and the client still waits for it"),
                        true,
                    ),
                    Some(j) if ended(&j.status) => Outcome::NoAnswer(
                        format!("job {id} ('{job}') is {} at the scheduler, and the client still waits for it", j.status),
                        true,
                    ),
                    Some(j) => Outcome::NoAnswer(format!("job {id} ('{job}') is still {}", j.status), false),
                },
            }
        }
        Ok(Err(e)) => Outcome::Error(e.to_string()),
        Ok(Ok(batches)) => {
            let got = rows(&batches);
            let want = (q.expect)();
            if got == want {
                return Outcome::Right(got.len());
            }
            let mut msg = format!("q{}: {} rows, expected {}", q.id, got.len(), want.len());
            if let Some(i) = (0..got.len().max(want.len())).find(|&i| got.get(i) != want.get(i)) {
                let _ = write!(
                    msg,
                    "; first difference at row {i}: got {:?}, expected {:?}",
                    got.get(i).map(String::as_str).unwrap_or("(none)"),
                    want.get(i).map(String::as_str).unwrap_or("(none)")
                );
            }
            Outcome::Wrong(msg)
        }
    }
}

fn pick() -> u32 {
    // HYDO_SEED is hydo's number for the command's own choices; the clock is the fallback.
    let n: u64 = std::env::var("HYDO_SEED").ok().and_then(|s| s.parse().ok()).unwrap_or_else(|| {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.subsec_nanos() as u64 / 1000).unwrap_or(0)
    });
    (n % QUERIES.len() as u64) as u32 + 1
}

fn short(e: &str) -> String {
    let e = e.replace('\n', " ");
    if e.len() > 400 { format!("{}...", &e[..400]) } else { e }
}

/// GET path from the scheduler's REST API (HTTP/1.0, so the body ends at the close).
fn http_get(path: &str) -> std::io::Result<String> {
    let mut s = TcpStream::connect(SCHEDULER)?;
    s.set_read_timeout(Some(Duration::from_secs(10)))?;
    write!(s, "GET {path} HTTP/1.0\r\nHost: scheduler\r\n\r\n")?;
    let mut body = String::new();
    s.read_to_string(&mut body)?;
    match body.split_once("\r\n\r\n") {
        Some((head, b)) if head.starts_with("HTTP/1.") && head.contains(" 200") => Ok(b.to_string()),
        _ => Err(std::io::Error::other(format!("unexpected answer: {}", short(&body)))),
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let code = match a.as_slice() {
        ["setup"] => match setup() {
            Ok(()) => 0,
            Err(e) => {
                println!("bq setup: {e}");
                1
            }
        },
        ["settle", secs] => settle(secs.parse().unwrap_or(120)).await,
        ["query"] => query(pick()).await,
        ["query", id] => query(id.parse().unwrap_or(1)).await,
        ["check", "final"] => check_final().await,
        ["check", "jobs"] => check_jobs(),
        ["jobs"] => {
            println!("{}", http_get("/api/jobs").unwrap_or_else(|e| e.to_string()));
            0
        }
        _ => {
            eprintln!("usage: bq setup | settle SECS | query [ID] | check final | check jobs | jobs");
            2
        }
    };
    std::process::exit(code);
}

async fn settle(secs: u64) -> i32 {
    let end = Instant::now() + Duration::from_secs(secs);
    let mut last = String::new();
    while Instant::now() < end {
        let executors = http_get("/api/executors").map(|b| b.matches("\"host\"").count()).unwrap_or(0);
        if executors >= 2 {
            match run(&QUERIES[3]).await {
                Outcome::Right(_) => {
                    println!("bq settle: {executors} executors, q4 answered right");
                    return 0;
                }
                Outcome::Wrong(m) => {
                    println!("bq settle: WRONG answer before any fault: {m}");
                    return 100;
                }
                Outcome::Error(e) => last = short(&e),
                Outcome::NoAnswer(m, _) => last = format!("no answer: {m}"),
            }
        } else {
            last = format!("{executors} executors registered");
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    println!("bq settle: not ready after {secs} s: {last}");
    1
}

async fn query(id: u32) -> i32 {
    let Some(q) = QUERIES.iter().find(|q| q.id == id) else {
        println!("bq query: no query {id}");
        return 2;
    };
    let t = Instant::now();
    match run(q).await {
        Outcome::Right(n) => {
            println!("bq query q{id}: right answer, {n} rows, {} ms", t.elapsed().as_millis());
            0
        }
        Outcome::Wrong(m) => {
            println!("bq query: WRONG answer: {m}");
            100
        }
        Outcome::Error(e) => {
            println!("bq query q{id}: failed with an error after {} ms (allowed): {}", t.elapsed().as_millis(), short(&e));
            0
        }
        Outcome::NoAnswer(m, false) => {
            println!("bq query q{id}: no answer within {} s (allowed during faults): {m}", QUERY_TIMEOUT.as_secs());
            0
        }
        Outcome::NoAnswer(m, true) => {
            println!("bq query q{id}: NO ANSWER within {} s: {m}", QUERY_TIMEOUT.as_secs());
            100
        }
    }
}

async fn check_final() -> i32 {
    let mut code = 0;
    for q in QUERIES {
        match run(q).await {
            Outcome::Right(n) => println!("q{}: right, {n} rows", q.id),
            Outcome::Wrong(m) => {
                println!("WRONG answer: {m}");
                code = 100;
            }
            Outcome::Error(e) => {
                println!("q{}: error after the faults: {}", q.id, short(&e));
                if code == 0 {
                    code = 1;
                }
            }
            Outcome::NoAnswer(m, _) => {
                println!("q{}: no answer within {} s after the faults: {m}", q.id, QUERY_TIMEOUT.as_secs());
                if code == 0 {
                    code = 1;
                }
            }
        }
    }
    code
}

fn check_jobs() -> i32 {
    match http_get("/api/jobs") {
        Err(e) => {
            println!("the scheduler's job list: {e}");
            1
        }
        Ok(body) => {
            let open: Vec<String> =
                jobs(&body).into_iter().filter(|j| !ended(&j.status)).map(|j| format!("{} ({}) {}", j.id, j.name, j.status)).collect();
            if open.is_empty() {
                println!("every job has ended ({} listed)", body.matches("\"job_id\"").count());
                0
            } else {
                println!("{} jobs have not ended: {}", open.len(), open.join("; "));
                1
            }
        }
    }
}
