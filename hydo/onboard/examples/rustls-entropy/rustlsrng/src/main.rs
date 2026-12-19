//! A program that uses rustls' default crypto provider (aws-lc-rs, without its fips feature) the
//! way a service that signs a JSON Web Token does: it draws random bytes from the provider,
//! makes an ECDSA P-256 key, and signs one message. Recent AWS-LC seeds its random generator
//! from CPU jitter at the first use, also outside FIPS mode, and aborts (status 134) when the
//! jitter source's start-up tests fail. In a guest whose clock moves by the same step at each
//! read they fail; with `guest.clock_jitter: true` they pass.
//!
//! `rustlsrng --serve FILE` does the same, writes the line to FILE, and runs on as a service.

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::signature::{EcdsaKeyPair, KeyPair, ECDSA_P256_SHA256_FIXED_SIGNING};

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn main() {
    let provider = rustls::crypto::aws_lc_rs::default_provider();
    let mut buf = [0u8; 16];
    provider
        .secure_random
        .fill(&mut buf)
        .expect("rustls' provider draws random bytes");
    let rng = SystemRandom::new();
    let pkcs8 = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng)
        .expect("an ECDSA P-256 key");
    let key = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, pkcs8.as_ref())
        .expect("the key reads back");
    let sig = key
        .sign(&rng, b"eyJhbGciOiJFUzI1NiJ9.eyJzdWIiOiJoeWRvIn0")
        .expect("a signature");
    let line = format!(
        "rustlsrng: OK random={} public_key={}.. signature_bytes={}",
        hex(&buf),
        hex(&key.public_key().as_ref()[..8]),
        sig.as_ref().len()
    );
    println!("{line}");
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "--serve" {
        std::fs::write(&args[2], format!("{line}\n")).expect("the ready file");
        loop {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
}
