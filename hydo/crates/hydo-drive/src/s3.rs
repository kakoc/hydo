//! An S3-compatible store over HTTP with AWS signature version 4 (path-style addresses, no
//! TLS). A PUT carries `x-amz-content-sha256`, the SHA-256 of its body, which the store checks
//! before it answers, so an acknowledged object was stored whole; the read-back compares the
//! bytes of a GET with the item's own.

use crate::bits::{hex, hmac_sha256, sha256, utc};
use crate::net::{self, Answer, Net};

/// The date of a signature: the guest's clock, which hydo makes deterministic.
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The headers of a signed request: (`x-amz-date`, `x-amz-content-sha256`, `Authorization`).
pub fn sign(
    host: &str,
    method: &str,
    path: &str,
    body: &[u8],
    keys: &(String, String),
    region: &str,
    secs: u64,
) -> Vec<(String, String)> {
    let (y, mo, d, h, mi, s) = utc(secs);
    let date = format!("{y:04}{mo:02}{d:02}");
    let stamp = format!("{date}T{h:02}{mi:02}{s:02}Z");
    let hash = hex(&sha256(body));
    let (p, q) = path.split_once('?').unwrap_or((path, ""));
    let mut qs: Vec<String> = q
        .split('&')
        .filter(|x| !x.is_empty())
        .map(|x| {
            if x.contains('=') {
                x.to_string()
            } else {
                format!("{x}=")
            }
        })
        .collect();
    qs.sort();
    let canonical = format!(
        "{method}\n{p}\n{}\nhost:{host}\nx-amz-content-sha256:{hash}\nx-amz-date:{stamp}\n\nhost;x-amz-content-sha256;x-amz-date\n{hash}",
        qs.join("&")
    );
    let scope = format!("{date}/{region}/s3/aws4_request");
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}",
        hex(&sha256(canonical.as_bytes()))
    );
    let mut k = hmac_sha256(format!("AWS4{}", keys.1).as_bytes(), date.as_bytes());
    k = hmac_sha256(&k, region.as_bytes());
    k = hmac_sha256(&k, b"s3");
    k = hmac_sha256(&k, b"aws4_request");
    let sig = hex(&hmac_sha256(&k, to_sign.as_bytes()));
    vec![
        ("x-amz-date".into(), stamp),
        ("x-amz-content-sha256".into(), hash),
        (
            "Authorization".into(),
            format!(
                "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature={sig}",
                keys.0
            ),
        ),
    ]
}

/// One signed request.
pub fn request(
    addr: &str,
    method: &str,
    path: &str,
    body: &[u8],
    keys: &(String, String),
    region: &str,
) -> Net<Answer> {
    let mut h = sign(addr, method, path, body, keys, region, now());
    if !body.is_empty() || method == "PUT" {
        h.push(("Content-Type".into(), "application/octet-stream".into()));
    }
    net::http_bytes(addr, method, path, &h, body)
}

/// The object path of an item.
pub fn key_path(bucket: &str, item: &str) -> String {
    format!("/{bucket}/hydo/{item}.txt")
}
