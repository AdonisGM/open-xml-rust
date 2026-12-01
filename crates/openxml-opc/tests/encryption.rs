//! Encrypted packages: Office files from Apache POI and the Open XML SDK
//! (Standard and Agile encryption), malformed files, and packages this
//! crate encrypts.
#![cfg(feature = "crypto")]

use std::io::{Cursor, Read, Write};

use openxml_opc::crypto::{decrypt, encrypt};
use openxml_opc::{Error, Package, PartName, is_encrypted};

fn sample(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/encrypted")
        .join(format!("{name}.encrypted"));
    std::fs::read(path).unwrap()
}

/// File, password, main part, a string the package holds, encryption.
const OFFICE_FILES: &[(&str, &str, &str, &str)] = &[
    // Standard encryption, version 4.2 (Office 2010).
    (
        "protected_passtika.xlsx",
        "tika",
        "/xl/workbook.xml",
        "This is an Encrypted Excel spreadsheet.",
    ),
    // Standard encryption, version 3.2 (Office 2007), with the password
    // Excel uses for "read-only recommended" files.
    (
        "protect.xlsx",
        "VelvetSweatshop",
        "/xl/workbook.xml",
        "Microsoft Office",
    ),
    // Agile encryption with SHA-1.
    (
        "bug53475-password-is-pass.docx",
        "pass",
        "/word/document.xml",
        "The is a password protected document.",
    ),
    // Agile encryption with SHA-512 (Office 2013 and later).
    (
        "protected_sha512.xlsx",
        "this is a test",
        "/xl/workbook.xml",
        "some",
    ),
];

fn holds(pkg: &Package, text: &str) -> bool {
    pkg.parts()
        .any(|(_, p)| String::from_utf8_lossy(p.data()).contains(text))
}

#[test]
fn office_files_decrypt_with_their_password() {
    for &(file, password, main, text) in OFFICE_FILES {
        let bytes = sample(file);
        assert!(is_encrypted(&bytes), "{file}");
        let pkg = Package::from_encrypted_bytes(&bytes, password).unwrap();
        assert_eq!(pkg.main_part().unwrap().as_str(), main, "{file}");
        assert!(holds(&pkg, text), "{file}");
        // The decrypted ZIP is exactly the package (its declared size).
        let zip = decrypt(&bytes, password).unwrap();
        assert!(zip.starts_with(b"PK\x03\x04"), "{file}");
        assert!(Package::from_bytes(&zip).is_ok(), "{file}");
    }
}

#[test]
fn a_wrong_password_is_a_clean_error() {
    for &(file, password, _, _) in OFFICE_FILES {
        let bytes = sample(file);
        for wrong in ["", "wrong", &password.to_uppercase(), &format!("{password} ")] {
            match Package::from_encrypted_bytes(&bytes, wrong) {
                Err(Error::WrongPassword) => {}
                other => panic!("{file} with {wrong:?}: {:?}", other.map(|_| ())),
            }
        }
    }
    // An Open XML SDK file whose password its tests do not tell.
    let bytes = sample("document with password.docx");
    assert!(is_encrypted(&bytes));
    for guess in ["password", "VelvetSweatshop", ""] {
        assert!(matches!(
            Package::from_encrypted_bytes(&bytes, guess),
            Err(Error::WrongPassword)
        ));
    }
}

