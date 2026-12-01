//! Identifiers Office expects to be unique: GUIDs (threaded comments,
//! persons, revision ids) and random bytes.

use std::hash::{BuildHasher, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};

/// Random bytes from the standard library's randomly seeded hasher, mixed
/// with the time and a process-wide counter (not for cryptography).
pub fn random_bytes<const N: usize>() -> [u8; N] {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut out = [0u8; N];
    for (i, chunk) in out.chunks_mut(8).enumerate() {
        let mut h = std::collections::hash_map::RandomState::new().build_hasher();
        h.write_u128(nanos);
        h.write_u64(count);
        h.write_usize(i);
        let bytes = h.finish().to_le_bytes();
        chunk.copy_from_slice(&bytes[..chunk.len()]);
    }
    out
}

/// A new random (version 4) GUID in the braced upper-case form Office
/// writes, e.g. `{9FE0EFFC-F649-4D41-B909-522703F4B7ED}`.
///
/// ```
/// let id = openxml_core::id::new_guid();
/// assert_eq!(id.len(), 38);
/// assert!(id.starts_with('{') && id.ends_with('}'));
/// assert_ne!(id, openxml_core::id::new_guid());
/// ```
pub fn new_guid() -> String {
    let mut b: [u8; 16] = random_bytes();
    b[6] = (b[6] & 0x0F) | 0x40; // version 4
    b[8] = (b[8] & 0x3F) | 0x80; // RFC 4122 variant
    let hex = |s: &[u8]| s.iter().map(|x| format!("{x:02X}")).collect::<String>();
    format!(
        "{{{}-{}-{}-{}-{}}}",
        hex(&b[0..4]),
        hex(&b[4..6]),
        hex(&b[6..8]),
        hex(&b[8..10]),
        hex(&b[10..16])
    )
}

/// Whether `s` is a braced GUID as Office writes them.
pub fn is_guid(s: &str) -> bool {
    let Some(inner) = s.strip_prefix('{').and_then(|r| r.strip_suffix('}')) else {
        return false;
    };
    let groups: Vec<&str> = inner.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(g, n)| g.len() == n)
        && inner.chars().all(|c| c == '-' || c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guids_are_well_formed_version_4_and_unique() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..10_000 {
            let g = new_guid();
            assert!(is_guid(&g), "{g}");
            assert_eq!(&g[15..16], "4", "{g}");
            assert!(matches!(&g[20..21], "8" | "9" | "A" | "B"), "{g}");
            assert!(seen.insert(g));
        }
    }

    #[test]
    fn guid_syntax() {
        assert!(is_guid("{9FE0EFFC-F649-7D41-B909-522703F4B7ED}"));
        assert!(is_guid("{9fe0effc-f649-7d41-b909-522703f4b7ed}"));
        for bad in [
            "",
            "{}",
            "9FE0EFFC-F649-7D41-B909-522703F4B7ED",
            "{9FE0EFFC-F649-7D41-B909-522703F4B7E}",
            "{9FE0EFFC-F649-7D41-B909-522703F4B7EG}",
            "{9FE0EFFCF6497D41B909522703F4B7ED}",
        ] {
            assert!(!is_guid(bad), "{bad}");
        }
    }

    #[test]
    fn random_bytes_of_any_length() {
        let a: [u8; 3] = random_bytes();
        let b: [u8; 20] = random_bytes();
        assert_eq!((a.len(), b.len()), (3, 20));
        assert_ne!(random_bytes::<16>(), random_bytes::<16>());
    }
}
