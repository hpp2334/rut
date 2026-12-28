//! Provider build core: discover package dirs carrying `host.providers`,
//! resolve their package-local provider source crate (`pkgs/<name>/host` or
//! `<package-dir>/provider`), build each declared target with the pinned
//! toolchain/flags, normalize the provider wasm modules and copy them to
//! their canonical channel artifact paths. `--check` byte-compares wasm
//! artifacts after a reproducible rebuild and verifies native artifacts
//! against the committed root `provider.lock.json` recipe/digest.

use std::path::{Path, PathBuf};
use std::process::Command;

use rut_abi::capabilities::Capability;
use rut_abi::provider::{
    ProviderKind, EXPORT_ABI_V1, EXPORT_ALLOC_V1, EXPORT_CALL_ASYNC_V1, EXPORT_CALL_V1,
    EXPORT_CANCEL_ASYNC_V1, EXPORT_DESCRIBE_V1, EXPORT_FREE_V1, EXPORT_INIT_V1,
    EXPORT_OPAQUE_DROP_V1, EXPORT_POLL_ASYNC_V1, EXPORT_RESET_V1, EXPORT_RESULT_FREE_V1,
};
use rut_driver::bundle::{parse_manifest, Manifest, ProviderDecl, MANIFEST_NAME};
use rut_driver::Fs;

use crate::source::Disk;

const STABLE_TOOLCHAIN: &str = "1.100.0";
/// Core-wasm provider flags (`kind: "web-wasm"`, target
/// `wasm32-unknown-unknown`): own exported memory, no entry, portable core
/// feature set with atomics/threads refused.
const PROVIDER_RUSTFLAGS: &str = "-C target-cpu=mvp -C target-feature=+bulk-memory,+mutable-globals,+sign-ext,+multivalue,-reference-types,-nontrapping-fptoint,-simd128,-relaxed-simd,-tail-call,-extended-const,-atomics,-relaxed-atomics -C debuginfo=0 -C strip=symbols -C link-arg=--no-entry -C link-arg=--max-memory=2147483648 -C link-arg=--strip-all -C link-arg=--export-memory";
/// WASI 0.3 component provider flags (`kind: "wasi"`, target
/// `wasm32-wasip3`): the component target owns the component linkage, so no
/// core-module `--no-entry`/`--export-memory`/`target-cpu=mvp`/feature flags
/// apply; only deterministic strip and remap pins.
const WASIP3_PROVIDER_RUSTFLAGS: &str = "-C debuginfo=0 -C strip=symbols -C link-arg=--strip-all";

/// Options for one provider build/check run.
#[derive(Clone, Debug, Default)]
pub struct ProviderBuildOptions {
    pub check: bool,
    pub workspace: bool,
    pub root: Option<PathBuf>,
    pub package_dirs: Vec<PathBuf>,
}

/// Outcome summary.
#[derive(Clone, Debug, Default)]
pub struct ProviderBuildReport {
    pub packages: Vec<String>,
    pub artifacts: Vec<String>,
    pub checked: bool,
}

#[derive(Clone, Debug)]
struct Entry {
    package: String,
    spec_hash: String,
    kind: ProviderKind,
    target: String,
    artifact_path: String,
    sha256: String,
    recipe: String,
}

fn recipe_for(kind: ProviderKind, target: &str) -> String {
    match kind {
        ProviderKind::Wasi => format!(
            "rut-provider-build-v2;toolchain={STABLE_TOOLCHAIN};target={target};RUSTFLAGS={WASIP3_PROVIDER_RUSTFLAGS}"
        ),
        ProviderKind::WebWasm => format!(
            "rut-provider-build-v1;toolchain={STABLE_TOOLCHAIN};target={target};RUSTFLAGS={PROVIDER_RUSTFLAGS}"
        ),
        ProviderKind::Native => format!(
            "rut-provider-build-v1;toolchain={STABLE_TOOLCHAIN};target={target};cargo-build --release --locked;panic=unwind"
        ),
        ProviderKind::Rust => unreachable!("rust provider rows carry no artifact recipe"),
    }
}

fn decl_capabilities(decl: &ProviderDecl) -> Vec<Capability> {
    decl.imports
        .iter()
        .filter_map(|s| Capability::from_name(s))
        .collect()
}

/// The artifact-bearing provider rows of a package manifest: every row
/// except the declaration-only `kind: "rust"` row, which has no artifact to
/// build, check, or lock.
fn artifact_decls(manifest: &Manifest) -> Vec<&ProviderDecl> {
    manifest
        .host
        .providers
        .iter()
        .filter(|decl| decl.kind != ProviderKind::Rust)
        .collect()
}

fn hex_of_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha_hex(bytes: &[u8]) -> String {
    hex_of_bytes(&rut_host::sha256(bytes))
}

