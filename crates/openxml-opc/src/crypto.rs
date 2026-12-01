//! Encrypted packages ([MS-OFFCRYPTO]): a package encrypted with a password
//! is stored in an OLE compound file next to the description of its
//! encryption.
//!
//! Reading supports ECMA-376 *Standard* encryption (AES, the default of
//! Office 2007 and 2010) and *Agile* encryption (AES with SHA-1, SHA-256,
//! SHA-384 or SHA-512, the default since Office 2013), including Agile's
//! integrity check. Writing uses Agile encryption with AES-256 and SHA-512,
//! as Office does today.
//!
//! ```
//! use openxml_opc::{Package, PartName};
//!
//! let mut pkg = Package::new();
//! pkg.add_part(PartName::new("/a.xml")?, "application/xml", b"<a/>".to_vec())?;
//! let encrypted = pkg.to_encrypted_bytes("secret")?;
//! assert!(openxml_opc::is_encrypted(&encrypted));
//! assert!(matches!(Package::from_bytes(&encrypted), Err(openxml_opc::Error::Encrypted)));
//! let back = Package::from_encrypted_bytes(&encrypted, "secret")?;
//! assert_eq!(back.part(&PartName::new("/a.xml")?).unwrap().data(), b"<a/>");
//! assert!(matches!(
//!     Package::from_encrypted_bytes(&encrypted, "wrong"),
//!     Err(openxml_opc::Error::WrongPassword)
//! ));
//! # Ok::<(), openxml_opc::Error>(())
//! ```

use std::io::{Cursor, Read, Write};

use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit, block_padding::NoPadding};
use hmac::Mac;
use openxml_xml::{Base64Binary, Ns, RawElement, XmlValue};
use sha1::Digest;

use crate::Error;
use crate::package::{OLE_MAGIC, Package};

type Result<T> = std::result::Result<T, Error>;

fn bad(message: impl Into<String>) -> Error {
    Error::Encryption(message.into())
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Hash {
    Sha1,
    Sha256,
    Sha384,
    Sha512,
}

impl Hash {
    fn parse(name: &str) -> Result<Hash> {
        Ok(match name {
            "SHA1" | "SHA-1" => Hash::Sha1,
            "SHA256" => Hash::Sha256,
            "SHA384" => Hash::Sha384,
            "SHA512" => Hash::Sha512,
            other => return Err(bad(format!("unsupported hash algorithm {other}"))),
        })
    }

    fn size(self) -> usize {
        match self {
            Hash::Sha1 => 20,
            Hash::Sha256 => 32,
            Hash::Sha384 => 48,
            Hash::Sha512 => 64,
        }
    }

    fn digest(self, parts: &[&[u8]]) -> Vec<u8> {
        fn run<D: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut d = D::new();
            for p in parts {
                d.update(p);
            }
            d.finalize().to_vec()
        }
        match self {
            Hash::Sha1 => run::<sha1::Sha1>(parts),
            Hash::Sha256 => run::<sha2::Sha256>(parts),
            Hash::Sha384 => run::<sha2::Sha384>(parts),
            Hash::Sha512 => run::<sha2::Sha512>(parts),
        }
    }

    fn hmac(self, key: &[u8], data: &[u8]) -> Vec<u8> {
        fn run<M: Mac + KeyInit>(key: &[u8], data: &[u8]) -> Vec<u8> {
            let mut m = <M as KeyInit>::new_from_slice(key).expect("HMAC takes keys of any length");
            m.update(data);
            m.finalize().into_bytes().to_vec()
        }
        match self {
            Hash::Sha1 => run::<hmac::Hmac<sha1::Sha1>>(key, data),
            Hash::Sha256 => run::<hmac::Hmac<sha2::Sha256>>(key, data),
            Hash::Sha384 => run::<hmac::Hmac<sha2::Sha384>>(key, data),
            Hash::Sha512 => run::<hmac::Hmac<sha2::Sha512>>(key, data),
        }
    }
}

