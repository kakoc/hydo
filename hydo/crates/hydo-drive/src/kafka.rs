//! Kafka's protocol, in the versions that Kafka 3 and Kafka 4 both keep: Metadata v1, CreateTopics
//! v2, Produce v3 (one record batch of format 2, uncompressed, `acks=all`) and Fetch v4. Each
//! request opens its own connection. A topic of the plan has one partition, so an item's offset
//! names it, and the read-back fetches the record at that offset (or scans the partition for an
//! item without an acknowledged offset) and compares its key and value.

use crate::bits::crc32c;
use crate::net::{timeout, Net};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};

fn connect(addr: &str) -> Result<TcpStream, String> {
    let t = timeout();
    let a = addr
        .to_socket_addrs()
        .map_err(|e| format!("{addr}: {e}"))?
        .next()
        .ok_or(format!("{addr}: no address"))?;
    let s = TcpStream::connect_timeout(&a, t).map_err(|e| format!("{addr}: {e}"))?;
    let _ = s.set_read_timeout(Some(t));
    let _ = s.set_write_timeout(Some(t));
    let _ = s.set_nodelay(true);
    Ok(s)
}

// ---------------------------------------------------------------- encoding

#[derive(Default)]
pub struct Buf(pub Vec<u8>);

impl Buf {
    fn i8(&mut self, v: i8) -> &mut Self {
        self.0.push(v as u8);
        self
    }
    fn i16(&mut self, v: i16) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn i32(&mut self, v: i32) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn i64(&mut self, v: i64) -> &mut Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    fn str(&mut self, s: &str) -> &mut Self {
        self.i16(s.len() as i16);
        self.0.extend_from_slice(s.as_bytes());
        self
    }
    fn varint(&mut self, v: i64) -> &mut Self {
        let mut z = ((v << 1) ^ (v >> 63)) as u64;
        loop {
            if z < 0x80 {
                self.0.push(z as u8);
                return self;
            }
            self.0.push((z as u8 & 0x7f) | 0x80);
            z >>= 7;
        }
    }
}

/// A reader of an answer; every read past the end gives `None`.
pub struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Rd<'a> {
    pub fn new(b: &'a [u8]) -> Self {
        Rd { b, at: 0 }
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let s = self.b.get(self.at..self.at.checked_add(n)?)?;
        self.at += n;
        Some(s)
    }
    fn i8(&mut self) -> Option<i8> {
        Some(self.take(1)?[0] as i8)
    }
    fn i16(&mut self) -> Option<i16> {
        Some(i16::from_be_bytes(self.take(2)?.try_into().ok()?))
    }
    fn i32(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }
    fn i64(&mut self) -> Option<i64> {
        Some(i64::from_be_bytes(self.take(8)?.try_into().ok()?))
    }
    fn str(&mut self) -> Option<String> {
        let n = self.i16()?;
        if n < 0 {
            return Some(String::new());
        }
        Some(String::from_utf8_lossy(self.take(n as usize)?).to_string())
    }
    fn varint(&mut self) -> Option<i64> {
        let (mut z, mut shift) = (0u64, 0);
        loop {
            let b = self.take(1)?[0];
            z |= ((b & 0x7f) as u64) << shift;
            if b & 0x80 == 0 {
                break;
            }
            shift += 7;
            if shift > 63 {
                return None;
            }
        }
        Some((z >> 1) as i64 ^ -((z & 1) as i64))
    }
    fn bytes_v(&mut self) -> Option<Option<&'a [u8]>> {
        let n = self.varint()?;
        if n < 0 {
            return Some(None);
        }
        Some(Some(self.take(n as usize)?))
    }
    fn left(&self) -> usize {
        self.b.len().saturating_sub(self.at)
    }
}

/// A request frame: size, api key, version, correlation id, client id, body.
fn frame(api: i16, version: i16, body: &[u8]) -> Vec<u8> {
    let mut h = Buf::default();
    h.i16(api).i16(version).i32(1).str("hydo-drive");
    h.0.extend_from_slice(body);
    let mut o = (h.0.len() as i32).to_be_bytes().to_vec();
    o.extend_from_slice(&h.0);
    o
}