fn run_cmd(program: &str, args: &[String], envs: &[(&str, &str)]) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args);
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("cannot run {program}: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "{program} {} failed ({}) :\n{}{}",
            args.join(" "),
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn ensure_target(target: &str) -> Result<(), String> {
    let out = Command::new("rustup")
        .args([
            "target",
            "list",
            "--installed",
            "--toolchain",
            STABLE_TOOLCHAIN,
        ])
        .output()
        .map_err(|e| format!("cannot run rustup: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "rustup target list failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    if !text.lines().any(|l| l.trim() == target) {
        return Err(format!(
            "target {target} is not installed for toolchain {STABLE_TOOLCHAIN} — run `rustup target add {target} --toolchain {STABLE_TOOLCHAIN}` (or scripts/preflight-toolchains.sh)"
        ));
    }
    Ok(())
}

fn check_preflight() -> Result<(), String> {
    let ver = Command::new("rustc")
        .args(["--version"])
        .env("RUSTUP_TOOLCHAIN", STABLE_TOOLCHAIN)
        .output()
        .map_err(|e| format!("cannot run rustc: {e}"))?;
    if !ver.status.success() {
        return Err(format!(
            "toolchain {STABLE_TOOLCHAIN} unavailable — run scripts/preflight-toolchains.sh"
        ));
    }
    let s = String::from_utf8_lossy(&ver.stdout);
    if !s.starts_with("rustc 1.100.0 ") {
        return Err(format!(
            "pinned toolchain {STABLE_TOOLCHAIN} resolved to `{}` — run scripts/preflight-toolchains.sh",
            s.trim()
        ));
    }
    Ok(())
}

/// Discover package dirs under `root` by scanning for `rut.jsonc` manifests
/// with `host.providers`, over the Fs seam. Prunes build/scratch/hidden
/// directories and never follows symlinks.
fn discover(root: &Path) -> Result<Vec<PathBuf>, String> {
    let fs = Disk::new();
    let root_s = root.to_string_lossy().into_owned();
    let mut out = Vec::new();
    scan_dir(&fs, &root_s, &mut out)?;
    out.sort();
    Ok(out)
}

fn scan_dir(fs: &Disk, dir: &str, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = match fs.list(dir) {
        Ok(e) => e,
        Err(_) => return Ok(()),
    };
    let manifest_key = if dir.is_empty() {
        MANIFEST_NAME.to_string()
    } else {
        format!("{dir}/{MANIFEST_NAME}")
    };
    if let Ok(bytes) = fs.read(&manifest_key) {
        if let Ok(text) = String::from_utf8(bytes) {
            if let Ok(m) = parse_manifest(&text) {
                if !m.host.providers.is_empty() {
                    out.push(PathBuf::from(dir));
                }
            }
        }
    }
    for stat in entries {
        let name = stat.name();
        if stat.is_symlink() || !stat.is_dir() {
            continue;
        }
        if name.starts_with('.')
            || matches!(name, "target" | "node_modules" | "tmp" | "temp" | "scratch")
        {
            continue;
        }
        let child = if dir.is_empty() {
            name.to_string()
        } else {
            format!("{dir}/{name}")
        };
        scan_dir(fs, &child, out)?;
    }
    Ok(())
}

fn crate_lib_name(manifest_path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(manifest_path)
        .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
    let mut in_lib = false;
    let mut pkg_name = None;
    let mut lib_name = None;
    let mut in_package = false;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            in_lib = line == "[lib]";
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let k = k.trim();
        let v = v.trim().trim_matches('"');
        if in_package && k == "name" {
            pkg_name = Some(v.to_string());
        }
        if in_lib && k == "name" {
            lib_name = Some(v.to_string());
        }
    }
    lib_name
        .or_else(|| pkg_name.map(|n| n.replace('-', "_")))
        .ok_or_else(|| format!("{}: no package/lib name", manifest_path.display()))
}

fn provider_crate_dir(package_dir: &Path) -> Result<PathBuf, String> {
    // existing repo layout: a package rut/ dir beside a sibling host/ crate
    if package_dir.file_name().and_then(|n| n.to_str()) == Some("rut") {
        if let Some(parent) = package_dir.parent() {
            let host = parent.join("host");
            if host.join("Cargo.toml").is_file() {
                return Ok(host);
            }
        }
    }
    let provider = package_dir.join("provider");
    if provider.join("Cargo.toml").is_file() {
        return Ok(provider);
    }
    Err(format!(
        "{}: no provider source crate — expected sibling `host/` (repo package layout) or `{}/provider/`",
        package_dir.display(),
        package_dir.display()
    ))
}

fn collect_rel_files(
    dir: &Path,
    rel: &str,
    out: &mut Vec<(String, Vec<u8>)>,
) -> Result<(), String> {
    let at = if rel.is_empty() {
        dir.to_path_buf()
    } else {
        dir.join(rel)
    };
    let entries = match std::fs::read_dir(&at) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("read {}: {e}", at.display())),
    };
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", at.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let ft = entry
            .file_type()
            .map_err(|e| format!("{}: {e}", entry.path().display()))?;
        if ft.is_symlink() {
            continue;
        }
        if ft.is_dir() {
            collect_rel_files(dir, &child_rel, out)?;
        } else {
            let bytes = std::fs::read(entry.path())
                .map_err(|e| format!("read {}: {e}", entry.path().display()))?;
            out.push((child_rel, bytes));
        }
    }
    Ok(())
}