fn utf16(password: &str) -> Vec<u8> {
    password.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// `bytes` truncated or padded with `pad` to `len`.
fn fit(mut bytes: Vec<u8>, len: usize, pad: u8) -> Vec<u8> {
    bytes.resize(len, pad);
    bytes
}

/// Checks that AES can run with `key` over `data` (the IV is always one
/// block: a salt or hash fitted to the block size).
fn check_aes(key: &[u8], data: &[u8]) -> Result<()> {
    if !matches!(key.len(), 16 | 24 | 32) {
        return Err(bad(format!("unsupported AES key size {}", key.len() * 8)));
    }
    if !data.len().is_multiple_of(16) {
        return Err(bad("encrypted data is not a whole number of AES blocks"));
    }
    Ok(())
}

const SIZES: &str = "key, IV and data sizes are checked";

/// AES-CBC without padding, after [`check_aes`].
fn cbc_raw(key: &[u8], iv: &[u8], data: &[u8], encrypt: bool) -> Vec<u8> {
    fn run<C>(key: &[u8], iv: &[u8], buf: &mut [u8], encrypt: bool)
    where
        C: aes::cipher::BlockCipher
            + aes::cipher::BlockEncrypt
            + aes::cipher::BlockDecrypt
            + KeyInit
            + aes::cipher::BlockSizeUser<BlockSize = aes::cipher::consts::U16>,
    {
        let len = buf.len();
        if encrypt {
            cbc::Encryptor::<C>::new_from_slices(key, iv)
                .expect(SIZES)
                .encrypt_padded_mut::<NoPadding>(buf, len)
                .expect(SIZES);
        } else {
            cbc::Decryptor::<C>::new_from_slices(key, iv)
                .expect(SIZES)
                .decrypt_padded_mut::<NoPadding>(buf)
                .expect(SIZES);
        }
    }
    let mut buf = data.to_vec();
    match key.len() {
        16 => run::<aes::Aes128>(key, iv, &mut buf, encrypt),
        24 => run::<aes::Aes192>(key, iv, &mut buf, encrypt),
        _ => run::<aes::Aes256>(key, iv, &mut buf, encrypt),
    }
    buf
}

/// AES-CBC decryption of data read from a file.
fn cbc_decrypt(key: &[u8], iv: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    check_aes(key, data)?;
    Ok(cbc_raw(key, iv, data, false))
}

/// AES-ECB decryption (Standard encryption) of data read from a file.
fn ecb_decrypt(key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    fn run<C>(key: &[u8], buf: &mut [u8])
    where
        C: aes::cipher::BlockCipher
            + aes::cipher::BlockDecrypt
            + KeyInit
            + aes::cipher::BlockSizeUser<BlockSize = aes::cipher::consts::U16>,
    {
        ecb::Decryptor::<C>::new_from_slice(key)
            .expect(SIZES)
            .decrypt_padded_mut::<NoPadding>(buf)
            .expect(SIZES);
    }
    check_aes(key, data)?;
    let mut buf = data.to_vec();
    match key.len() {
        16 => run::<aes::Aes128>(key, &mut buf),
        24 => run::<aes::Aes192>(key, &mut buf),
        _ => run::<aes::Aes256>(key, &mut buf),
    }
    Ok(buf)
}

fn u32_at(b: &[u8], at: usize) -> Result<u32> {
    b.get(at..at + 4)
        .map(|s| u32::from_le_bytes(s.try_into().expect("four bytes")))
        .ok_or_else(|| bad("truncated encryption information"))
}

// ----- Standard encryption (MS-OFFCRYPTO §2.3.4.5–2.3.4.9) -------------------------

fn standard_key(password: &str, salt: &[u8], key_bits: u32) -> Vec<u8> {
    let h = Hash::Sha1;
    let mut hash = h.digest(&[salt, &utf16(password)]);
    for i in 0u32..50_000 {
        hash = h.digest(&[&i.to_le_bytes(), &hash]);
    }
    let last = h.digest(&[&hash, &0u32.to_le_bytes()]);
    let derive = |fill: u8| {
        let mut buf = [fill; 64];
        for (b, x) in buf.iter_mut().zip(&last) {
            *b ^= x;
        }
        h.digest(&[&buf])
    };
    let mut x = derive(0x36);
    x.extend(derive(0x5c));
    x.truncate((key_bits / 8) as usize);
    x
}

fn decrypt_standard(info: &[u8], package: &[u8], password: &str) -> Result<Vec<u8>> {
    let header_size = u32_at(info, 8)? as usize;
    let header = info
        .get(12..12usize.saturating_add(header_size))
        .ok_or_else(|| bad("truncated encryption header"))?;
    let alg_id = u32_at(header, 8)?;
    let key_bits = u32_at(header, 16)?;
    if !matches!(alg_id, 0x660E..=0x6610) {
        return Err(bad(format!(
            "unsupported Standard encryption algorithm {alg_id:#x} (only AES)"
        )));
    }
    let verifier = &info[12 + header_size..];
    let salt_size = u32_at(verifier, 0)? as usize;
    if salt_size != 16 {
        return Err(bad("bad salt size"));
    }
    let salt = verifier
        .get(4..4 + salt_size)
        .ok_or_else(|| bad("truncated salt"))?;
    let encrypted_verifier = verifier
        .get(4 + salt_size..20 + salt_size)
        .ok_or_else(|| bad("truncated verifier"))?;
    let encrypted_hash = verifier
        .get(24 + salt_size..56 + salt_size)
        .ok_or_else(|| bad("truncated verifier hash"))?;
    let key = standard_key(password, salt, key_bits);
    let plain_verifier = ecb_decrypt(&key, encrypted_verifier)?;
    let plain_hash = ecb_decrypt(&key, encrypted_hash)?;
    if Hash::Sha1.digest(&[&plain_verifier]) != plain_hash[..20] {
        return Err(Error::WrongPassword);
    }
    let size = package
        .get(..8)
        .map(|s| u64::from_le_bytes(s.try_into().expect("eight bytes")))
        .ok_or_else(|| bad("truncated encrypted package"))?;
    let body = &package[8..];
    let whole = body.len() - body.len() % 16;
    let mut plain = ecb_decrypt(&key, &body[..whole])?;
    plain.truncate(size as usize);
    Ok(plain)
}

// ----- Agile encryption (MS-OFFCRYPTO §2.3.4.10–2.3.4.15) ----------------------------

const BLOCK_VERIFIER_INPUT: [u8; 8] = [0xfe, 0xa7, 0xd2, 0x76, 0x3b, 0x4b, 0x9e, 0x79];
const BLOCK_VERIFIER_VALUE: [u8; 8] = [0xd7, 0xaa, 0x0f, 0x6d, 0x30, 0x61, 0x34, 0x4e];
const BLOCK_KEY_VALUE: [u8; 8] = [0x14, 0x6e, 0x0b, 0xe7, 0xab, 0xac, 0xd0, 0xd6];
const BLOCK_HMAC_KEY: [u8; 8] = [0x5f, 0xb2, 0xad, 0x01, 0x0c, 0xb9, 0xe1, 0xf6];
const BLOCK_HMAC_VALUE: [u8; 8] = [0xa0, 0x67, 0x7f, 0x02, 0xb2, 0x2c, 0x84, 0x33];
const SEGMENT: usize = 4096;
const ENCRYPTION_NS: &str = "http://schemas.microsoft.com/office/2006/encryption";
const PASSWORD_NS: &str = "http://schemas.microsoft.com/office/2006/keyEncryptor/password";

struct Params {
    hash: Hash,
    key_bits: usize,
    block_size: usize,
    salt: Vec<u8>,
}

fn params(e: &RawElement) -> Result<Params> {
    let attr = |name: &str| {
        e.attr(Ns::NONE, name)
            .ok_or_else(|| bad(format!("missing {name}")))
    };
    if attr("cipherAlgorithm")? != "AES" || attr("cipherChaining")? != "ChainingModeCBC" {
        return Err(bad("only AES in CBC mode is supported"));
    }
    let number =
        |name: &str| -> Result<usize> { attr(name)?.parse().map_err(|_| bad(format!("bad {name}"))) };
    let p = Params {
        hash: Hash::parse(attr("hashAlgorithm")?)?,
        key_bits: number("keyBits")?,
        block_size: number("blockSize")?,
        salt: base64(attr("saltValue")?)?,
    };
    if !matches!(p.key_bits, 128 | 192 | 256) || p.block_size != 16 {
        return Err(bad(format!(
            "unsupported AES key size {} or block size {}",
            p.key_bits, p.block_size
        )));
    }
    if p.salt.is_empty() || p.salt.len() > 64 {
        return Err(bad("bad salt"));
    }
    Ok(p)
}

fn base64(s: &str) -> Result<Vec<u8>> {
    Base64Binary::parse_xml(s)
        .map(|b| b.0)
        .ok_or_else(|| bad("bad base64 value"))
}

/// The password hash after `spin` iterations, from which each key derives.
fn spun_hash(password: &str, p: &Params, spin: u32) -> Vec<u8> {
    let mut hash = p.hash.digest(&[&p.salt, &utf16(password)]);
    for i in 0..spin {
        hash = p.hash.digest(&[&i.to_le_bytes(), &hash]);
    }
    hash
}

fn agile_key(spun: &[u8], p: &Params, block: &[u8]) -> Vec<u8> {
    fit(p.hash.digest(&[spun, block]), p.key_bits / 8, 0x36)
}

fn segment_iv(p: &Params, index: u32) -> Vec<u8> {
    fit(
        p.hash.digest(&[&p.salt, &index.to_le_bytes()]),
        p.block_size,
        0x36,
    )
}

fn decrypt_agile(info: &[u8], package: &[u8], password: &str) -> Result<Vec<u8>> {
    let xml = std::str::from_utf8(info.get(8..).unwrap_or_default())
        .map_err(|_| bad("encryption information is not UTF-8"))?;
    let root = RawElement::parse(xml.trim_start_matches('\u{feff}')).map_err(|e| bad(e.to_string()))?;
    let key_data = root
        .elements()
        .find(|e| e.name.local.as_ref() == "keyData")
        .ok_or_else(|| bad("no keyData"))?;
    let data = params(key_data)?;
    let encryptor = root
        .descendants()
        .into_iter()
        .find(|e| e.name.local.as_ref() == "encryptedKey" && e.name.uri() == PASSWORD_NS)
        .ok_or_else(|| bad("no password key encryptor"))?;
    let pw = params(encryptor)?;
    // [MS-OFFCRYPTO] §2.3.4.10: at most 10 000 000.
    let spin: u32 = encryptor
        .attr(Ns::NONE, "spinCount")
        .and_then(|s| s.parse().ok())
        .filter(|&n| n <= 10_000_000)
        .ok_or_else(|| bad("bad spinCount"))?;
    let get = |name: &str| {
        base64(
            encryptor
                .attr(Ns::NONE, name)
                .ok_or_else(|| bad(format!("missing {name}")))?,
        )
    };
    let iv = fit(pw.salt.clone(), pw.block_size, 0x36);
    let spun = spun_hash(password, &pw, spin);
    let input = cbc_decrypt(
        &agile_key(&spun, &pw, &BLOCK_VERIFIER_INPUT),
        &iv,
        &get("encryptedVerifierHashInput")?,
    )?;
    let expected = cbc_decrypt(
        &agile_key(&spun, &pw, &BLOCK_VERIFIER_VALUE),
        &iv,
        &get("encryptedVerifierHashValue")?,
    )?;
    let salt_size = pw.salt.len().min(input.len());
    if pw.hash.digest(&[&input[..salt_size]]) != expected[..pw.hash.size().min(expected.len())] {
        return Err(Error::WrongPassword);
    }
    let mut secret = cbc_decrypt(
        &agile_key(&spun, &pw, &BLOCK_KEY_VALUE),
        &iv,
        &get("encryptedKeyValue")?,
    )?;
    if secret.len() < data.key_bits / 8 {
        return Err(bad("the encrypted key is too short"));
    }
    secret.truncate(data.key_bits / 8);

    // Integrity: an HMAC of the whole encrypted stream.
    if let Some(integrity) = root.elements().find(|e| e.name.local.as_ref() == "dataIntegrity") {
        let get = |name: &str| {
            base64(
                integrity
                    .attr(Ns::NONE, name)
                    .ok_or_else(|| bad(format!("missing {name}")))?,
            )
        };
        let iv1 = fit(
            data.hash.digest(&[&data.salt, &BLOCK_HMAC_KEY]),
            data.block_size,
            0x36,
        );
        let hmac_key = cbc_decrypt(&secret, &iv1, &get("encryptedHmacKey")?)?;
        let iv2 = fit(
            data.hash.digest(&[&data.salt, &BLOCK_HMAC_VALUE]),
            data.block_size,
            0x36,
        );
        let hmac_value = cbc_decrypt(&secret, &iv2, &get("encryptedHmacValue")?)?;
        let size = data.hash.size();
        if hmac_key.len() < size || hmac_value.len() < size {
            return Err(bad("truncated integrity values"));
        }
        if data.hash.hmac(&hmac_key[..size], package) != hmac_value[..size] {
            return Err(bad("the encrypted package fails its integrity check"));
        }
    }

    let size = package
        .get(..8)
        .map(|s| u64::from_le_bytes(s.try_into().expect("eight bytes")))
        .ok_or_else(|| bad("truncated encrypted package"))? as usize;
    let mut out = Vec::with_capacity(size.min(package.len()));
    for (i, chunk) in package[8..].chunks(SEGMENT).enumerate() {
        // The key size is checked and the block size is 16.
        let whole = chunk.len() - chunk.len() % 16;
        out.extend(cbc_raw(
            &secret,
            &segment_iv(&data, i as u32),
            &chunk[..whole],
            false,
        ));
        if out.len() >= size {
            break;
        }
    }
    if out.len() < size {
        return Err(bad("the encrypted package is shorter than its size"));
    }
    out.truncate(size);
    Ok(out)
}

/// Decrypts an encrypted package: the bytes of the ZIP package inside.
pub fn decrypt(bytes: &[u8], password: &str) -> Result<Vec<u8>> {
    if !bytes.starts_with(&OLE_MAGIC) {
        return Err(bad("not an OLE compound file"));
    }
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).map_err(|e| bad(e.to_string()))?;
    let mut read = |name: &str| -> Result<Vec<u8>> {
        let mut out = Vec::new();
        file.open_stream(name)
            .map_err(|_| bad(format!("no {name} stream")))?
            .read_to_end(&mut out)
            .map_err(Error::Io)?;
        Ok(out)
    };
    let info = read("/EncryptionInfo")?;
    let package = read("/EncryptedPackage")?;
    if info.len() < 8 {
        return Err(bad("truncated encryption information"));
    }
    let version = (
        u16::from_le_bytes([info[0], info[1]]),
        u16::from_le_bytes([info[2], info[3]]),
    );
    match version {
        (4, 4) => decrypt_agile(&info, &package, password),
        (2..=4, 2) => decrypt_standard(&info, &package, password),
        (v, w) => Err(bad(format!("unsupported encryption version {v}.{w}"))),
    }
}