#[test]
fn opening_an_encrypted_file_as_a_package_says_it_is_encrypted() {
    for name in [
        "protected_passtika.xlsx",
        "bug53475-password-is-pass.docx",
        "document with password.docx",
    ] {
        let bytes = sample(name);
        let err = Package::from_bytes(&bytes).unwrap_err();
        assert!(matches!(err, Error::Encrypted), "{name}: {err}");
        assert!(err.to_string().contains("password"), "{err}");
        let dir = std::env::temp_dir().join(format!("openxml-enc-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("file.docx");
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(Package::open_path(&path), Err(Error::Encrypted)));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_compound_file_without_encryption_is_not_a_package() {
    let mut file = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    file.create_stream("/WordDocument")
        .unwrap()
        .write_all(&[0; 600])
        .unwrap();
    file.flush().unwrap();
    let bytes = file.into_inner().into_inner();
    assert!(!is_encrypted(&bytes));
    let err = Package::from_bytes(&bytes).unwrap_err();
    assert!(matches!(err, Error::CompoundFile), "{err}");
    assert!(err.to_string().contains("not an Open XML package"));
    // No EncryptionInfo stream to decrypt.
    let err = decrypt(&bytes, "x").unwrap_err();
    assert!(err.to_string().contains("EncryptionInfo"), "{err}");
}

#[test]
fn malformed_compound_files_are_errors() {
    // A fuzzing crash file of Apache POI, and a file whose allocation table
    // does not cover its streams.
    for name in ["crash-9bf3cd4b.xlsx", "extenxls_pwd123.xlsx"] {
        let bytes = sample(name);
        let err = decrypt(&bytes, "pwd123").unwrap_err();
        assert!(!matches!(err, Error::WrongPassword), "{name}: {err}");
    }
    // Truncated encrypted files never panic.
    let bytes = sample("protected_sha512.xlsx");
    for len in [0, 7, 8, 100, 512, 1024, 4096, bytes.len() / 2, bytes.len() - 1] {
        let _ = decrypt(&bytes[..len], "this is a test");
    }
}

fn package(size: usize) -> Package {
    let mut pkg = Package::new();
    // Pseudo-random bytes (xorshift), which do not compress: the ZIP size
    // follows the data size.
    let mut x = 0x2545_f491_4f6c_dd1du64;
    let data: Vec<u8> = (0..size)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect();
    pkg.add_part(
        PartName::new("/data.bin").unwrap(),
        "application/octet-stream",
        data,
    )
    .unwrap();
    pkg
}

#[test]
fn encrypted_packages_round_trip() {
    // One segment, several segments, and packages that end on a segment.
    for size in [0, 1, 15, 16, 4000, 4096, 9000, 70_000] {
        let pkg = package(size);
        let zip = pkg.to_bytes().unwrap();
        assert!(zip.len() >= size);
        let encrypted = pkg.to_encrypted_bytes("päss wörd ✓").unwrap();
        assert!(is_encrypted(&encrypted));
        assert!(matches!(Package::from_bytes(&encrypted), Err(Error::Encrypted)));
        assert_eq!(decrypt(&encrypted, "päss wörd ✓").unwrap(), zip, "{size}");
        assert!(matches!(
            decrypt(&encrypted, "pass word"),
            Err(Error::WrongPassword)
        ));
    }
    // Fresh keys and salts every time.
    let pkg = package(100);
    assert_ne!(
        pkg.to_encrypted_bytes("a").unwrap(),
        pkg.to_encrypted_bytes("a").unwrap()
    );
}

fn streams(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes)).unwrap();
    let names: Vec<String> = file
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().into_owned())
        .collect();
    names
        .into_iter()
        .map(|n| {
            let mut data = Vec::new();
            file.open_stream(&n).unwrap().read_to_end(&mut data).unwrap();
            (n, data)
        })
        .collect()
}

#[test]
fn encrypted_packages_are_laid_out_as_office_does() {
    let ours = streams(&encrypt(&package(10).to_bytes().unwrap(), "x").unwrap());
    let office = streams(&sample("bug53475-password-is-pass.docx"));
    let names = |s: &[(String, Vec<u8>)]| s.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert_eq!(names(&ours), names(&office));
    // The data space streams are Office's own.
    for ((name, a), (_, b)) in ours.iter().zip(&office) {
        if name.contains("DataSpaces") {
            assert_eq!(a, b, "{name}");
        }
    }
    let info = &ours.iter().find(|(n, _)| n == "/EncryptionInfo").unwrap().1;
    assert_eq!(&info[..8], &[4, 0, 4, 0, 0x40, 0, 0, 0]);
    let xml = String::from_utf8_lossy(&info[8..]);
    for needle in [
        r#"hashAlgorithm="SHA512""#,
        r#"keyBits="256""#,
        r#"spinCount="100000""#,
        "dataIntegrity",
    ] {
        assert!(xml.contains(needle), "{needle}: {xml}");
    }
}

fn replace_stream(bytes: &[u8], name: &str, data: &[u8]) -> Vec<u8> {
    let mut file = cfb::CompoundFile::open(Cursor::new(bytes.to_vec())).unwrap();
    let mut stream = file.create_stream(name).unwrap();
    stream.write_all(data).unwrap();
    drop(stream);
    file.flush().unwrap();
    file.into_inner().into_inner()
}