fn refuse_provider_symlinks(package_dir: &Path, rel: &str) -> Result<(), String> {
    let mut at = package_dir.to_path_buf();
    for comp in rel.split('/') {
        at.push(comp);
        match std::fs::symlink_metadata(&at) {
            Ok(meta) if meta.file_type().is_symlink() => {
                return Err(format!(
                    "provider artifact `{rel}`: path component {} is a symbolic link — provider files must be regular files inside the package tree",
                    at.display()
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(format!("stat {}: {e}", at.display())),
        }
    }
    Ok(())
}

fn package_spec_hash(package_dir: &Path, manifest: &Manifest) -> Result<String, String> {
    let manifest_bytes = std::fs::read(package_dir.join(MANIFEST_NAME))
        .map_err(|e| format!("read manifest: {e}"))?;
    let mut src = Vec::new();
    collect_rel_files(package_dir, "src", &mut src)?;
    src.sort_by(|a, b| a.0.cmp(&b.0));
    let mut provider_files = Vec::new();
    for decl in artifact_decls(manifest) {
        refuse_provider_symlinks(package_dir, &decl.artifact)?;
        let bytes = std::fs::read(package_dir.join(&decl.artifact)).map_err(|e| {
            format!(
                "{}: read provider artifact `{}`: {e}",
                package_dir.display(),
                decl.artifact
            )
        })?;
        provider_files.push((decl.artifact.clone(), bytes));
    }
    let fp = rut_driver::bundle::pkg_fp_with_providers(&manifest_bytes, &src, &provider_files);
    Ok(format!("{fp:016x}"))
}

fn lock_path(root: &Path) -> PathBuf {
    root.join("provider.lock.json")
}

fn read_lock_entries(root: &Path) -> Result<Vec<Entry>, String> {
    let path = lock_path(root);
    let Ok(text) = std::fs::read_to_string(&path) else {
        return Ok(Vec::new());
    };
    let v: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let version = v.get("version").and_then(|v| v.as_u64()).unwrap_or(0);
    if version != 1 {
        return Err(format!(
            "{}: unsupported provider lock version {version} (want 1)",
            path.display()
        ));
    }
    let mut out = Vec::new();
    let Some(arr) = v.get("artifacts").and_then(|a| a.as_array()) else {
        return Err(format!("{}: missing artifacts array", path.display()));
    };
    for row in arr {
        let get = |k: &str| -> Result<String, String> {
            row.get(k)
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .ok_or_else(|| format!("{}: artifact row missing `{k}`", path.display()))
        };
        let kind_s = get("kind")?;
        let kind = ProviderKind::from_name(&kind_s)
            .ok_or_else(|| format!("{}: unknown provider kind `{kind_s}`", path.display()))?;
        if kind == ProviderKind::Rust {
            return Err(format!(
                "{}: provider.lock.json has no entry for kind `rust` — a rust provider row is a declaration with no artifact",
                path.display()
            ));
        }
        let package = get("package")?;
        let target = get("target")?;
        let artifact_path = get("artifact_path")?;
        if !kind.accepts_target(&target) {
            return Err(format!(
                "{}: artifact row `{package}` target `{target}` is not accepted for kind `{}`",
                path.display(),
                kind.name()
            ));
        }
        let channel = match kind {
            ProviderKind::Native => format!("host/native/{target}"),
            _ => kind.artifact_channel().to_string(),
        };
        let prefix = format!("{channel}/");
        if !artifact_path.starts_with(&prefix) || artifact_path.len() == prefix.len() {
            return Err(format!(
                "{}: artifact row `{package}` path `{artifact_path}` is not under the `{channel}/` channel for kind `{}` target `{target}`",
                path.display(),
                kind.name()
            ));
        }
        out.push(Entry {
            package,
            spec_hash: get("spec_hash")?,
            kind,
            target,
            artifact_path,
            sha256: get("sha256")?,
            recipe: get("recipe")?,
        });
    }
    Ok(out)
}

fn write_lock_entries(root: &Path, entries: &mut [Entry]) -> Result<(), String> {
    entries.sort_by(|a, b| {
        (&a.package, a.kind.name(), &a.target, &a.artifact_path).cmp(&(
            &b.package,
            b.kind.name(),
            &b.target,
            &b.artifact_path,
        ))
    });
    let arr: Vec<serde_json::Value> = entries
        .iter()
        .map(|e| {
            serde_json::json!({
                "package": e.package,
                "spec_hash": e.spec_hash,
                "kind": e.kind.name(),
                "target": e.target,
                "artifact_path": e.artifact_path,
                "sha256": e.sha256,
                "recipe": e.recipe,
            })
        })
        .collect();
    let doc = serde_json::json!({ "version": 1, "artifacts": arr });
    let mut text = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(lock_path(root), text).map_err(|e| format!("write provider.lock.json: {e}"))
}

/// A real pinned container digest: lowercase `sha256:` + 64 hex digits,
/// never the all-zero placeholder.
fn valid_builder_digest(digest: &str) -> bool {
    let Some(hex) = digest.strip_prefix("sha256:") else {
        return false;
    };
    hex.len() == 64
        && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        && hex.bytes().any(|b| b != b'0')
}

fn builder_env_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let prefix = format!("{key}=");
    text.lines().find_map(|line| {
        let line = line.trim();
        if line.starts_with('#') {
            return None;
        }
        line.strip_prefix(&prefix)
            .map(|v| v.trim().trim_matches('"'))
    })
}

/// Check the pinned provider-builder env records a real container image
/// and digest; placeholder/all-zero digests are refused.
fn check_builder_env(root: &Path) -> Result<(), String> {
    let path = root.join("scripts/provider-builder.env");
    if !path.is_file() {
        return Ok(()); // optional for scratch roots outside the repo
    }
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("read {}: {e}", path.display()))?;
    let digest = builder_env_value(&text, "RUT_PROVIDER_BUILDER_DIGEST")
        .ok_or_else(|| format!("{}: missing RUT_PROVIDER_BUILDER_DIGEST", path.display()))?;
    if !valid_builder_digest(digest) {
        return Err(format!(
            "{}: RUT_PROVIDER_BUILDER_DIGEST `{digest}` is not a real pinned sha256 digest (all-zero placeholders are refused)",
            path.display()
        ));
    }
    let image = builder_env_value(&text, "RUT_PROVIDER_BUILDER_IMAGE")
        .ok_or_else(|| format!("{}: missing RUT_PROVIDER_BUILDER_IMAGE", path.display()))?;
    if !image.ends_with(&format!("@{digest}")) || image.starts_with('@') {
        return Err(format!(
            "{}: RUT_PROVIDER_BUILDER_IMAGE `{image}` is not pinned to RUT_PROVIDER_BUILDER_DIGEST `{digest}`",
            path.display()
        ));
    }
    Ok(())
}

/// Validate a native provider artifact's container format and ABI v1
/// exports before accepting its lock pin. Linux ELF shared objects are
/// parsed in-file; every fixed `rut_host_*_v1` symbol must be exported
/// and the unwind personality must be present (panic=unwind).
fn validate_native_artifact(
    package: &str,
    target: &str,
    artifact: &str,
    bytes: &[u8],
    recipe: &str,
) -> Result<(), String> {
    let fail =
        |why: String| format!("provider build --check: {package} {artifact} ({target}): {why}");
    if !recipe.contains("cargo-build --release --locked") || !recipe.contains("panic=unwind") {
        return Err(fail(format!(
            "native recipe lacks the required release/locked/panic=unwind flags: `{recipe}`"
        )));
    }
    if !target.contains("linux") {
        return Err(fail(format!(
            "unsupported native provider target `{target}` (expected a Linux target)"
        )));
    }
    if bytes.len() < 64 || &bytes[..4] != b"\x7fELF" {
        return Err(fail("artifact is not an ELF shared object".into()));
    }
    if bytes[4] != 2 || bytes[5] != 1 {
        return Err(fail("artifact is not a 64-bit little-endian ELF".into()));
    }
    let u16_at = |off: usize| -> Option<u16> {
        bytes
            .get(off..off + 2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
    };
    let u32_at = |off: usize| -> Option<u32> {
        bytes
            .get(off..off + 4)
            .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    };
    let u64_at = |off: usize| -> Option<u64> {
        bytes
            .get(off..off + 8)
            .map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]))
    };
    let e_type = u16_at(16).ok_or_else(|| fail("truncated ELF header".into()))?;
    if e_type != 3 {
        return Err(fail(format!(
            "artifact is not an ELF shared object (e_type={e_type})"
        )));
    }
    let machine = u16_at(18).ok_or_else(|| fail("truncated ELF header".into()))?;
    let want_machine = if target.starts_with("x86_64-") {
        Some(62)
    } else if target.starts_with("aarch64-") {
        Some(183)
    } else {
        None
    };
    if let Some(want) = want_machine {
        if machine != want {
            return Err(fail(format!(
                "ELF machine {machine} does not match target `{target}` (want {want})"
            )));
        }
    }
    let shoff = u64_at(40).ok_or_else(|| fail("truncated ELF header".into()))? as usize;
    let shentsize = u16_at(58).ok_or_else(|| fail("truncated ELF header".into()))? as usize;
    let shnum = u16_at(60).ok_or_else(|| fail("truncated ELF header".into()))? as usize;
    if shentsize < 64
        || shoff
            .checked_add(shentsize.saturating_mul(shnum))
            .is_none_or(|end| end > bytes.len())
    {
        return Err(fail("ELF section table out of bounds".into()));
    }
    let sec = |i: usize, off: usize| -> Option<u64> {
        let base = shoff + i * shentsize + off;
        u64_at(base)
    };
    let mut exports: Vec<String> = Vec::new();
    for i in 0..shnum {
        let sh_type = u32_at(shoff + i * shentsize + 4).unwrap_or(0);
        if sh_type != 11 {
            continue; // SHT_DYNSYM
        }
        let sym_off = sec(i, 24).unwrap_or(0) as usize;
        let sym_size = sec(i, 32).unwrap_or(0) as usize;
        let link = u32_at(shoff + i * shentsize + 40).unwrap_or(0) as usize;
        if link >= shnum {
            return Err(fail(
                "ELF dynamic symbol table has bad string-table link".into(),
            ));
        }
        let str_off = sec(link, 24).unwrap_or(0) as usize;
        let str_size = sec(link, 32).unwrap_or(0) as usize;
        if !sym_size.is_multiple_of(24)
            || sym_off
                .checked_add(sym_size)
                .is_none_or(|end| end > bytes.len())
            || str_off
                .checked_add(str_size)
                .is_none_or(|end| end > bytes.len())
        {
            return Err(fail("ELF dynamic symbol table out of bounds".into()));
        }
        for j in 0..sym_size / 24 {
            let off = sym_off + j * 24;
            let st_name = u32_at(off).unwrap_or(0) as usize;
            let st_info = bytes[off + 4];
            let st_shndx = u16_at(off + 6).unwrap_or(0);
            if st_name == 0 || st_shndx == 0 {
                continue;
            }
            let bind = st_info >> 4;
            if bind != 1 && bind != 2 {
                continue; // global/weak exported symbols only
            }
            let start = str_off + st_name;
            let Some(rel_end) = bytes[start..str_off + str_size]
                .iter()
                .position(|&b| b == 0)
            else {
                continue;
            };
            if let Ok(name) = std::str::from_utf8(&bytes[start..start + rel_end]) {
                exports.push(name.to_string());
            }
        }
    }
    let required = [
        EXPORT_ABI_V1,
        EXPORT_INIT_V1,
        EXPORT_RESET_V1,
        EXPORT_ALLOC_V1,
        EXPORT_FREE_V1,
        EXPORT_RESULT_FREE_V1,
        EXPORT_DESCRIBE_V1,
        EXPORT_CALL_V1,
        EXPORT_CALL_ASYNC_V1,
        EXPORT_POLL_ASYNC_V1,
        EXPORT_CANCEL_ASYNC_V1,
        EXPORT_OPAQUE_DROP_V1,
    ];
    let missing: Vec<&str> = required
        .into_iter()
        .filter(|sym| !exports.iter().any(|e| e == sym))
        .collect();
    if !missing.is_empty() {
        return Err(fail(format!(
            "native artifact is missing ABI v1 export(s): {missing:?}"
        )));
    }
    if !bytes
        .windows(b"_Unwind_Resume".len())
        .any(|w| w == b"_Unwind_Resume")
    {
        return Err(fail(
            "native artifact lacks unwind symbols (panic=unwind flag not honored)".into(),
        ));
    }
    Ok(())
}

