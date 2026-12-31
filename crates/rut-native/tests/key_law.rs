//! The host-boundary key law: [`resolve_cwd`] turns an OS path into a
//! canonical rooted [`Key`] once at the boundary.

use std::path::Path;

use rut_driver::Key;
use rut_native::resolve_cwd;

#[test]
fn resolve_cwd_absolute_is_canonical_and_rooted() {
    assert_eq!(resolve_cwd(Path::new("/")).expect("root"), Key::root());
    let key = resolve_cwd(Path::new("/a/./b/../c//")).expect("absolute");
    assert_eq!(key.as_str(), "/a/c");
    assert_eq!(key, Key::root().resolve("/a/c"));
}

#[test]
fn resolve_cwd_relative_anchors_at_the_current_directory() {
    let cwd = std::env::current_dir().expect("current dir");
    let key = resolve_cwd(Path::new("rut-key-law-rel/./a/../b")).expect("relative");
    let expected = Key::root().resolve(&format!("{}/rut-key-law-rel/b", cwd.to_string_lossy()));
    assert_eq!(key, expected);
    assert!(key.as_str().starts_with('/'));
    assert!(key.as_str().ends_with("/rut-key-law-rel/b"));
}
