// rut-lsp-wasm's JS face — the typed binding every editor consumes.
//
// The wasm-bindgen glue (`../pkg/rut_lsp_wasm.js`, gitignored build
// output) spells every answer as a JSON string; this module is the ONE
// place that parses them and gives the shapes names. Hosts never import
// the glue directly: the VS Code extension and the demo playground both
// import THIS file, so the ABI has one runtime face and one declaration
// file (`index.d.ts`) instead of one copy per host.
//
// Every method is ASYNC (the actor seam): the call posts one message on
// the core's event loop and awaits the oneshot reply, so hosts `await`
// everything. The mpsc FIFO preserves call order — concurrent
// unresolved calls resolve in send order.
//
// The environment-neutral law: no `node:*`, no `fetch`, no DOM. `load`
// takes the artifact BYTES; who produced them (Node's fs, a browser
// fetch, an in-process cache) is the host's business. That is what lets
// the same file serve a Node extension and a browser playground. The
// host ENVIRONMENT rides the same law — injected through `load`'s
// optional second argument (`HostEnv`, declared in index.d.ts), never
// imported: the read-only capability reaches the core only because a
// host handed it over.
//
// The instance owns its session state (open docs + the index) for its
// lifetime — one `RutLsp` per editing session, mutated per request; the
// loop task holds the state exclusively.

import init, { RutLsp as WasmLsp } from '../pkg/rut_lsp_wasm.js';

/** the language core as the host holds it — one per editing session */
export class RutLsp {
  /** @param {WasmLsp} lsp the wasm-bindgen instance (see {@link RutLsp.load}) */
  constructor(lsp) {
    this.lsp = lsp;
  }

  /**
   * Load the module once: the shipped artifact's bytes in, a live core
   * out (the core prelude is already indexed by the constructor).
   * The glue's `init` is module-global — one `load` per process; a
   * second call reuses the instantiated module.
   *
   * `env` — the injected READ-ONLY host environment (`HostEnv`: read /
   * readDir / isDir / notify, plus the OPTIONAL clock `wakeAfter`) —
   * is optional: when present it rides
   * `set_env` right after the constructor (the capability the core's
   * dep walk reads, and the clock its deferred walks arm); when
   * omitted the core stays env-less, exactly the
   * shape every host boots today.
   *
   * @param {Uint8Array | ArrayBuffer} bytes the `rut-lsp.wasm` artifact
   * @param {HostEnv} [env] the read-only host environment, if the host has one
   * @returns {Promise<RutLsp>}
   */
  static async load(bytes, env) {
    await init({
      module_or_path: bytes instanceof Uint8Array ? bytes : new Uint8Array(bytes),
    });
    const lsp = new WasmLsp();
    if (env !== undefined && env !== null) {
      await lsp.set_env(env);
    }
    return new RutLsp(lsp);
  }

  /** the semantic-token legend, names in token-type index order */
  async legend() {
    return JSON.parse(await this.lsp.legend());
  }

  /** open / FULL-sync change: store the doc, answer diags + tokens + symbols */
  async analyze(uri, src) {
    return JSON.parse(await this.lsp.analyze(uri, src));
  }

  /** close: drop the doc (the workspace/std index stays) */
  async forget(uri) {
    await this.lsp.forget(uri);
  }

  /** hover at an LSP position — null when there is nothing to say */
  async hover(uri, line, character) {
    return JSON.parse(await this.lsp.hover(uri, line, character));
  }

  /**
   * completions at an LSP position over the document's CURRENT text —
   * the source always rides the call (the doc-sync law): the text is
   * stored before the tiers run, so the `.` the user just typed is in
   * the text they lex even while an analyze debounce is pending.
   */
  async complete(uri, line, character, src) {
    return JSON.parse(await this.lsp.complete(uri, src, line, character));
  }

  /** go-to-definition at an LSP position — [] when nothing resolves */
  async definition(uri, line, character) {
    return (JSON.parse(await this.lsp.definition(uri, line, character)) ?? []);
  }

  /** go-to-type-definition at an LSP position — [] when nothing resolves */
  async typeDefinition(uri, line, character) {
    return (JSON.parse(await this.lsp.type_definition(uri, line, character)) ?? []);
  }

  /** inlay hints for a document range — [] when nothing resolves */
  async inlayHint(uri, start, end) {
    return (
      (JSON.parse(
        await this.lsp.inlay(uri, start.line, start.character, end.line, end.character),
      ) ?? [])
    );
  }

  /** find references at an LSP position — [] when nothing resolves */
  async references(uri, line, character, includeDeclaration) {
    return (
      (JSON.parse(
        await this.lsp.references(uri, line, character, includeDeclaration ? 1 : 0),
      ) ?? [])
    );
  }

  /**
   * signature help at an LSP position over the document's CURRENT text —
   * the source always rides the call (the doc-sync law): the widget
   * fires the instant `(` is typed, while an analyze debounce may be
   * pending — a stored-only read would miss the very paren that
   * triggered the request.
   */
  async signatureHelp(uri, line, character, src) {
    return JSON.parse(await this.lsp.signature_help(uri, src, line, character));
  }