struct LockCheck<'a> {
    root: &'a Path,
    entries: &'a [Entry],
    package: &'a str,
    decl: &'a ProviderDecl,
    dst: &'a Path,
    committed_sha: &'a str,
    spec_hash: &'a str,
    recipe: &'a str,
}

fn check_lock_entry(check: LockCheck<'_>) -> Result<(), String> {
    let LockCheck {
        root,
        entries,
        package,
        decl,
        dst,
        committed_sha,
        spec_hash,
        recipe,
    } = check;
    let entry = entries
        .iter()
        .find(|e| {
            e.package == package
                && e.kind == decl.kind
                && e.target == decl.target
                && e.artifact_path == decl.artifact
        })
        .ok_or_else(|| {
            format!(
                "provider build --check: {}: no provider.lock.json entry for {package} {} {} {}",
                root.join("provider.lock.json").display(),
                decl.kind.name(),
                decl.target,
                decl.artifact
            )
        })?;
    if entry.sha256 != committed_sha {
        return Err(format!(
            "provider build --check: {}: committed sha256 {committed_sha} != provider.lock.json pin {}",
            dst.display(),
            entry.sha256
        ));
    }
    if entry.spec_hash != spec_hash {
        return Err(format!(
            "provider build --check: {}: provider.lock.json spec_hash {} != package spec {}",
            dst.display(),
            entry.spec_hash,
            spec_hash
        ));
    }
    if entry.recipe != recipe {
        return Err(format!(
            "provider build --check: {}: provider.lock.json recipe drifted (want `{recipe}`)",
            dst.display()
        ));
    }
    Ok(())
}

