use rut_cli::logic::new::{full_version, LOCK_TEMPLATE};

/// `--version` carries the semver beside the baked pin — and the
/// pin IS the MAX `@std-v` token in the lock template (the same
/// scan `pin_tag` runs, recomputed here against the raw bytes).
#[test]
fn version_carries_the_baked_pin_tag() {
    let full = full_version();
    let (ver, pin) = full
        .split_once(" (")
        .and_then(|(v, rest)| rest.strip_suffix(')').map(|p| (v, p)))
        .expect("full_version must read `SEMVER (std-vNN)`");
    assert!(is_semver(ver), "{ver:?} is not bare semver");
    let expected = LOCK_TEMPLATE
        .match_indices("@std-v")
        .map(|(at, _)| {
            let tail = &LOCK_TEMPLATE[at + "@std-v".len()..];
            let end = tail
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(tail.len());
            tail[..end].parse::<u64>().unwrap()
        })
        .max()
        .expect("the lock template always carries std pins");
    assert_eq!(pin, format!("std-v{expected}"));
}

/// `X.Y.Z` — three dot-separated all-digit parts, nothing else.
fn is_semver(s: &str) -> bool {
    let mut parts = s.split('.');
    let three = (&mut parts)
        .take(3)
        .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    three && parts.next().is_none()
}
