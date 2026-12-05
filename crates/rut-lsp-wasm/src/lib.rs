//! rut-lsp-wasm — the wasm-bindgen FACE over the rut language core.
//! The queries, the values, the actor event loop, and the session
//! state live in [`rut_lsp`] (the core crate — native-clean AND
//! wasm32-clean; the VS Code extension instantiates this face and
//! registers its providers directly — no server process, no
//! per-platform binaries). The face is the boundary: ONE struct,
//! [`RutLsp`], every method a one-line delegation onto the core's
//! [`rut_lsp::Lsp`] handle (the one exception: [`RutLsp::prime_deps`],
//! the prime door — a face-level store mutation, see `prime`) — the
//! names, the signatures, and the JSON
//! envelopes are frozen (the JS glue in `js/` and the hosts depend on
//! them byte for byte).
//!
//! The module exports ONE struct; the host constructs it with
//! `new RutLsp()` and calls its methods. Every method is an ASYNC RPC
//! bridge (a `Promise` — the actor seam lives in the core): the call
//! posts one message on the loop's mpsc inbox and awaits a oneshot
//! reply, while ONE long-lived loop task owns the session state
//! exclusively and answers FIFO. A dropped loop answers the error
//! envelope. Every text answer is the JSON envelope; the wasm-bindgen
//! runtime owns the string copies both ways (no `unsafe` anywhere in
//! this crate).
//!
//!   new RutLsp()                               the language core, with
//!                                              the core prelude pre-indexed;
//!                                              the loop parks on the JS
//!                                              microtask queue
//!   set_env(env)                               hand the core the READ-ONLY
//!                                              host environment (`HostEnv`:
//!                                              read/readDir/isDir/notify,
//!                                              plus the OPTIONAL clock
//!                                              `wakeAfter` — wrapped into
//!                                              the core's `env::Io` by
//!                                              `JsEnv`, composed with the
//!                                              primed dep store by
//!                                              `PrimeIo`, `prime`)
//!   prime_deps(rows)                           THE PRIME DOOR — the host
//!                                              pushes resolved dep rows
//!                                              (fetched, hashed, unzipped);
//!                                              the face's store serves them
//!                                              to the dep walk through the
//!                                              env, so no host re-derives
//!                                              the store layout (the demo's
//!                                              TS mirror died behind it)
//!
//! plus the provider queries, the workspace-scan push, and the dep
//! pull — all delegated verbatim (their contracts are spelled on the
//! core's `Lsp` methods); the prime door is the one face-owned
//! mutation (`prime`).
//!
//! The package the hosts consume is `pkg/`: `wasm-pack build --target
//! web` writes the generated glue there, then `scripts/build-lsp-pkg.mjs`
//! installs this crate's JS face (`js/index.js` — the one place that
//! `JSON.parse`s the answers) and its declarations (`js/index.d.ts`)
//! beside it. Hosts import `pkg/index.js` and never declare these
//! shapes themselves; the field names live in the core's `wire` (the
//! serializers) and the JS face's d.ts mirror, locked by `tsc` in
//! every host and by the extension's wire-shape e2e block.
//!
//! THE SURFACE LAW — the ABI is exactly three lanes: the provider
//! queries (`analyze`, `hover`, `code-action`, `complete`/
//! `signature-help` with src, definition/inlay/references,
//! prepare-rename/rename with src, `legend`, `forget`);
//! the workspace-scan push (`index_file`/`index_mod_at`/`parse_manifest`
//! — the host's `findFiles` respects editor ignore semantics the env
//! cannot); and the dep pull (`set_env` + `resolve_deps`/
//! `reload_deps`, the deferred door the hosts ride; `resolve_deps`
//! stays as the eager manual door — tests, cold boot, env-less
//! hosts — plus `prime_deps`, the ONE prime door: the host pushes
//! RESOLVED dep rows and the face's own store layer serves them to
//! the walk through the env). Dep state reaches the core only
//! through the env the walk reads — the prime door fills that env's
//! store half; no message bypasses the walk (the law lives in the
//! core now; the prime door mutates the face-level store the
//! composed env serves, never the core's session).

use std::cell::RefCell;
use std::rc::Rc;

use wasm_bindgen::prelude::wasm_bindgen;
use wasm_bindgen::{JsCast, JsValue};

mod js_env;
mod prime;
use js_env::JsEnv;
use prime::{PrimeIo, PrimeStore};

/// the wasm face of the language core — one per editing session.
/// Not the state itself: the DELEGATION HANDLE over the core's
/// [`rut_lsp::Lsp`] inbox (the loop task owns the session state
/// exclusively; see the core's `Lsp` docs for the actor seam).
/// Beside the handle it owns ONE face-level store: the primed dep
/// rows ([`RutLsp::prime_deps`]) the composed env serves to the dep
/// walk.
#[wasm_bindgen]
pub struct RutLsp {
    core: rut_lsp::Lsp,
    /// the primed dep store — shared with every env this face
    /// composes (`set_env` wraps the host object in [`PrimeIo`], the
    /// store layer answers the store addresses the walk derives),
    /// mutated only by [`RutLsp::prime_deps`], read only by the walk
    /// through the env
    store: Rc<RefCell<PrimeStore>>,
}