/// Build (or check) every provider artifact for the selected packages.
pub fn build_providers(options: &ProviderBuildOptions) -> Result<ProviderBuildReport, String> {
    check_preflight()?;
    let root = match &options.root {
        Some(r) => r.clone(),
        None => std::env::current_dir().map_err(|e| format!("cwd: {e}"))?,
    };
    let root = if root.is_absolute() {
        root
    } else {
        std::env::current_dir()
            .map_err(|e| format!("cwd: {e}"))?
            .join(root)
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    if options.workspace {
        dirs.extend(discover(&root)?);
    }
    for d in &options.package_dirs {
        let d = if d.is_absolute() {
            d.clone()
        } else {
            std::env::current_dir()
                .map_err(|e| format!("cwd: {e}"))?
                .join(d)
        };
        if !d.join(MANIFEST_NAME).is_file() {
            return Err(format!(
                "{}: not a package directory (no {MANIFEST_NAME})",
                d.display()
            ));
        }
        dirs.push(d);
    }
    if dirs.is_empty() {
        return Err("provider build: no package directories selected — pass <package-dir>... or --workspace".into());
    }
    dirs.sort();
    dirs.dedup();
    let mut entries = read_lock_entries(&root)?;
    let mut report = ProviderBuildReport {
        checked: options.check,
        ..ProviderBuildReport::default()
    };
    for package_dir in dirs {
        let manifest_path = package_dir.join(MANIFEST_NAME);
        let manifest_text = std::fs::read_to_string(&manifest_path)
            .map_err(|e| format!("read {}: {e}", manifest_path.display()))?;
        let manifest = parse_manifest(&manifest_text)
            .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
        let package = manifest
            .name
            .clone()
            .ok_or_else(|| format!("{}: manifest has no `name`", manifest_path.display()))?;
        let decls = artifact_decls(&manifest);
        let declared_lock_row = |entry: &Entry| {
            decls.iter().any(|decl| {
                decl.kind == entry.kind
                    && decl.target == entry.target
                    && decl.artifact == entry.artifact_path
            })
        };
        if options.check {
            for entry in entries.iter().filter(|e| e.package == package) {
                if !declared_lock_row(entry) {
                    return Err(format!(
                        "provider build --check: {}: stale provider.lock.json entry for {package} {} {} {} (not declared by the manifest)",
                        root.join("provider.lock.json").display(),
                        entry.kind.name(),
                        entry.target,
                        entry.artifact_path
                    ));
                }
            }
        } else {
            entries.retain(|entry| entry.package != package || declared_lock_row(entry));
        }
        if decls.is_empty() {
            // rust-only (or provider-less): declaration validation ran
            // through parse_manifest; there is no artifact to build,
            // check, or lock — a clean no-op
            continue;
        }
        report.packages.push(package.clone());
        if options.check {
            for decl in decls.iter().copied() {
                let dst = package_dir.join(&decl.artifact);
                if !dst.is_file() {
                    let what = match decl.kind {
                        ProviderKind::Wasi => "wasi component",
                        ProviderKind::WebWasm => "wasm",
                        ProviderKind::Native => "native",
                        ProviderKind::Rust => unreachable!("rust rows carry no artifact"),
                    };
                    return Err(format!(
                        "provider build --check: missing committed {what} artifact {}",
                        dst.display()
                    ));
                }
            }
        }
        let crate_dir = provider_crate_dir(&package_dir)?;
        let crate_manifest = crate_dir.join("Cargo.toml");
        let lib = crate_lib_name(&crate_manifest)?;
        let target_dir = root.join("target").join("provider-build").join(&package);
        // group builds by target so each target builds once
        let mut need_targets: Vec<(String, ProviderKind)> = Vec::new();
        for decl in decls.iter().copied() {
            if !need_targets.iter().any(|(t, _)| t == &decl.target) {
                need_targets.push((decl.target.clone(), decl.kind));
            }
        }
        for (target, kind) in &need_targets {
            let manifest_arg = crate_manifest.to_string_lossy().into_owned();
            let target_dir_arg = target_dir.to_string_lossy().into_owned();
            let mut args = vec![
                "build".to_string(),
                "--manifest-path".to_string(),
                manifest_arg,
                "--target-dir".to_string(),
                target_dir_arg,
                "--release".to_string(),
                "--locked".to_string(),
            ];
            if kind != &ProviderKind::Native {
                ensure_target(target)?;
                let remap_root = root.to_string_lossy().into_owned();
                let base_flags = match kind {
                    ProviderKind::Wasi => WASIP3_PROVIDER_RUSTFLAGS,
                    ProviderKind::WebWasm => PROVIDER_RUSTFLAGS,
                    ProviderKind::Native | ProviderKind::Rust => {
                        unreachable!("only wasm provider lanes take wasm rustflags")
                    }
                };
                let flags = format!("{base_flags} --remap-path-prefix={remap_root}=/src");
                args.push("--target".to_string());
                args.push(target.clone());
                run_cmd(
                    "cargo",
                    &args,
                    &[
                        ("RUSTUP_TOOLCHAIN", STABLE_TOOLCHAIN),
                        ("RUSTFLAGS", &flags),
                        ("RUT_ROOT", &remap_root),
                    ],
                )?;
            } else if !options.check {
                args.push("--target".to_string());
                args.push(target.clone());
                run_cmd(
                    "cargo",
                    &args,
                    &[("RUSTUP_TOOLCHAIN", STABLE_TOOLCHAIN), ("RUSTFLAGS", "")],
                )?;
            }
        }
        let mut built_rows: Vec<(ProviderDecl, Vec<u8>, String, String, bool)> = Vec::new();
        for decl in decls.iter().copied() {
            let built: Vec<u8> = match decl.kind {
                ProviderKind::Wasi => {
                    let wasm_path = target_dir
                        .join(&decl.target)
                        .join("release")
                        .join(format!("{lib}.wasm"));
                    let raw = std::fs::read(&wasm_path).map_err(|e| {
                        format!(
                            "{}: expected built wasi component at {}: {e}",
                            package,
                            wasm_path.display()
                        )
                    })?;
                    let caps = decl_capabilities(decl);
                    rut_wasmcheck::validate_component_provider(
                        &raw,
                        &rut_wasmcheck::WasiP3ProviderExpectations::from_declared(&caps),
                    )
                    .map_err(|e| {
                        format!(
                            "{} provider {} ({}): component validation failed: {e}",
                            package,
                            decl.artifact,
                            decl.kind.name()
                        )
                    })?;
                    raw
                }
                ProviderKind::WebWasm => {
                    let wasm_path = target_dir
                        .join(&decl.target)
                        .join("release")
                        .join(format!("{lib}.wasm"));
                    let raw = std::fs::read(&wasm_path).map_err(|e| {
                        format!(
                            "{}: expected built provider wasm at {}: {e}",
                            package,
                            wasm_path.display()
                        )
                    })?;
                    let norm = normalize_provider_wasm(&raw)?;
                    let caps = decl_capabilities(decl);
                    rut_wasmcheck::validate_provider_wasm(
                        &norm,
                        &rut_wasmcheck::ProviderExpectations::new(&caps),
                    )
                    .map_err(|e| {
                        format!(
                            "{} provider {} ({}): wasm validation failed: {e}",
                            package,
                            decl.artifact,
                            decl.kind.name()
                        )
                    })?;
                    norm
                }
                ProviderKind::Native if options.check => Vec::new(),
                ProviderKind::Native => {
                    let dir = target_dir.join(&decl.target).join("release");
                    let mut found = None;
                    for name in [
                        format!("lib{lib}.so"),
                        format!("lib{lib}.dylib"),
                        format!("{lib}.dll"),
                    ] {
                        let p = dir.join(&name);
                        if p.is_file() {
                            found = Some(p);
                            break;
                        }
                    }
                    let path = found.ok_or_else(|| {
                        format!(
                            "{}: native provider artifact not found in {}",
                            package,
                            dir.display()
                        )
                    })?;
                    std::fs::read(&path).map_err(|e| format!("read {}: {e}", path.display()))?
                }
                ProviderKind::Rust => {
                    unreachable!("rust provider rows are filtered out of artifact_decls")
                }
            };
            let sha = sha_hex(&built);
            let recipe = recipe_for(decl.kind, &decl.target);
            built_rows.push((decl.clone(), built, sha, recipe, false));
        }
        if !options.check {
            for (decl, built, _sha, _recipe, _) in &built_rows {
                let dst = package_dir.join(&decl.artifact);
                if let Some(parent) = dst.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("mkdir {}: {e}", parent.display()))?;
                }
                std::fs::write(&dst, built).map_err(|e| format!("write {}: {e}", dst.display()))?;
            }
        }
        let spec_hash = package_spec_hash(&package_dir, &manifest)?;
        for (decl, built, sha, recipe, _) in built_rows {
            let dst = package_dir.join(&decl.artifact);
            if options.check {
                match decl.kind {
                    ProviderKind::Native => {
                        if !dst.is_file() {
                            return Err(format!(
                                "provider build --check: missing committed native artifact {}",
                                dst.display()
                            ));
                        }
                        let committed = std::fs::read(&dst)
                            .map_err(|e| format!("read {}: {e}", dst.display()))?;
                        validate_native_artifact(
                            &package,
                            &decl.target,
                            &decl.artifact,
                            &committed,
                            &recipe,
                        )?;
                        let committed_sha = sha_hex(&committed);
                        check_lock_entry(LockCheck {
                            root: &root,
                            entries: &entries,
                            package: &package,
                            decl: &decl,
                            dst: &dst,
                            committed_sha: &committed_sha,
                            spec_hash: &spec_hash,
                            recipe: &recipe,
                        })?;
                    }
                    ProviderKind::Wasi => {
                        if !dst.is_file() {
                            return Err(format!(
                                "provider build --check: missing committed wasi component artifact {}",
                                dst.display()
                            ));
                        }
                        let committed = std::fs::read(&dst)
                            .map_err(|e| format!("read {}: {e}", dst.display()))?;
                        if committed != built {
                            return Err(format!(
                                "provider build --check: {} drifted from the pinned reproducible rebuild",
                                dst.display()
                            ));
                        }
                        let caps = decl_capabilities(&decl);
                        rut_wasmcheck::validate_component_provider(
                            &committed,
                            &rut_wasmcheck::WasiP3ProviderExpectations::from_declared(&caps),
                        )
                        .map_err(|e| {
                            format!(
                                "provider build --check: {} provider {} ({}): component validation failed: {e}",
                                package, decl.artifact, decl.kind.name()
                            )
                        })?;
                        let committed_sha = sha_hex(&committed);
                        check_lock_entry(LockCheck {
                            root: &root,
                            entries: &entries,
                            package: &package,
                            decl: &decl,
                            dst: &dst,
                            committed_sha: &committed_sha,
                            spec_hash: &spec_hash,
                            recipe: &recipe,
                        })?;
                    }
                    ProviderKind::WebWasm => {
                        if !dst.is_file() {
                            return Err(format!(
                                "provider build --check: missing committed wasm artifact {}",
                                dst.display()
                            ));
                        }
                        let committed = std::fs::read(&dst)
                            .map_err(|e| format!("read {}: {e}", dst.display()))?;
                        if committed != built {
                            return Err(format!(
                                "provider build --check: {} drifted from the pinned reproducible rebuild",
                                dst.display()
                            ));
                        }
                    }
                    ProviderKind::Rust => {
                        unreachable!("rust provider rows are filtered out of artifact_decls")
                    }
                }
            } else if matches!(decl.kind, ProviderKind::Native | ProviderKind::Wasi) {
                let entry = Entry {
                    package: package.clone(),
                    spec_hash: spec_hash.clone(),
                    kind: decl.kind,
                    target: decl.target.clone(),
                    artifact_path: decl.artifact.clone(),
                    sha256: sha,
                    recipe,
                };
                entries.retain(|e| {
                    !(e.package == entry.package
                        && e.kind == entry.kind
                        && e.target == entry.target
                        && e.artifact_path == entry.artifact_path)
                });
                entries.push(entry);
            }
            report.artifacts.push(format!(
                "{}: {} {} -> {}",
                package,
                decl.kind.name(),
                decl.target,
                decl.artifact
            ));
        }
    }
    if !options.check && (!entries.is_empty() || lock_path(&root).is_file()) {
        write_lock_entries(&root, &mut entries)?;
    }
    if options.check {
        check_builder_env(&root)?;
    }
    Ok(report)
}