/// One request and its answer's body. `sent` tells a failure before the request left from one
/// after it.
fn call(addr: &str, api: i16, version: i16, body: &[u8]) -> Net<Vec<u8>> {
    let mut s = match connect(addr) {
        Ok(s) => s,
        Err(e) => return Net::Fail(e),
    };
    if let Err(e) = s.write_all(&frame(api, version, body)) {
        return Net::Unknown(format!("{addr}: {e}"));
    }
    let mut n = [0u8; 4];
    if let Err(e) = s.read_exact(&mut n) {
        return Net::Unknown(format!("{addr}: {e}"));
    }
    let len = i32::from_be_bytes(n).max(0) as usize;
    if len > 64 << 20 {
        return Net::Unknown(format!("{addr}: an answer of {len} bytes"));
    }
    let mut b = vec![0u8; len];
    if let Err(e) = s.read_exact(&mut b) {
        return Net::Unknown(format!("{addr}: {e}"));
    }
    // the correlation id
    Net::Answer(b.get(4..).unwrap_or(&[]).to_vec())
}

// ---------------------------------------------------------------- metadata

#[derive(Debug, Clone, Default)]
pub struct Meta {
    pub brokers: Vec<(i32, String)>,
    pub controller: i32,
    /// The partition 0 leader of the topic, and the topic's error code.
    pub leader: Option<i32>,
    pub topic_error: i16,
}

/// The brokers, and the topic's leader. An empty topic asks for no topic (Metadata v1 creates
/// a topic it is asked about when the broker creates topics on use).
pub fn metadata(addr: &str, topic: &str) -> Net<Meta> {
    let mut b = Buf::default();
    if topic.is_empty() {
        b.i32(0);
    } else {
        b.i32(1).str(topic);
    }
    let a = match call(addr, 3, 1, &b.0) {
        Net::Answer(a) => a,
        Net::Fail(e) => return Net::Fail(e),
        Net::Unknown(e) => return Net::Unknown(e),
    };
    let parse = || -> Option<Meta> {
        let mut r = Rd::new(&a);
        let mut m = Meta::default();
        for _ in 0..r.i32()? {
            let id = r.i32()?;
            let host = r.str()?;
            let port = r.i32()?;
            let _rack = r.str()?;
            m.brokers.push((id, format!("{host}:{port}")));
        }
        m.controller = r.i32()?;
        for _ in 0..r.i32()? {
            let err = r.i16()?;
            let name = r.str()?;
            let _internal = r.i8()?;
            for _ in 0..r.i32()? {
                let _perr = r.i16()?;
                let idx = r.i32()?;
                let leader = r.i32()?;
                for _ in 0..r.i32()? {
                    r.i32()?;
                }
                for _ in 0..r.i32()? {
                    r.i32()?;
                }
                if name == topic && idx == 0 && leader >= 0 {
                    m.leader = Some(leader);
                }
            }
            if name == topic {
                m.topic_error = err;
            }
        }
        Some(m)
    };
    match parse() {
        Some(m) => Net::Answer(m),
        None => Net::Unknown(format!("{addr}: a malformed metadata answer")),
    }
}

/// The address of a broker: as the metadata names it when it answers there, else the plan's.
fn broker_addr(plan_addr: &str, m: &Meta, id: Option<i32>) -> String {
    let Some(id) = id else {
        return plan_addr.to_string();
    };
    if m.brokers.len() <= 1 {
        return plan_addr.to_string();
    }
    match m.brokers.iter().find(|b| b.0 == id) {
        Some((_, a)) if connect(a).is_ok() => a.clone(),
        _ => plan_addr.to_string(),
    }
}