/// The `\x06DataSpaces` streams Office writes next to an encrypted
/// package ([MS-OFFCRYPTO] §2.1, as in Office's own files).
const DATA_SPACES: &[(&str, &str)] = &[
    (
        "/\u{6}DataSpaces/Version",
        "3c0000004d006900630072006f0073006f00660074002e0043006f006e007400610069006e00650072002e004400610074006100530070006100630065007300010000000100000001000000",
    ),
    (
        "/\u{6}DataSpaces/DataSpaceMap",
        "08000000010000006800000001000000000000002000000045006e0063007200790070007400650064005000610063006b00610067006500320000005300740072006f006e00670045006e006300720079007000740069006f006e004400610074006100530070006100630065000000",
    ),
    (
        "/\u{6}DataSpaces/DataSpaceInfo/StrongEncryptionDataSpace",
        "0800000001000000320000005300740072006f006e00670045006e006300720079007000740069006f006e005400720061006e00730066006f0072006d000000",
    ),
    (
        "/\u{6}DataSpaces/TransformInfo/StrongEncryptionTransform/\u{6}Primary",
        "58000000010000004c0000007b00460046003900410033004600300033002d0035003600450046002d0034003600310033002d0042004400440035002d003500410034003100430031004400300037003200340036007d004e0000004d006900630072006f0073006f00660074002e0043006f006e007400610069006e00650072002e0045006e006300720079007000740069006f006e005400720061006e00730066006f0072006d00000001000000010000000100000000000000000000000000000004000000",
    ),
];