// ---- provider wasm normalization ---------------------------------------

fn read_uleb(b: &[u8], mut pos: usize, max_bytes: usize) -> Result<(u64, usize), String> {
    let mut v = 0u64;
    let mut shift = 0u32;
    for _ in 0..max_bytes {
        let c = *b.get(pos).ok_or_else(|| "truncated leb".to_string())?;
        pos += 1;
        v |= ((c & 0x7f) as u64) << shift;
        if c & 0x80 == 0 {
            return Ok((v, pos));
        }
        shift += 7;
    }
    Err("oversized leb".into())
}

fn write_uleb(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let c = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            out.push(c | 0x80);
        } else {
            out.push(c);
            return;
        }
    }
}

fn rewrite_body(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0usize;
    let n = body.len();
    while i < n {
        if body[i] == 0x11 && i + 1 < n {
            let j = match read_uleb(body, i + 1, 5) {
                Ok((_ty, j)) => j,
                Err(_) => i + 1,
            };
            if j + 5 <= n && body[j..j + 5] == [0x80, 0x80, 0x80, 0x80, 0x00] {
                out.push(0x11);
                out.extend_from_slice(&body[i + 1..j]);
                out.push(0x00);
                i = j + 5;
                continue;
            }
        }
        out.push(body[i]);
        i += 1;
    }
    out
}