/// Creates the topic with one partition; an existing topic is fine.
pub fn create_topic(addr: &str, topic: &str, replicas: u32) -> Result<(), String> {
    let m = match metadata(addr, topic) {
        Net::Answer(m) => m,
        Net::Fail(e) | Net::Unknown(e) => return Err(e),
    };
    if m.leader.is_some() && m.topic_error == 0 {
        return Ok(());
    }
    let mut b = Buf::default();
    b.i32(1)
        .str(topic)
        .i32(1)
        .i16(replicas.max(1) as i16)
        .i32(0)
        .i32(0)
        .i32(30_000)
        .i8(0);
    let to = broker_addr(addr, &m, Some(m.controller));
    match call(&to, 19, 2, &b.0) {
        Net::Answer(a) => {
            let mut r = Rd::new(&a);
            let parsed = (|| {
                r.i32()?;
                r.i32()?;
                r.str()?;
                let err = r.i16()?;
                let msg = r.str()?;
                Some((err, msg))
            })();
            match parsed {
                // 36: the topic exists already
                Some((0, _)) | Some((36, _)) => Ok(()),
                Some((e, msg)) => Err(format!("CreateTopics: error {e} {msg}")),
                None => Err("CreateTopics: a malformed answer".into()),
            }
        }
        Net::Fail(e) | Net::Unknown(e) => Err(e),
    }
}

// ---------------------------------------------------------------- produce and fetch

/// One record batch of format 2 with one record.
pub fn record_batch(key: &[u8], value: &[u8], ts_ms: i64) -> Vec<u8> {
    let mut rec = Buf::default();
    rec.i8(0).varint(0).varint(0);
    rec.varint(key.len() as i64);
    rec.0.extend_from_slice(key);
    rec.varint(value.len() as i64);
    rec.0.extend_from_slice(value);
    rec.varint(0);
    let mut records = Buf::default();
    records.varint(rec.0.len() as i64);
    records.0.extend_from_slice(&rec.0);
    // from the attributes on: what the CRC covers
    let mut tail = Buf::default();
    tail.i16(0)
        .i32(0)
        .i64(ts_ms)
        .i64(ts_ms)
        .i64(-1)
        .i16(-1)
        .i32(-1)
        .i32(1);
    tail.0.extend_from_slice(&records.0);
    let mut b = Buf::default();
    b.i64(0)
        .i32((4 + 1 + 4 + tail.0.len()) as i32)
        .i32(-1)
        .i8(2);
    b.0.extend_from_slice(&crc32c(&tail.0).to_be_bytes());
    b.0.extend_from_slice(&tail.0);
    b.0
}

/// Error codes of a produce that certainly did not append: unknown topic, not the leader,
/// not enough replicas (refused before the append), a corrupt or too large message.
const NOT_APPENDED: [i16; 6] = [2, 3, 6, 10, 19, 87];

/// Produces one record with `acks=all`; the answer is its offset.
pub fn produce(addr: &str, topic: &str, key: &[u8], value: &[u8]) -> Net<i64> {
    let m = match metadata(addr, topic) {
        Net::Answer(m) => m,
        Net::Fail(e) | Net::Unknown(e) => return Net::Fail(e),
    };
    let Some(leader) = m.leader else {
        return Net::Fail(format!(
            "{addr}: the topic {topic} has no leader (error {})",
            m.topic_error
        ));
    };
    let to = broker_addr(addr, &m, Some(leader));
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let batch = record_batch(key, value, ts);
    let mut b = Buf::default();
    b.i16(-1)
        .i16(-1)
        .i32(10_000)
        .i32(1)
        .str(topic)
        .i32(1)
        .i32(0);
    b.i32(batch.len() as i32);
    b.0.extend_from_slice(&batch);
    match call(&to, 0, 3, &b.0) {
        Net::Answer(a) => {
            let mut r = Rd::new(&a);
            let parsed = (|| {
                r.i32()?;
                r.str()?;
                r.i32()?;
                r.i32()?;
                let err = r.i16()?;
                let off = r.i64()?;
                Some((err, off))
            })();
            match parsed {
                Some((0, off)) => Net::Answer(off),
                Some((e, _)) if NOT_APPENDED.contains(&e) => {
                    Net::Fail(format!("{to}: Produce error {e}"))
                }
                Some((e, _)) => Net::Unknown(format!("{to}: Produce error {e}")),
                None => Net::Unknown(format!("{to}: a malformed Produce answer")),
            }
        }
        other => other.map_err_only(),
    }
}