#[test]
fn tampering_is_detected() {
    let encrypted = encrypt(&package(5000).to_bytes().unwrap(), "x").unwrap();
    let all = streams(&encrypted);
    let package_stream = &all.iter().find(|(n, _)| n == "/EncryptedPackage").unwrap().1;

    // A changed byte of the encrypted package fails the integrity check.
    let mut changed = package_stream.clone();
    changed[100] ^= 1;
    let err = decrypt(&replace_stream(&encrypted, "/EncryptedPackage", &changed), "x").unwrap_err();
    assert!(err.to_string().contains("integrity"), "{err}");

    // A package shorter than its declared size.
    let mut short = package_stream.clone();
    assert!(short.len() > 4096 + 8);
    short.truncate(4096 + 8);
    assert!(decrypt(&replace_stream(&encrypted, "/EncryptedPackage", &short), "x").is_err());

    // Encryption information: truncated, an unknown version, unsupported
    // algorithms and parameters.
    let info = all
        .iter()
        .find(|(n, _)| n == "/EncryptionInfo")
        .unwrap()
        .1
        .clone();
    let xml = String::from_utf8(info[8..].to_vec()).unwrap();
    let with = |head: &[u8], xml: &str| {
        let mut b = head.to_vec();
        b.extend(xml.as_bytes());
        replace_stream(&encrypted, "/EncryptionInfo", &b)
    };
    let head = &info[..8];
    let cases: Vec<(Vec<u8>, &str)> = vec![
        (
            replace_stream(&encrypted, "/EncryptionInfo", &[4, 0]),
            "truncated",
        ),
        (with(&[9, 0, 9, 0, 0, 0, 0, 0], &xml), "version 9.9"),
        (with(head, &xml.replace("SHA512", "MD5")), "MD5"),
        (
            with(head, &xml.replacen(r#"keyBits="256""#, r#"keyBits="9999999""#, 1)),
            "key size",
        ),
        (
            with(
                head,
                &xml.replace(r#"spinCount="100000""#, r#"spinCount="4000000000""#),
            ),
            "spinCount",
        ),
        (
            with(head, &xml.replace("ChainingModeCBC", "ChainingModeCFB")),
            "CBC",
        ),
        (with(head, &xml.replace("<keyData", "<other")), "keyData"),
        (with(head, "<encryption"), "encrypted package"),
        (
            with(head, &xml.replace(r#"saltValue=""#, r#"saltValue="!!"#)),
            "base64",
        ),
    ];
    for (bytes, expected) in cases {
        let err = decrypt(&bytes, "x").unwrap_err();
        assert!(err.to_string().contains(expected), "{expected}: {err}");
    }
}

fn stream(bytes: &[u8], name: &str) -> Vec<u8> {
    streams(bytes).into_iter().find(|(n, _)| n == name).unwrap().1
}

#[test]
fn malformed_standard_encryption_is_reported() {
    let file = sample("protected_passtika.xlsx");
    let info = stream(&file, "/EncryptionInfo");
    let header_size = u32::from_le_bytes(info[8..12].try_into().unwrap()) as usize;
    let patched = |at: usize, value: u32| {
        let mut b = info.clone();
        b[at..at + 4].copy_from_slice(&value.to_le_bytes());
        replace_stream(&file, "/EncryptionInfo", &b)
    };
    let cases = [
        // RC4 (CryptoAPI) instead of AES.
        (patched(20, 0x6801), "only AES"),
        // A key size AES does not have.
        (patched(28, 40), "key size"),
        // A salt of 8 bytes.
        (patched(12 + header_size, 8), "salt size"),
        // A header longer than the stream.
        (patched(8, 100_000), "truncated encryption header"),
        (
            replace_stream(&file, "/EncryptionInfo", &info[..12 + header_size + 10]),
            "truncated",
        ),
    ];
    for (bytes, expected) in cases {
        let err = decrypt(&bytes, "tika").unwrap_err();
        assert!(err.to_string().contains(expected), "{expected}: {err}");
    }
    // An encrypted package without its size.
    let err = decrypt(&replace_stream(&file, "/EncryptedPackage", &[1, 2]), "tika").unwrap_err();
    assert!(err.to_string().contains("truncated encrypted package"), "{err}");
}

#[test]
fn malformed_agile_encryption_is_reported() {
    let file = encrypt(&package(5000).to_bytes().unwrap(), "x").unwrap();
    let info = stream(&file, "/EncryptionInfo");
    let xml = String::from_utf8(info[8..].to_vec()).unwrap();
    let attr = |name: &str| {
        let start = xml.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
        xml[start..start + xml[start..].find('"').unwrap()].to_owned()
    };
    let with = |xml: &str| {
        let mut b = info[..8].to_vec();
        b.extend(xml.as_bytes());
        replace_stream(&file, "/EncryptionInfo", &b)
    };
    // One AES block, base64-encoded: a valid size, the wrong content.
    let one_block = "AAAAAAAAAAAAAAAAAAAAAA==";
    let cases = [
        (with(&xml.replacen(&attr("saltValue"), "", 1)), "bad salt"),
        (
            with(&xml.replace(&attr("encryptedVerifierHashInput"), "AAAA")),
            "whole number of AES blocks",
        ),
        (
            with(&xml.replace(&attr("encryptedKeyValue"), one_block)),
            "too short",
        ),
        (
            with(&xml.replace(&attr("encryptedHmacKey"), one_block)),
            "truncated integrity values",
        ),
        (
            with(&xml.replace("<p:encryptedKey", "<p:other")),
            "no password key encryptor",
        ),
        (with(&xml.replace(" spinCount=", " spins=")), "bad spinCount"),
    ];
    for (bytes, expected) in cases {
        let err = decrypt(&bytes, "x").unwrap_err();
        assert!(err.to_string().contains(expected), "{expected}: {err}");
    }

    // Without an integrity element the package still decrypts; a short
    // package is then caught by its declared size.
    let start = xml.find("<dataIntegrity").unwrap();
    let end = start + xml[start..].find("/>").unwrap() + 2;
    let no_integrity = format!("{}{}", &xml[..start], &xml[end..]);
    let plain = package(5000).to_bytes().unwrap();
    assert_eq!(decrypt(&with(&no_integrity), "x").unwrap(), plain);
    let mut short = stream(&file, "/EncryptedPackage");
    short.truncate(4096 + 8);
    let bytes = replace_stream(&with(&no_integrity), "/EncryptedPackage", &short);
    let err = decrypt(&bytes, "x").unwrap_err();
    assert!(err.to_string().contains("shorter than its size"), "{err}");
}
