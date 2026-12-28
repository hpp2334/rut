/**
 * rut-book.js — the book's ▶ Run buttons.
 *
 * Every ```rut fenced block whose text contains `offer function main`
 * gets a "▶ Run" button; clicking it compiles + runs the block in-browser on
 * the rut wasm engine (crates/rut-wasm's `RutEngine`, the same module
 * the demo playground ships) and renders the program's output lines,
 * compile diagnostics, or — when the artifact is missing/invalid — a
 * LOUD panel naming the exact build command. There is no silent
 * fallback: a run either answers with the engine's envelope or says,
 * loudly, how to build the artifact.
 *
 * Runnable blocks are also EDITABLE: the code itself is
 * contenteditable (plaintext-only where supported, with plain-text
 * paste + literal-newline Enter guards where not), ▶ Run always
 * compiles the text as it stands on click, and a "↺" control at the
 * block's top-left restores the book's original code. An "edited"
 * badge marks blocks that no longer match the book's text.
 *
 * Plain browser JS, zero dependencies. The engine module is the
 * wasm-bindgen no-modules build: wasm-pack stages TWO files beside the
 * page — wasm/rut-wasm.js (the glue; a classic script assigning the
 * `wasm_bindgen` global) and wasm/rut.wasm (the module). First click
 * injects the glue script, fetches the artifact bytes, and inits with
 * them (`wasm_bindgen(bytes)` — never the glue's URL fallback); every
 * call after that is `engine.compile(src)` / `engine.run(fuel, heap)`
 * answering the JSON envelope as a string; pending timers/host work resume
 * asynchronously through `engine.resume()` driven by `nextDeadline` and
 * `engine.set_wake(callback)` (the fixed provider-bearing packages ride
 * embedded in the outer module, not the CDN dep lane).
 *
 * The artifacts are fetched from wasm/ at the BOOK ROOT (not
 * committed; scripts/deploy.cjs --book builds and stages them, and the
 * lane copies the pair into the rendered book). The root-relative URL
 * comes from this script tag's own src — mdbook emits additional-js
 * with the page's correct "../theme/..." prefix, and this file always
 * lives one level under the root in theme/.
 */