impl Net<Vec<u8>> {
    fn map_err_only<T>(self) -> Net<T> {
        match self {
            Net::Fail(e) => Net::Fail(e),
            Net::Unknown(e) => Net::Unknown(e),
            Net::Answer(_) => Net::Unknown("an answer".into()),
        }
    }
}

/// A record of a fetch: its offset, key and value.
pub type Rec = (i64, Vec<u8>, Vec<u8>);

/// The records of a fetch's record batches (uncompressed ones; a compressed batch is an error).
pub fn batches(b: &[u8]) -> Result<Vec<Rec>, String> {
    let mut o = Vec::new();
    let mut r = Rd::new(b);
    while r.left() >= 61 {
        let start = r.at;
        let base = r.i64().unwrap_or(0);
        let len = r.i32().unwrap_or(0).max(0) as usize;
        if r.left() < len {
            break; // a partial batch at the end of a fetch
        }
        let end = r.at + len;
        let _epoch = r.i32();
        let magic = r.i8().unwrap_or(0);
        let _crc = r.i32();
        let attrs = r.i16().unwrap_or(0);
        if magic != 2 {
            return Err(format!("a record batch of format {magic}"));
        }
        if attrs & 7 != 0 {
            return Err("a compressed record batch".into());
        }
        let control = attrs & 0x20 != 0;
        r.take(4 + 8 + 8 + 8 + 2 + 4);
        let n = r.i32().unwrap_or(0);
        for _ in 0..n {
            let parsed = (|| {
                let _len = r.varint()?;
                r.i8()?;
                r.varint()?;
                let delta = r.varint()?;
                let k = r.bytes_v()?.unwrap_or(&[]).to_vec();
                let v = r.bytes_v()?.unwrap_or(&[]).to_vec();
                for _ in 0..r.varint()? {
                    r.bytes_v()?;
                    r.bytes_v()?;
                }
                Some((base + delta, k, v))
            })();
            match parsed {
                Some(x) if !control => o.push(x),
                Some(_) => {}
                None => return Err("a malformed record".into()),
            }
        }
        r.at = end.max(start + 12);
    }
    Ok(o)
}

/// What a fetch at an offset found: the records and the partition's high watermark.
pub fn fetch(addr: &str, topic: &str, offset: i64) -> Net<(Vec<Rec>, i64)> {
    let m = match metadata(addr, topic) {
        Net::Answer(m) => m,
        Net::Fail(e) | Net::Unknown(e) => return Net::Unknown(e),
    };
    let Some(leader) = m.leader else {
        return Net::Unknown(format!(
            "{addr}: the topic {topic} has no leader (error {})",
            m.topic_error
        ));
    };
    let to = broker_addr(addr, &m, Some(leader));
    let mut b = Buf::default();
    b.i32(-1)
        .i32(200)
        .i32(0)
        .i32(1 << 20)
        .i8(0)
        .i32(1)
        .str(topic)
        .i32(1)
        .i32(0)
        .i64(offset)
        .i32(1 << 20);
    let a = match call(&to, 1, 4, &b.0) {
        Net::Answer(a) => a,
        Net::Fail(e) | Net::Unknown(e) => return Net::Unknown(e),
    };
    let mut r = Rd::new(&a);
    let parsed = (|| {
        r.i32()?;
        r.i32()?;
        r.str()?;
        r.i32()?;
        r.i32()?;
        let err = r.i16()?;
        let hw = r.i64()?;
        r.i64()?;
        let n = r.i32()?;
        for _ in 0..n.max(0) {
            r.i64()?;
            r.i64()?;
        }
        let len = r.i32()?;
        let recs = if len > 0 {
            r.take(len as usize)?.to_vec()
        } else {
            Vec::new()
        };
        Some((err, hw, recs))
    })();
    match parsed {
        // 1: the offset is out of range (the log is shorter, or starts later)
        Some((0, hw, recs)) | Some((1, hw, recs)) => match batches(&recs) {
            Ok(v) => Net::Answer((v, hw)),
            Err(e) => Net::Unknown(format!("{to}: {e}")),
        },
        Some((e, _, _)) => Net::Unknown(format!("{to}: Fetch error {e}")),
        None => Net::Unknown(format!("{to}: a malformed Fetch answer")),
    }
}