fn hex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).expect("valid hex"))
        .collect()
}

fn random(len: usize) -> Result<Vec<u8>> {
    let mut out = vec![0u8; len];
    getrandom::fill(&mut out).map_err(|e| bad(format!("no random numbers: {e}")))?;
    Ok(out)
}

fn b64(bytes: &[u8]) -> String {
    let mut s = String::new();
    Base64Binary(bytes.to_vec()).write_xml(&mut s);
    s
}

/// Pads to whole blocks with zeros.
fn blocks(mut b: Vec<u8>, block: usize) -> Vec<u8> {
    let rem = b.len() % block;
    if rem != 0 {
        b.resize(b.len() + block - rem, 0);
    }
    b
}

/// Encrypts a ZIP package with a password (Agile, AES-256, SHA-512,
/// 100 000 spins) into an OLE compound file.
pub fn encrypt(zip: &[u8], password: &str) -> Result<Vec<u8>> {
    let hash = Hash::Sha512;
    let data = Params {
        hash,
        key_bits: 256,
        block_size: 16,
        salt: random(16)?,
    };
    let pw = Params {
        hash,
        key_bits: 256,
        block_size: 16,
        salt: random(16)?,
    };
    let spin = 100_000u32;
    let secret = random(32)?;
    let input = random(16)?;
    let iv = pw.salt.clone();
    let spun = spun_hash(password, &pw, spin);
    // 256-bit keys, 16-byte IVs and whole blocks throughout.
    let enc_input = cbc_raw(&agile_key(&spun, &pw, &BLOCK_VERIFIER_INPUT), &iv, &input, true);
    let enc_value = cbc_raw(
        &agile_key(&spun, &pw, &BLOCK_VERIFIER_VALUE),
        &iv,
        &blocks(hash.digest(&[&input]), 16),
        true,
    );
    let enc_key = cbc_raw(&agile_key(&spun, &pw, &BLOCK_KEY_VALUE), &iv, &secret, true);

    // The package, in 4096-byte segments.
    let mut package = (zip.len() as u64).to_le_bytes().to_vec();
    for (i, chunk) in zip.chunks(SEGMENT).enumerate() {
        let padded = blocks(chunk.to_vec(), 16);
        package.extend(cbc_raw(&secret, &segment_iv(&data, i as u32), &padded, true));
    }
    let hmac_key = random(hash.size())?;
    let hmac_value = hash.hmac(&hmac_key, &package);
    let iv1 = fit(hash.digest(&[&data.salt, &BLOCK_HMAC_KEY]), 16, 0x36);
    let iv2 = fit(hash.digest(&[&data.salt, &BLOCK_HMAC_VALUE]), 16, 0x36);
    let enc_hmac_key = cbc_raw(&secret, &iv1, &blocks(hmac_key, 16), true);
    let enc_hmac_value = cbc_raw(&secret, &iv2, &blocks(hmac_value, 16), true);

    let algo = |salt: &[u8]| {
        format!(
            r#"saltSize="16" blockSize="16" keyBits="256" hashSize="{}" cipherAlgorithm="AES" cipherChaining="ChainingModeCBC" hashAlgorithm="{}" saltValue="{}""#,
            hash.size(),
            "SHA512",
            b64(salt)
        )
    };
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<encryption xmlns=\"{ENCRYPTION_NS}\" xmlns:p=\"{PASSWORD_NS}\"><keyData {}/><dataIntegrity encryptedHmacKey=\"{}\" encryptedHmacValue=\"{}\"/><keyEncryptors><keyEncryptor uri=\"{PASSWORD_NS}\"><p:encryptedKey spinCount=\"{spin}\" {} encryptedVerifierHashInput=\"{}\" encryptedVerifierHashValue=\"{}\" encryptedKeyValue=\"{}\"/></keyEncryptor></keyEncryptors></encryption>",
        algo(&data.salt),
        b64(&enc_hmac_key),
        b64(&enc_hmac_value),
        algo(&pw.salt),
        b64(&enc_input),
        b64(&enc_value),
        b64(&enc_key),
    );
    let mut info = vec![4, 0, 4, 0, 0x40, 0, 0, 0];
    info.extend(xml.as_bytes());

    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).map_err(Error::Io)?;
    for storage in [
        "/\u{6}DataSpaces",
        "/\u{6}DataSpaces/DataSpaceInfo",
        "/\u{6}DataSpaces/TransformInfo",
        "/\u{6}DataSpaces/TransformInfo/StrongEncryptionTransform",
    ] {
        file.create_storage(storage).map_err(Error::Io)?;
    }
    let mut write = |name: &str, bytes: &[u8]| -> Result<()> {
        file.create_stream(name)
            .map_err(Error::Io)?
            .write_all(bytes)
            .map_err(Error::Io)
    };
    for (name, content) in DATA_SPACES {
        write(name, &hex(content))?;
    }
    write("/EncryptionInfo", &info)?;
    write("/EncryptedPackage", &package)?;
    file.flush().map_err(Error::Io)?;
    Ok(file.into_inner().into_inner())
}