#[wasm_bindgen]
impl RutLsp {
    /// the session boots with the prelude pre-indexed — the loop
    /// parks on the JS microtask queue (`spawn_local`), the wasm
    /// spelling of the core's boot seam
    #[wasm_bindgen(constructor)]
    pub fn new() -> RutLsp {
        RutLsp {
            core: rut_lsp::Lsp::boot(wasm_bindgen_futures::spawn_local),
            store: Rc::new(RefCell::new(PrimeStore::default())),
        }
    }

    // ---- the bridges — one-line delegations, the JS API is frozen ----

    /// the semantic-token legend (names in token-type index order)
    pub async fn legend(&self) -> String {
        self.core.legend().await
    }

    /// open / FULL-sync change: store the document, return one
    /// analysis — `{diags, tokens, symbols}`
    pub async fn analyze(&self, uri: String, src: String) -> String {
        self.core.analyze(uri, src).await
    }

    /// close: drop the document (the prelude/workspace index stays)
    pub async fn forget(&self, uri: String) {
        self.core.forget(uri).await;
    }

    /// hover at an LSP position — `null` when there's nothing to say
    pub async fn hover(&self, uri: String, line: u32, ch: u32) -> String {
        self.core.hover(uri, line, ch).await
    }

    /// quick fixes at an LSP position — the use lines that bind the
    /// unresolved name under the caret, `[]` when none
    pub async fn code_actions(&self, uri: String, line: u32, ch: u32) -> String {
        self.core.code_actions(uri, line, ch).await
    }

    /// completions over the document's CURRENT text (`uri`+`src`,
    /// the doc-sync lane)
    pub async fn complete(&self, uri: String, src: String, line: u32, ch: u32) -> String {
        self.core.complete(uri, src, line, ch).await
    }

    /// definitions at an LSP position — LSP `Location` array or null
    pub async fn definition(&self, uri: String, line: u32, ch: u32) -> String {
        self.core.definition(uri, line, ch).await
    }

    /// type definitions at an LSP position — same shape
    pub async fn type_definition(&self, uri: String, line: u32, ch: u32) -> String {
        self.core.type_definition(uri, line, ch).await
    }

    /// inlay hints for a document range — LSP `InlayHint` array or null
    pub async fn inlay(
        &self,
        uri: String,
        start_line: u32,
        start_ch: u32,
        end_line: u32,
        end_ch: u32,
    ) -> String {
        self.core
            .inlay(uri, start_line, start_ch, end_line, end_ch)
            .await
    }

    /// references — LSP `Location` array or null
    pub async fn references(&self, uri: String, line: u32, ch: u32, include_decl: u32) -> String {
        self.core.references(uri, line, ch, include_decl).await
    }

    /// signature help at an LSP position over the document's CURRENT
    /// text (`uri`+`src`, the doc-sync lane) — LSP `SignatureHelp` or
    /// null
    pub async fn signature_help(&self, uri: String, src: String, line: u32, ch: u32) -> String {
        self.core.signature_help(uri, src, line, ch).await
    }

    /// prepare rename at an LSP position over the document's CURRENT
    /// text (`uri`+`src`, the doc-sync lane — F2 fires on the keystroke
    /// while `analyze` debounces) — the JSON `RenameTarget`
    /// (`{range, placeholder}`: the caret's own ident and the
    /// declaration's existing spelling) or `null`
    pub async fn prepare_rename(&self, uri: String, line: u32, ch: u32, src: String) -> String {
        self.core.prepare_rename(uri, line, ch, src).await
    }

    /// rename at an LSP position over the document's CURRENT text — the
    /// JSON `RenameAnswer` (`{edits, old_name, reject}`): the walk's own
    /// edit rows beside the declaration's spelling, or a one-line
    /// refusal. `newText` never rides the wire — it is the host's own
    /// name, and the host owns the write
    pub async fn rename(
        &self,
        uri: String,
        line: u32,
        ch: u32,
        new_name: String,
        src: String,
    ) -> String {
        self.core.rename(uri, line, ch, new_name, src).await
    }

    /// index one workspace file (the host's stand-in for an fs walk)
    /// carrying the package name the host knows (the owning manifest's);
    /// `pkg` omitted = a file no manifest owns (the uri-shape fallback)
    pub async fn index_file(&self, uri: String, src: String, pkg: Option<String>) {
        self.core.index_file(uri, src, pkg).await;
    }

