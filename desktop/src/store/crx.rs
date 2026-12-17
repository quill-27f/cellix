//! CRX3 signs the original encoded SignedData and the complete ZIP.
//! See Chromium components/crx_file/{crx3.proto,crx_verifier.cc}.
use rustls_pki_types::SubjectPublicKeyInfoDer;
use sha2::{Digest, Sha256};
use webpki::{RawPublicKeyEntity, ring};

const INVALID: &str = "The extension package is damaged or incomplete.";
const UNTRUSTED: &str = "The Chrome Web Store signatures could not be verified.";
const WRONG_ID: &str = "The extension does not match the requested Web Store item.";
// Chromium's production Web Store publisher SPKI digest. No test key.
const STORE: [u8; 32] = [
    0x61, 0xf7, 0xf2, 0xa6, 0xbf, 0xcf, 0x74, 0xcd, 0x0b, 0xc1, 0xfe, 0x24, 0x97, 0xcc, 0x9b, 0x04,
    0x25, 0x4c, 0x65, 0x8f, 0x79, 0xf2, 0x14, 0x53, 0x92, 0x86, 0x7e, 0xa8, 0x36, 0x63, 0x67, 0xcf,
];

type Result<T> = std::result::Result<T, &'static str>;

// The CRX3 messages use only length-delimited fields. Bound field count
// as well as length and reject duplicate singular fields.
struct Fields<'a>(Vec<(u32, &'a [u8])>);

impl<'a> Fields<'a> {
    fn parse(mut bytes: &'a [u8]) -> Result<Self> {
        fn varint(bytes: &mut &[u8]) -> Result<u32> {
            let mut n = 0;
            for shift in (0..32).step_by(7) {
                let (&b, rest) = bytes.split_first().ok_or(INVALID)?;
                *bytes = rest;
                if shift == 28 && b > 15 {
                    return Err(INVALID);
                }
                n |= u32::from(b & 127) << shift;
                if b < 128 {
                    return Ok(n);
                }
            }
            Err(INVALID)
        }
        let mut fields = Vec::new();
        while !bytes.is_empty() {
            let tag = varint(&mut bytes)?;
            if tag & 7 != 2 || tag < 8 || fields.len() >= 32 {
                return Err(INVALID);
            }
            let len = varint(&mut bytes)? as usize;
            let (field, rest) = bytes.split_at_checked(len).ok_or(INVALID)?;
            fields.push((tag >> 3, field));
            bytes = rest;
        }
        Ok(Self(fields))
    }

    fn one(&self, n: u32) -> Result<&'a [u8]> {
        let mut found = self.0.iter().filter(|(k, _)| *k == n);
        let (_, v) = found.next().ok_or(INVALID)?;
        if found.next().is_some() {
            return Err(INVALID);
        }
        Ok(v)
    }
}

fn id(bytes: &[u8]) -> String {
    bytes
        .iter()
        .flat_map(|b| [char::from(b'a' + (b >> 4)), char::from(b'a' + (b & 15))])
        .collect()
}

pub(super) struct Verified<'a> {
    pub key: &'a [u8],
    pub archive: &'a [u8],
}

pub(super) fn verify<'a>(requested: &str, bytes: &'a [u8]) -> Result<Verified<'a>> {
    verify_with(requested, bytes, &STORE)
}

fn verify_with<'a>(requested: &str, bytes: &'a [u8], publisher: &[u8; 32]) -> Result<Verified<'a>> {
    let rest = bytes.strip_prefix(b"Cr24\x03\0\0\0").ok_or(INVALID)?;
    let (size, rest) = rest.split_first_chunk::<4>().ok_or(INVALID)?;
    let size = u32::from_le_bytes(*size) as usize;
    if size > 4 * 1024 * 1024 {
        return Err(INVALID);
    }
    let (header, archive) = rest.split_at_checked(size).ok_or(INVALID)?;
    let fields = Fields::parse(header)?;
    let signed = fields.one(10000)?;
    let claimed = Fields::parse(signed)?.one(1)?;
    if claimed.len() != 16 || id(claimed) != requested {
        return Err(WRONG_ID);
    }
    let message = [
        b"CRX3 SignedData\0".as_slice(),
        &(signed.len() as u32).to_le_bytes(),
        signed,
        archive,
    ]
    .concat();
    let mut store = false;
    let mut developer = None;
    for (field, proof) in fields.0 {
        let algorithm = match field {
            2 => ring::RSA_PKCS1_2048_8192_SHA256,
            3 => ring::ECDSA_P256_SHA256,
            _ => continue,
        };
        let proof = Fields::parse(proof)?;
        let key = proof.one(1)?;
        let sig = proof.one(2)?;
        let der = SubjectPublicKeyInfoDer::from(key);
        RawPublicKeyEntity::try_from(&der)
            .and_then(|spki| spki.verify_signature(algorithm, &message, sig))
            .map_err(|_| UNTRUSTED)?;
        let hash = Sha256::digest(key);
        if &hash[..] == publisher {
            store = true;
        } else if &hash[..16] == claimed {
            developer = Some(key);
        }
    }
    if !store {
        return Err(UNTRUSTED);
    }
    Ok(Verified {
        key: developer.ok_or(UNTRUSTED)?,
        archive,
    })
}

#[test]
fn web_store_requires_both_signers_the_item_id_and_an_unchanged_zip() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    // An offline fixture with two disposable P-256 keys and a one-file ZIP.
    // Its publisher is never trusted by the production path.
    let mut bytes = STANDARD
        .decode(include_str!("test.crx.base64").trim())
        .unwrap();
    let publisher: [u8; 32] = STANDARD
        .decode("JzmzImWeyOgboMrxw57a4uNHulypybrN2mRFko43QZk=")
        .unwrap()
        .try_into()
        .unwrap();
    let id = "mhmeblndggohhalpclcloggefgebpmgg";
    assert!(verify(id, &bytes).is_err());
    let verified = verify_with(id, &bytes, &publisher).unwrap();
    assert!(verified.archive.starts_with(b"PK"));
    assert_eq!(verified.key.len(), 91);
    assert!(verify_with("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", &bytes, &publisher).is_err());
    for end in 0..bytes.len() {
        assert!(verify_with(id, &bytes[..end], &publisher).is_err());
    }
    for i in [0, 5, 11, 45, 158, 260, 329, bytes.len() - 1] {
        bytes[i] ^= 1;
        assert!(verify_with(id, &bytes, &publisher).is_err());
        bytes[i] ^= 1;
    }
}