impl Package {
    /// Opens an encrypted package with its password.
    pub fn from_encrypted_bytes(bytes: &[u8], password: &str) -> Result<Package> {
        Package::from_bytes(&decrypt(bytes, password)?)
    }

    /// The package encrypted with `password` (see [`encrypt`]).
    pub fn to_encrypted_bytes(&self, password: &str) -> Result<Vec<u8>> {
        encrypt(&self.to_bytes()?, password)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn hashes_and_hmacs_match_known_vectors() {
        // FIPS 180-4 "abc", RFC 2202 test case 2 and RFC 4231 test case 2.
        let abc = [
            (
                Hash::Sha1,
                "a9993e364706816aba3e25717850c26c9cd0d89d",
                "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79",
            ),
            (
                Hash::Sha256,
                "ba7816bf8f01cfea414140de5dae2223",
                "5bdcc146bf60754e6a042426089575c7",
            ),
            (
                Hash::Sha384,
                "cb00753f45a35e8bb5a03d699ac65007",
                "af45d2e376484031617f78d2b58a6b1b",
            ),
            (
                Hash::Sha512,
                "ddaf35a193617abacc417349ae204131",
                "164b7a7bfcf819e2e395fbe73b56e0a3",
            ),
        ];
        for (hash, digest, hmac) in abc {
            let d = hash.digest(&[b"a", b"bc"]);
            assert_eq!(d.len(), hash.size());
            assert!(hex(&d).starts_with(digest), "{hash:?}");
            let m = hash.hmac(b"Jefe", b"what do ya want for nothing?");
            assert!(hex(&m).starts_with(hmac), "{hash:?}");
            assert_eq!(Hash::parse(&format!("{hash:?}").to_uppercase()).unwrap(), hash);
        }
        assert_eq!(Hash::parse("SHA-1").unwrap(), Hash::Sha1);
        assert!(Hash::parse("MD5").is_err());
    }

    #[test]
    fn aes_matches_fips_197_and_round_trips() {
        // FIPS-197 appendix C: one block, keys of 128, 192 and 256 bits.
        let plain: Vec<u8> = (0..16u8).map(|i| i * 0x11).collect();
        let vectors = [
            (16, "69c4e0d86a7b0430d8cdb78070b4c55a"),
            (24, "dda97ca4864cdfe06eaf70a0ec0d7191"),
            (32, "8ea2b7ca516745bfeafc49904b496089"),
        ];
        for (len, cipher) in vectors {
            let key: Vec<u8> = (0..len as u8).collect();
            // CBC with a zero IV is ECB for one block.
            let enc = cbc_raw(&key, &[0; 16], &plain, true);
            assert_eq!(hex(&enc), cipher);
            assert_eq!(ecb_decrypt(&key, &enc).unwrap(), plain);
            assert_eq!(cbc_decrypt(&key, &[0; 16], &enc).unwrap(), plain);
            // Several blocks chain.
            let long = [plain.clone(), plain.clone()].concat();
            let enc = cbc_raw(&key, &[7; 16], &long, true);
            assert_ne!(enc[..16], enc[16..]);
            assert_eq!(cbc_decrypt(&key, &[7; 16], &enc).unwrap(), long);
        }
        assert!(ecb_decrypt(&[0; 16], &[0; 15]).is_err());
        assert!(cbc_decrypt(&[0; 10], &[0; 16], &[0; 16]).is_err());
        assert!(ecb_decrypt(&[0; 5], &[0; 16]).is_err());
    }

    #[test]
    fn non_packages_are_told_apart() {
        assert!(!crate::is_encrypted(b"PK\x03\x04"));
        assert!(!crate::is_encrypted(&OLE_MAGIC));
        assert!(decrypt(b"PK\x03\x04", "x").is_err());
        assert!(decrypt(&OLE_MAGIC, "x").is_err());
    }
}
