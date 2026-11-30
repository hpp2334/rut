//! The identity/wire-row staging — the loaded archive's assembly
//! vocabulary, moved home beside the walk that drives it (all
//! `pub(crate)` since Phase 3: the walk and the packer are the only
//! spellers). Every read here is an in-memory entry.

use std::collections::BTreeMap;

/// A resolved mod head: the owning spec plus its mounted sources.
type ModHead = (String, BTreeMap<String, ModSource>);

use crate::bundle::{bundle_key, parse_identity, read_entry, Manifest, PkgType, DEPS_DIR};
use crate::decl::DECL_CHILD_FILE;
use crate::mods::{
    mount_mod_children, mount_rows, parse_rows_text, ChildLookup, MidMiss, ModSource, ROWS_NAME,
};
use crate::session::{Mounted, MountedBody};
use crate::Mode;

/// Resolve one scope-ledger row's spelling to the mount key it binds:
/// the loader's half of the identity law. Every row arrives
/// identity-shaped (`name@fp16` — the reader's gate); the binding is
/// (1) the group the archive carries under that exact identity —
/// per-identity exact dedup makes the key unambiguous; (2) the
/// archive's OWN root, when the identity is the root's own (the
/// self-row — it maps to the bare-named root mount); (3) otherwise the
/// bare name (engine mounts like `core`, dev-table pkgs — pkgs with no
/// rode file set mount bare).
pub(crate) fn resolve_ledger_row(
    entries: &[(String, Vec<u8>)],
    root_spec: &str,
    root_fp: &str,
    row: &str,
) -> String {
    let Some((name, fp)) = parse_identity(row) else {
        return row.to_string(); // the reader gated the shape; defensive passthrough
    };
    let group_prefix = format!("{DEPS_DIR}/{name}@{fp}/");
    if entries.iter().any(|(n, _)| n.starts_with(&group_prefix)) {
        return row.to_string();
    }
    if name == root_spec && fp == root_fp {
        return root_spec.to_string();
    }
    name.to_string()
}

/// The identity rebind, load side: the archive's binaries spell their
/// pack-time BARE owner names (`inst_fn` rows anchor instantiations on
/// the owner's NAME); the mount keys are content identities. Every
/// bare name this archive binds to EXACTLY ONE group identity rewrites
/// — the group's module name and every `inst_fn` owner spelling the
/// bare name, in the root and every compiled group — so link's
/// owner-anchored keys unify per identity and two identities of one
/// name (the dissolved diamond) never collide. A name bound to SEVERAL
/// identities is the loud refusal while a binary still spells it bare:
/// a bare-name mirror cannot name one — re-pack with distinct dep
/// names.
pub(crate) fn identity_rebind_map(
    group_identities: &[String],
) -> (BTreeMap<String, String>, Vec<String>) {
    let mut by_name: BTreeMap<String, Vec<&String>> = BTreeMap::new();
    for ident in group_identities {
        if let Some((n, _)) = parse_identity(ident) {
            by_name.entry(n.to_string()).or_default().push(ident);
        }
    }
    let mut map = BTreeMap::new();
    let mut ambiguous = Vec::new();
    for (name, idents) in by_name {
        if idents.len() == 1 {
            map.insert(name, idents[0].clone());
        } else {
            ambiguous.push(name);
        }
    }
    (map, ambiguous)
}

/// Rewrite one program's identity-bound owner names (see
/// [`identity_rebind_map`]). `rename_module` renames the module itself
/// to its mount key (a group rides under its identity; the root keeps
/// its bare name).
pub(crate) fn rebind_identity_owners(
    prog: &mut rut_core::binary::Program,
    map: &BTreeMap<String, String>,
    rename_module: bool,
    ambiguous: &[String],
    origin: &str,
) -> Result<(), String> {
    if map.is_empty() && !rename_module {
        return Ok(());
    }
    if rename_module {
        if let Some(ident) = map.get(prog.name.as_str()) {
            prog.name = ident.clone();
        }
    }
    // the owner swap: collect, intern, assign (the interner borrow ends
    // before the rows mutate)
    let mut swaps: Vec<(rut_core::sym::IdentId, String)> = Vec::new();
    for row in &prog.inst_fns {
        let text = prog.interner.name(row.owner).to_string();
        if let Some(ident) = map.get(&text) {
            swaps.push((row.owner, ident.clone()));
        } else if ambiguous.contains(&text) {
            return Err(format!(
                "{origin}: a compiled module's instantiation rows spell `{text}`, but this \
                 archive carries several identities of that name ({}) — bare-name mirrors \
                 cannot name one; re-pack with distinct dep names",
                ambiguous.join(", "),
            ));
        }
    }
    if swaps.is_empty() {
        return Ok(());
    }
    let mut ids: BTreeMap<String, rut_core::sym::IdentId> = BTreeMap::new();
    for (_, ident) in &swaps {
        ids.entry(ident.clone())
            .or_insert_with(|| prog.interner.intern(ident));
    }
    for row in &mut prog.inst_fns {
        let text = prog.interner.name(row.owner).to_string();
        if let Some(ident) = map.get(&text) {
            row.owner = ids[ident];
        }
    }
    Ok(())
}