    /// parse one `rut.jsonc` — the dep-table JSON out (or the error
    /// envelope)
    pub async fn parse_manifest(&self, text: String) -> String {
        self.core.parse_manifest(text).await
    }

    /// hand the core the READ-ONLY host environment — one object
    /// carrying `read` / `readDir` / `isDir` / `notify` (the JS face's
    /// `HostEnv`, `js/index.d.ts`), wrapped into the core's
    /// [`rut_lsp::env::Io`] by `JsEnv` and composed with the primed
    /// dep store (the `PrimeIo` layer, `prime`: the store answers the
    /// addresses the walk derives, the host object answers everything
    /// else). Replace-on-reinject — every new composition shares the
    /// same store. The await is ordering only.
    pub async fn set_env(&self, env: js_sys::Object) {
        let io = Rc::new(PrimeIo::new(JsEnv::new(env), Rc::clone(&self.store)))
            as Rc<dyn rut_lsp::env::Io>;
        self.core.set_env_io(io).await;
    }

    /// THE PRIME DOOR — the host pushes resolved dep rows: one
    /// fetched, hashed, unzipped url dep per row (`{name, url,
    /// sha256, files}` — the JS face's `PrimedDep`, `js/index.d.ts`;
    /// the name parsed through the `parse_manifest` door, never by
    /// hand). The face's store serves the rows to the dep walk
    /// through the injected env, so the walk's url lane opens exactly
    /// as it does over a real `$RUT_HOME`. ONE door, no dual path:
    /// the host answers the rows, the wasm consumes them, and no host
    /// re-derives the store layout or its meta anywhere (the demo's
    /// TS mirror died behind this door). Rows replace by identity
    /// (name + sha256). A bad row — a sha that is not 64 hex, an
    /// empty name, an empty or escaping tree — REJECTS the promise
    /// and leaves the store untouched (validate-then-commit).
    pub async fn prime_deps(&self, rows: js_sys::Array) -> Result<(), JsValue> {
        let mut parsed = Vec::with_capacity(rows.length() as usize);
        for row in rows.iter() {
            let obj = row
                .dyn_ref::<js_sys::Object>()
                .ok_or_else(|| JsValue::from_str("prime: a row is not an object"))?;
            let field = |key: &str| -> Result<String, JsValue> {
                let v = js_sys::Reflect::get(obj, &JsValue::from_str(key))
                    .map_err(|_| JsValue::from_str(&format!("prime: a row is missing `{key}`")))?;
                v.as_string().ok_or_else(|| {
                    JsValue::from_str(&format!("prime: a row's `{key}` is not a string"))
                })
            };
            let name = field("name")?;
            let url = field("url")?;
            let sha256 = field("sha256")?;
            let files_obj = js_sys::Reflect::get(obj, &JsValue::from_str("files"))
                .map_err(|_| JsValue::from_str("prime: a row is missing `files`"))?
                .dyn_into::<js_sys::Object>()
                .map_err(|_| JsValue::from_str("prime: a row's `files` is not an object"))?;
            let mut files = std::collections::BTreeMap::new();
            for key in js_sys::Object::keys(&files_obj).iter() {
                let key = key
                    .as_string()
                    .ok_or_else(|| JsValue::from_str("prime: a `files` key is not a string"))?;
                let value = js_sys::Reflect::get(&files_obj, &JsValue::from_str(&key))
                    .map_err(|_| JsValue::from_str("prime: a `files` value is missing"))?;
                let text = value.as_string().ok_or_else(|| {
                    JsValue::from_str(&format!(
                        "prime: `files[{key:?}]` is not a string (the tree is text)"
                    ))
                })?;
                files.insert(key, text);
            }
            parsed.push(
                PrimeStore::admit(&name, &url, &sha256, files)
                    .map_err(|e| JsValue::from_str(&e))?,
            );
        }
        // validate-then-commit: a rejected row leaves the store
        // untouched
        let mut store = self.store.borrow_mut();
        for row in parsed {
            store.prime(row);
        }
        Ok(())
    }

    /// the READ-ONLY dep walk — one JSON array of workspace roots in,
    /// the walk's `WalkOut` envelope out (the EAGER manual door)
    pub async fn resolve_deps(&self, roots_json: String) -> String {
        self.core.resolve_deps(roots_json).await
    }

    /// RELOAD the deps — the level-triggered door: defers under the
    /// loop's own debounce window and coalesces
    pub async fn reload_deps(&self, roots_json: String) -> String {
        self.core.reload_deps(roots_json).await
    }

    /// index one dep source file under its module NAME at a MOD PATH —
    /// the envelope names the file's own `mod` declarations
    pub async fn index_mod_at(
        &self,
        uri: String,
        pkg: String,
        mod_path: String,
        src: String,
    ) -> String {
        self.core.index_mod_at(uri, pkg, mod_path, src).await
    }
}

impl Default for RutLsp {
    fn default() -> Self {
        Self::new()
    }
}