  /**
   * prepare rename at an LSP position over the document's CURRENT text —
   * the source always rides the call (the doc-sync law): F2 fires on the
   * keystroke while an analyze debounce may be pending. `null` when the
   * caret names no single declaration; legality is `rename`'s rejection
   * (VS Code's `prepareRename` has no reject channel).
   */
  async prepareRename(uri, line, character, src) {
    return JSON.parse(await this.lsp.prepare_rename(uri, line, character, src));
  }

  /**
   * rename at an LSP position over the document's CURRENT text — the
   * walk's own edit rows beside the declaration's existing spelling, or
   * a one-line refusal. `newText` never rides this wire: it is the
   * host's own new name, uniform across every edit, and the host owns
   * the write.
   */
  async rename(uri, line, character, newName, src) {
    return JSON.parse(await this.lsp.rename(uri, line, character, newName, src));
  }

  /**
   * quick fixes at an LSP position — the use lines that bind the
   * unresolved name under the caret, [] when nothing to offer. The
   * lightbulb is an idle query: the stored doc is the truth (no src —
   * hover's shape).
   */
  async codeActions(uri, line, character) {
    return (JSON.parse(await this.lsp.code_actions(uri, line, character)) ?? []);
  }

  /**
   * index one workspace file (the host's stand-in for the server's fs
   * walk); `pkg` is the package name the host knows (the owning
   * manifest's) — omitted for a file no manifest owns
   */
  async indexFile(uri, src, pkg) {
    await this.lsp.index_file(uri, src, pkg);
  }

  /** parse one `rut.jsonc` — the dep table, or the error envelope */
  async parseManifest(text) {
    return JSON.parse(await this.lsp.parse_manifest(text));
  }

  /** index one dep source file under its module NAME at a MOD PATH */
  async indexModAt(uri, pkg, modPath, src) {
    return JSON.parse(await this.lsp.index_mod_at(uri, pkg, modPath, src));
  }

  /**
   * re-inject the read-only host environment (replace-on-reinject —
   * the same lane {@link RutLsp.load}'s optional `env` rides, for
   * hosts that swap the capability after boot)
   * @param {HostEnv} env
   */
  async setEnv(env) {
    await this.lsp.set_env(env);
  }

  /**
   * reload the deps — the level-triggered door onto the same walk
   * `resolveDeps` runs eagerly: the walk DEFERS under the core's own
   * 200ms debounce window (armed through the env's optional
   * `wakeAfter` clock — plain `setTimeout` covers it) and COALESCES,
   * so a burst of reloads walks once over the freshest roots.
   *
   * The returned promise resolves with the `WalkOut` once the
   * deferred walk runs — the answer rides THIS call's own reply
   * channel, no push lane exists. A reload superseded by a later one
   * resolves `null` (merged: the LAST reload's promise carries the
   * world). No `wakeAfter` on the env ⇒ the walk runs eagerly
   * in-turn, exactly `resolveDeps`.
   *
   * @param {string[]} roots
   * @returns {Promise<WalkOut | null>}
   */
  async reloadDeps(roots) {
    return JSON.parse(await this.lsp.reload_deps(JSON.stringify(roots)));
  }

  /**
   * the READ-ONLY dep walk: one call, the whole walked world — each
   * root's `rut.lock` feeds the pin ledger, its `rut.jsonc` walks
   * (root modules, mod trees, path rows recursing, url rows mounting from
   * the global dep store when its meta vouches the pin). The answer
   * carries the refused url rows (`missing`); the mounted world lands
   * in the core's defs store, exactly like `indexFile`-indexed files.
   * @param {string[]} roots
   * @returns {Promise<WalkOut>}
   */
  async resolveDeps(roots) {
    return JSON.parse(await this.lsp.resolve_deps(JSON.stringify(roots)));
  }

  /**
   * THE PRIME DOOR — push resolved dep rows (fetched, hashed,
   * unzipped) into the face's store; the dep walk reads them through
   * the injected env, and the promise REJECTS on a bad row (see
   * `PrimedDep` in index.d.ts for the contract).
   *
   * @param {PrimedDep[]} rows
   * @returns {Promise<void>}
   */
  async primeDeps(rows) {
    await this.lsp.prime_deps(rows);
  }
}

/**
 * Decode the flat `SemanticTokens.data` wire array (5 u32s per token:
 * deltaLine, deltaStart, length, type-index, modifiers) into absolute
 * 0-based LSP positions. One decode, one truth — the editor overlay and
 * the headless smoke both ride this.
 *
 * @param {number[]} data the flat wire array
 * @returns {Array<{ line: number, start: number, length: number, type: number }>}
 */
export function decodeTokens(data) {
  const out = [];
  let line = 0;
  let char = 0;
  for (let i = 0; i + 4 < data.length; i += 5) {
    const deltaLine = data[i];
    line += deltaLine;
    char = deltaLine === 0 ? char + data[i + 1] : data[i + 1];
    out.push({ line, start: char, length: data[i + 2], type: data[i + 3] });
  }
  return out;
}

/**
 * Is this answer the error envelope (`{"error": …}`) rather than the
 * shape the caller asked for?
 *
 * @param {unknown} v
 * @returns {v is { error: string }}
 */
export function isEnvelope(v) {
  return typeof v === 'object' && v !== null && 'error' in v;
}