/// The rows lane: the archive's `rut.mods` entry at `prefix` — the
/// additive envelope section carrying a package's module set as
/// path-keyed source rows (`""` = the root source, `<path>` = each
/// child). `Ok(None)` when the archive carries no rows entry — the
/// writer's shape law: a childless pkg packs flat (no `rut.mods`
/// written), so a flat archive is root source only, nothing to
/// mount. The mounted children ride the same declaration-driven
/// mount a directory would; a carried-but-undeclared row is refused.
fn rows_body(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<Option<ModHead>, String> {
    let key = bundle_key(&format!("{prefix}{ROWS_NAME}"))?;
    let text = match read_entry(entries, &key) {
        Ok(t) => t,
        Err(_) => return Ok(None),
    };
    let (root, rows) = parse_rows_text(&text)?;
    let mods = mount_rows(&root, &rows, Mode::Impl, "mod.rut", miss)?;
    Ok(Some((root, mods)))
}

/// The rows lane's HOST flavor: the same envelope over a `type =
/// "host"` pkg's decl tree — `""` is the root `.d.rut`, `<path>` each
/// child, mounted with the Decl flavor (`mod.d.rut` spellings) and
/// read back as the mounted tree the lowering takes. `Ok(None)` when
/// the archive carries no rows entry — the writer's shape law: a
/// childless host pkg packs flat (no `rut.mods` written), the root
/// surface only.
fn decl_rows_body(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<Option<ModHead>, String> {
    let key = bundle_key(&format!("{prefix}{ROWS_NAME}"))?;
    let text = match read_entry(entries, &key) {
        Ok(t) => t,
        Err(_) => return Ok(None),
    };
    let (root, rows) = parse_rows_text(&text)?;
    let mods = mount_rows(&root, &rows, Mode::Decl, DECL_CHILD_FILE, miss)?;
    Ok(Some((root, mods)))
}

/// The rows entry's mounted children only (the compiled arms' share —
/// their body is the binary; the tree still mounts beside it).
pub(crate) fn rows_mods(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<BTreeMap<String, ModSource>, String> {
    Ok(rows_body(entries, prefix, miss)?
        .map(|(_, mods)| mods)
        .unwrap_or_default())
}

/// The archive-entries child lookup for the mod mount — the same case
/// law the dir lane answers, over entry keys: the directory form
/// `<declaring dir>/NAME/<child file>` first, else the single-file
/// `<declaring dir>/NAME.rut` BESIDE THE DECLARING FILE, both present
/// the loud ambiguity. The read closure remembers each mounted child's
/// RECORD by mod path (the root seeded with the root entry's own
/// name), so the probe base derives from that record through
/// [`crate::mods::child_probes`] — never from the parent's mod path
/// joined as a directory (the mirror every lane deleted). Entries are
/// archive-relative and canonical — the cycle guard keys on the key
/// itself.
fn entry_child_lookup<'a>(
    entries: &'a [(String, Vec<u8>)],
    prefix: &'a str,
    child_file: &'a str,
) -> impl FnMut(&str, &str) -> Result<ChildLookup, String> + 'a {
    // the parents' RECORDS by mod path: the root is the entry beside
    // the manifest, each child the entry key minus `{prefix}`
    let mut records: BTreeMap<String, String> =
        BTreeMap::from([(String::new(), child_file.to_string())]);
    move |parent: &str, name: &str| {
        let parent_file = records.get(parent).map_or(child_file, String::as_str);
        let (dir_rel, file_rel) = crate::mods::child_probes(parent_file, name, child_file);
        let key = bundle_key(&format!("{prefix}{dir_rel}"))?;
        let file = bundle_key(&format!("{prefix}{file_rel}"))?;
        let child_path = if parent.is_empty() {
            name.to_string()
        } else {
            format!("{parent}/{name}")
        };
        let has_dir = read_entry(entries, &key).is_ok();
        let has_file = entries.iter().any(|(n, _)| *n == file);
        if has_dir && has_file {
            return Ok(ChildLookup::Ambiguous);
        }
        if has_dir {
            records.insert(child_path, dir_rel.clone());
            return Ok(ChildLookup::Found {
                text: read_entry(entries, &key)?,
                canon: key,
                file: dir_rel,
            });
        }
        if has_file {
            records.insert(child_path, file_rel.clone());
            return Ok(ChildLookup::Found {
                text: read_entry(entries, &file)?,
                canon: file,
                file: file_rel,
            });
        }
        // nothing under either spelling: a directory holding no module
        // file is the loud NoModRut (the dir-form fix), else Missing
        let dir = bundle_key(&format!(
            "{prefix}{}",
            dir_rel.strip_suffix(child_file).unwrap_or(&dir_rel)
        ))?;
        if entries.iter().any(|(n, _)| n.starts_with(&dir)) {
            return Ok(ChildLookup::NoModRut);
        }
        Ok(ChildLookup::Missing)
    }
}

/// Build a package's entry [`Mounted`] from bundle entries under
/// `prefix` (empty for the root, `<pkg>/` for a dep group) — the
/// in-archive counterpart of a directory mount: the declared kind
/// dispatches (a `type = "host"` pkg is a decl surface whose mod tree
/// rides the rows envelope; a `type = "lib"` pkg with a surface and no
/// body is the surface-only dev state). The consts are the SURFACE's
/// own `pub const` rows — folded inside the lowering, bound bare at the
/// pkg's root.
pub(crate) fn bundle_entry_pkg(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    manifest: &Manifest,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<Mounted, String> {
    // the host lane: the decl tree rides the rows envelope when the
    // tree mounts (the packer's host lane), else the flat surface
    // entry lowers alone — the flat pack shape
    if manifest.pkg_type == PkgType::Host {
        return host_entry_pkg(entries, prefix, manifest, miss);
    }
    let read = |rel: &str| -> Result<String, String> {
        let rel = rel.strip_prefix("./").unwrap_or(rel);
        let key = bundle_key(&format!("{prefix}{rel}"))?;
        read_entry(entries, &key)
    };
    // the rows lane first: a new-format module set mounts whole (the
    // `""` row is the root source; children mount by declaration) —
    // regardless of the entry keys the manifest spells
    if let Some((root, mods)) = rows_body(entries, prefix, miss)? {
        return Ok(Mounted {
            body: MountedBody::Source {
                text: root,
                is_decl: false,
            },
            entry: manifest.entry.clone(),
            mods,
            manifest: manifest.clone(),
            ..Default::default()
        });
    }
    // a lib pkg from here: the surface's host-row refusal (the
    // lib-surface law), then the body — the `mod.rut` entry, else the
    // surface-only dev state (a decl unit — no host rows, nothing
    // exported; use sites resolve-miss, correctly). An ambiguity —
    // `entry.type` spelled, no declared kind, no body anywhere —
    // refuses, naming both fixes. The surface read is the ONE
    // canonical name (`mod.d.rut`, wire 13): the directory grammar's
    // spelling never rides the archive.
    let pkg = if manifest.entry.type_path.is_some() {
        let origin = format!("{prefix}{}", crate::decl::DECL_CHILD_FILE);
        let src = read(crate::decl::DECL_CHILD_FILE)?;
        crate::decl::refuse_host_rows(&src, &origin)?;
        match root_source(entries, prefix)? {
            Some(root) => plain_source_pkg(entries, prefix, manifest, root, miss)?,
            None if !manifest.type_declared => {
                return Err(format!(
                    "module at bundle prefix `{prefix}` spells `entry.type` but no kind — \
                     `\"type\": \"host\"` for a host pkg, or `\"type\": \"lib\"` for the \
                     surface-only dev state"
                ));
            }
            None => Mounted {
                body: MountedBody::Source {
                    text: src,
                    is_decl: true,
                },
                entry: manifest.entry.clone(),
                manifest: manifest.clone(),
                ..Default::default()
            },
        }
    } else {
        plain_entry_pkg(entries, prefix, manifest, miss)?
    };
    Ok(pkg)
}

/// The host lane of [`bundle_entry_pkg`]: the decl tree rides the rows
/// envelope when the tree mounts (the packer's host lane — `""` is the
/// root `.d.rut`, each child its mod path), else the flat surface
/// entry lowers alone — the root file is `mod.d.rut`, the ONE
/// canonical name the packer emits at both levels. The surface `pub
/// let` rows fold into the const rows inside the lowering (bound bare
/// at the pkg's root).
fn host_entry_pkg(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    manifest: &Manifest,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<Mounted, String> {
    let stamp = |mut m: Mounted| -> Result<Mounted, String> {
        m.entry = manifest.entry.clone();
        m.manifest = manifest.clone();
        Ok(m)
    };
    if let Some((root, children)) = decl_rows_body(entries, prefix, miss)? {
        let rel = manifest
            .entry
            .type_path
            .as_deref()
            .unwrap_or(DECL_CHILD_FILE);
        let origin = format!("{prefix}{}", rel.strip_prefix("./").unwrap_or(rel));
        let m = crate::decl::lower_decl_module(&root, &children, &origin)?;
        return stamp(m);
    }
    // the flat lane's root file is `mod.d.rut` beside the manifest —
    // the ONE canonical name (wire 13; the in-archive override lane
    // is gone). A packed host bundle always carries a root — a manifest
    // whose archive names none is a packaging bug, named like the
    // directory lanes'.
    let key = bundle_key(&format!("{prefix}{DECL_CHILD_FILE}"))?;
    let src = read_entry(entries, &key).map_err(|_| {
        format!(
            "module at bundle prefix `{prefix}` is a host pkg with no entry — the root surface \
             is `mod.d.rut` beside the manifest"
        )
    })?;
    let origin = format!("{prefix}{DECL_CHILD_FILE}");
    let m = crate::decl::lower_decl_module(&src, &Default::default(), &origin)?;
    stamp(m)
}

/// The plain (non-decl) entry pkg. The root module is the `mod.rut`
/// ENTRY beside the manifest; the source's `mod` declarations mount
/// the child tree from the archive, recursively, cycle-guarded.
fn plain_entry_pkg(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    manifest: &Manifest,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<Mounted, String> {
    let src = match root_source(entries, prefix)? {
        Some(src) => src,
        None => {
            return Err(format!(
                "module at bundle prefix `{prefix}` has no entry — the root module is \
                 `mod.rut` beside the manifest"
            ));
        }
    };
    plain_source_pkg(entries, prefix, manifest, src, miss)
}

/// The bundle mount's body reader: the `mod.rut` entry beside the
/// manifest (a source group's file set carries it, so does a generic
/// root's riding source) — `None` when the archive carries no body
/// (the surface-only dev state).
fn root_source(entries: &[(String, Vec<u8>)], prefix: &str) -> Result<Option<String>, String> {
    let read = |rel: &str| -> Result<String, String> {
        let rel = rel.strip_prefix("./").unwrap_or(rel);
        let key = bundle_key(&format!("{prefix}{rel}"))?;
        read_entry(entries, &key)
    };
    match read("mod.rut") {
        Ok(root) => Ok(Some(root)),
        Err(_) => Ok(None),
    }
}

/// A source pkg from its assembled root text: the `mod` declarations
/// mount the child tree from the archive — exactly what a directory
/// mount would read back.
fn plain_source_pkg(
    entries: &[(String, Vec<u8>)],
    prefix: &str,
    manifest: &Manifest,
    src: String,
    miss: &mut dyn FnMut(MidMiss),
) -> Result<Mounted, String> {
    let mut lookup = entry_child_lookup(entries, prefix, "mod.rut");
    let mods = mount_mod_children(
        &src,
        &format!("\u{0}{prefix}"),
        Mode::Impl,
        "mod.rut",
        &mut lookup,
        miss,
    )?;
    Ok(Mounted {
        body: MountedBody::Source {
            text: src,
            is_decl: false,
        },
        entry: manifest.entry.clone(),
        mods,
        manifest: manifest.clone(),
        ..Default::default()
    })
}