fn rewrite_code_payload(payload: &[u8]) -> Result<Vec<u8>, String> {
    let (count, mut pos) = read_uleb(payload, 0, 5)?;
    let mut bodies = Vec::new();
    for _ in 0..count {
        let (size, p) = read_uleb(payload, pos, 5)?;
        let start = p;
        let end = p.checked_add(size as usize).ok_or("bad body size")?;
        if end > payload.len() {
            return Err("bad body size".into());
        }
        bodies.push(rewrite_body(&payload[start..end]));
        pos = end;
    }
    let mut out = Vec::new();
    write_uleb(count, &mut out);
    for body in bodies {
        write_uleb(body.len() as u64, &mut out);
        out.extend_from_slice(&body);
    }
    Ok(out)
}

fn rewrite_exports_payload(payload: &[u8]) -> Result<Vec<u8>, String> {
    let (count, mut pos) = read_uleb(payload, 0, 5)?;
    let mut kept = Vec::new();
    for _ in 0..count {
        let (nlen, p) = read_uleb(payload, pos, 5)?;
        pos = p;
        let end = pos.checked_add(nlen as usize).ok_or("bad export name")?;
        let name = std::str::from_utf8(payload.get(pos..end).ok_or("bad export name")?)
            .unwrap_or("")
            .to_string();
        pos = end;
        let kind = *payload.get(pos).ok_or("bad export kind")?;
        pos += 1;
        let (idx, p) = read_uleb(payload, pos, 5)?;
        pos = p;
        if name == "_initialize" {
            continue;
        }
        kept.push((name, kind, idx));
    }
    let mut out = Vec::new();
    write_uleb(kept.len() as u64, &mut out);
    for (name, kind, idx) in kept {
        let enc = name.as_bytes();
        write_uleb(enc.len() as u64, &mut out);
        out.extend_from_slice(enc);
        out.push(kind);
        write_uleb(idx, &mut out);
    }
    Ok(out)
}

fn normalize_provider_wasm(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 8 || &data[..8] != b"\0asm\x01\0\0\0" {
        return Err("provider build: not a wasm module".into());
    }
    let mut out = data[..8].to_vec();
    let mut i = 8usize;
    while i < data.len() {
        let sid = data[i];
        i += 1;
        let (size, p) = read_uleb(data, i, 5)?;
        i = p;
        let end = i.checked_add(size as usize).ok_or("bad section size")?;
        let payload = data.get(i..end).ok_or("truncated section")?;
        i = end;
        let payload = match sid {
            10 => rewrite_code_payload(payload)?,
            7 => rewrite_exports_payload(payload)?,
            _ => payload.to_vec(),
        };
        out.push(sid);
        write_uleb(payload.len() as u64, &mut out);
        out.extend_from_slice(&payload);
    }
    Ok(out)
}