(function () {
  "use strict";

  // the mechanism default is OFF (engine Limits::default() is uncapped);
  // THIS host explicitly opts into 10M fuel — freeze protection for the
  // editable blocks (a reader-typed infinite loop must trap, not hang
  // the tab), with no resume affordance here. The heap default (4 MiB)
  // mirrors the playground's.
  var DEFAULT_FUEL = 10000000;
  var DEFAULT_HEAP_BYTES = 4 * 1024 * 1024;

  // the exact commands every loud panel names (the repo's
  // no-silent-fallback law — the fix is always spelled out)
  var BUILD_CMD =
    "wasm-pack build crates/rut-wasm --target no-modules --out-dir pkg-book --release";
  var COPY_CMD =
    "node scripts/deploy.cjs --book (stages wasm/rut.wasm + wasm/rut-wasm.js into the rendered book)";

  // ---- the module singleton (loaded lazily on first click) ------------

  var enginePromise = null; // the one initialized RutEngine, shared
  var artifactError = null; // set once the artifact proves missing/invalid

  /** book-root wasm/<name>, derived from this script's own URL */
  function wasmUrl(name) {
    var src = null;
    if (document.currentScript && document.currentScript.src) {
      src = document.currentScript.src;
    } else {
      var el = document.querySelector('script[src*="rut-book"]');
      if (el) src = el.src;
    }
    if (src) return new URL("../wasm/" + name, src).href;
    // last resort: correct only for root-level pages — never silent,
    // the fetch failure surfaces in the loud panel with the fix
    return "wasm/" + name;
  }

  function fetchBytes(url) {
    return fetch(url).then(function (res) {
      if (!res.ok) throw new Error("fetch " + url + ": HTTP " + res.status);
      return res.arrayBuffer();
    });
  }

  /** inject the glue's classic script; it assigns the `wasm_bindgen`
      global (the no-modules build — the book has no module loader) */
  function loadGlue(url) {
    return new Promise(function (resolve, reject) {
      var s = document.createElement("script");
      s.src = url;
      s.onload = function () {
        if (typeof wasm_bindgen !== "function") {
          reject(new Error("wasm/rut-wasm.js loaded but defined no wasm_bindgen global"));
          return;
        }
        resolve();
      };
      s.onerror = function () {
        reject(new Error("failed to load " + url));
      };
      document.head.appendChild(s);
    });
  }

  /** the export surface is the contract — an invalid artifact is LOUD */
  function validate() {
    if (typeof wasm_bindgen.RutEngine !== "function") {
      throw new Error("invalid rut-wasm.js: no RutEngine class");
    }
  }

  function loadEngine() {
    if (artifactError) return Promise.reject(new Error(artifactError));
    if (enginePromise) return enginePromise;
    var glueUrl = wasmUrl("rut-wasm.js");
    var wasmAddr = wasmUrl("rut.wasm");
    enginePromise = loadGlue(glueUrl)
      .then(function () {
        validate();
        return fetchBytes(wasmAddr);
      })
      .then(function (bytes) {
        // explicit bytes — never the glue's URL fallback
        return wasm_bindgen(new Uint8Array(bytes));
      })
      .then(function () {
        var engine = new wasm_bindgen.RutEngine();
        engine.set_wake(wakeBridge);
        return engine;
      })
      .catch(function (err) {
        // poison the singleton: every button (this page's and later
        // clicks') shows the loud panel; a retry re-fetches
        artifactError =
          (err && err.message ? err.message : String(err)) +
          " — fetched " +
          wasmAddr;
        enginePromise = null;
        throw new Error(artifactError);
      });
    return enginePromise;
  }

  // ---- the engine calls (JSON envelope strings in, parsed here) ------

  function compileSrc(engine, src) {
    return JSON.parse(engine.compile(src));
  }

  function runEngine(engine) {
    return JSON.parse(
      engine.run(BigInt(DEFAULT_FUEL), BigInt(DEFAULT_HEAP_BYTES))
    );
  }

  function resumeEngine(engine) {
    return JSON.parse(engine.resume());
  }

  /** wake bridge: promise resolution only nudges this channel; the async
      run loop schedules a later resume — never synchronous reentry. */
  var wakeWaiters = [];
  var wakeNotified = false;
  var wakeBridge = function () {
    wakeNotified = true;
    var all = wakeWaiters.slice();
    wakeWaiters = [];
    for (var i = 0; i < all.length; i += 1) all[i](true);
  };
  function wakeReset() {
    wakeNotified = false;
    wakeWaiters = [];
  }
  function wakeWait(ms) {
    if (wakeNotified) {
      wakeNotified = false;
      return Promise.resolve(true);
    }
    return new Promise(function (resolve) {
      var done = false;
      var timer = null;
      function finish(v) {
        if (done) return;
        done = true;
        if (timer !== null) clearTimeout(timer);
        var at = wakeWaiters.indexOf(onWake);
        if (at >= 0) wakeWaiters.splice(at, 1);
        if (v) wakeNotified = false;
        resolve(v);
      }
      function onWake() { finish(true); }
      wakeWaiters.push(onWake);
      if (ms !== undefined) {
        timer = setTimeout(function () { finish(false); }, Math.max(0, ms));
      }
    });
  }
  async function waitPending(run) {
    if (run.nextDeadline === null || run.nextDeadline === undefined) {
      await wakeWait(50);
      return;
    }
    var target = BigInt(run.nextDeadline);
    for (;;) {
      var remaining = target - BigInt(Math.floor(Date.now()));
      if (remaining <= 0n) return;
      var slice = remaining > 50n ? 50 : Number(remaining);
      var woke = await wakeWait(slice);
      if (woke) return;
    }
  }

  // ---- DOM -----------------------------------------------------------

  /** the loud panel: the artifact is missing/invalid — name the fix */
  function loudPanel(out, why) {
    out.textContent = "";
    var panel = document.createElement("div");
    panel.className = "rut-run-loud";
    var head = document.createElement("div");
    head.className = "rut-run-loud-head";
    head.textContent = "rut.wasm is missing or invalid — the run buttons cannot work";
    var whyLine = document.createElement("div");
    whyLine.className = "rut-run-loud-why";
    whyLine.textContent = why || "";
    var fix = document.createElement("div");
    fix.className = "rut-run-loud-fix";
    fix.textContent = "Fix — build the artifact and copy it into docs/wasm/:";
    var cmd = document.createElement("code");
    cmd.textContent = BUILD_CMD + " && " + COPY_CMD;
    panel.appendChild(head);
    panel.appendChild(whyLine);
    panel.appendChild(fix);
    panel.appendChild(cmd);
    out.appendChild(panel);
  }

  function line(out, cls, text) {
    var el = document.createElement("div");
    el.className = cls;
    el.textContent = text; // verbatim — never interpreted
    out.appendChild(el);
    return el;
  }

  function renderEnvelope(out, run) {
    out.textContent = "";
    var lines = run.lines || [];
    lines.forEach(function (l) {
      line(out, "rut-run-line", l);
    });
    if (lines.length === 0) {
      line(out, "rut-run-muted", "(no output)");
    }
    if (run.pending) {
      line(out, "rut-run-muted", "pending — waiting for timer/host work…");
    }
    if (run.trap) {
      line(out, "rut-run-err", run.trap);
    }
    if (run.err) {
      line(out, "rut-run-err", "err: " + run.err);
    }
    if (!run.trap && !run.err && typeof run.fuelUsed === "string") {
      line(out, "rut-run-fuel", "fuel: " + run.fuelUsed);
    }
  }

  async function renderRun(engine, out, src) {
    wakeReset();
    if (typeof engine.abandon === "function") engine.abandon();
    var compiled = compileSrc(engine, src);

    // compile diagnostics first — the loud channel, the button stays usable
    if (compiled.diags && compiled.diags.length) {
      compiled.diags.forEach(function (d) {
        var msg = d.msg || "diagnostic";
        if (d.file) msg = d.file + ": " + msg;
        if (typeof d.start === "number" && typeof d.end === "number") {
          msg += "  ·  at " + d.start + "–" + d.end;
        }
        line(out, "rut-run-err", msg);
      });
      return;
    }
    if (!compiled.runnable) {
      line(out, "rut-run-err", compiled.error || "the engine emitted no program and no diagnostics");
      return;
    }

    var run = runEngine(engine);
    while (run.pending) {
      await waitPending(run);
      run = resumeEngine(engine);
    }
    renderEnvelope(out, run);
  }

  function wireButton(btn, pre, out, getSrc) {
    var inFlight = false;
    btn.addEventListener("click", function () {
      if (inFlight) return;
      var src = getSrc();
      if (!src || !src.trim()) {
        out.hidden = false;
        out.textContent = "";
        line(out, "rut-run-err", "nothing to run — the block is empty");
        return;
      }
      inFlight = true;
      btn.disabled = true;
      out.hidden = false;
      out.classList.add("rut-run-busy");
      out.textContent = "";
      line(out, "rut-run-muted", "▶ running…");

      var fail = function (err) {
        out.textContent = "";
        var why = err && err.message ? err.message : String(err);
        if (artifactError) {
          // the artifact lane is broken — the LOUD panel, everywhere
          loudPanel(out, why);
          controls.forEach(function (c) {
            c.out.hidden = false;
            c.out.classList.remove("rut-run-busy");
            c.out.textContent = "";
            loudPanel(c.out, why);
          });
        } else {
          line(out, "rut-run-err", why);
        }
      };

      loadEngine()
        .then(function (engine) {
          out.textContent = "";
          return renderRun(engine, out, src);
        })
        .catch(fail)
        .then(function () {
          inFlight = false;
          btn.disabled = false;
          out.classList.remove("rut-run-busy");
        });
    });
  }

  // the page's wired controls — the loud-panel path paints all of them
  var controls = [];

  /** the live source of an editable block: rendered text, nbsp cleaned */
  function srcOf(code) {
    var t = code.innerText !== undefined ? code.innerText : code.textContent;
    return String(t).replace(/\u00a0/g, " ").replace(/\r/g, "");
  }

  /**
   * Make a runnable block's code editable. plaintext-only is the clean
   * mode (plain-text paste, literal \n on Enter, no rich DOM); where the
   * browser does not support it we fall back to contenteditable=true and
   * enforce the same two invariants by hand. Every input re-marks the
   * block edited/unedited against the book's original text.
   */
  function makeEditable(code, pre, originalText) {
    var plain = false;
    try {
      code.contentEditable = "plaintext-only";
      plain = code.contentEditable === "plaintext-only";
    } catch (e) {
      plain = false;
    }
    if (!plain) {
      code.contentEditable = "true";
      code.addEventListener("paste", function (ev) {
        ev.preventDefault();
        var text = ev.clipboardData ? ev.clipboardData.getData("text/plain") : "";
        document.execCommand("insertText", false, text);
      });
      code.addEventListener("keydown", function (ev) {
        if (ev.key === "Enter") {
          ev.preventDefault();
          document.execCommand("insertText", false, "\n");
        }
      });
    }
    code.spellcheck = false;
    code.addEventListener("input", function () {
      pre.classList.toggle("rut-run-edited", srcOf(code) !== originalText);
    });
  }

  function makeRunBlock(code) {
    var pre = code.parentElement;
    if (!pre || pre.tagName !== "PRE") return;
    var src = code.textContent;
    if (src.indexOf("offer function main") === -1) return; // not a whole program

    pre.classList.add("rut-run");

    var originalHtml = code.innerHTML;
    var originalText = srcOf(code);
    makeEditable(code, pre, originalText);

    var btn = document.createElement("button");
    btn.type = "button";
    btn.className = "rut-run-btn";
    btn.textContent = "▶ Run";
    pre.appendChild(btn);

    // ↺ restores the book's original code (innerHTML brings the baked
    // highlight spans back); the edited badge leaves with it
    var reset = document.createElement("button");
    reset.type = "button";
    reset.className = "rut-run-reset";
    reset.title = "restore the book's original code";
    reset.textContent = "↺";
    reset.addEventListener("click", function () {
      code.innerHTML = originalHtml;
      pre.classList.remove("rut-run-edited");
    });
    pre.appendChild(reset);

    var out = document.createElement("div");
    out.className = "rut-run-out";
    out.hidden = true;
    pre.insertAdjacentElement("afterend", out);

    controls.push({ btn: btn, out: out });
    wireButton(btn, pre, out, function () {
      return srcOf(code);
    });
  }

  function init() {
    var blocks = document.querySelectorAll("pre > code.language-rut");
    for (var i = 0; i < blocks.length; i += 1) makeRunBlock(blocks[i]);
  }

  if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", init);
  } else {
    init();
  }
})();
