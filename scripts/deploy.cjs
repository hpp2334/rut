#!/usr/bin/env node
/**
 * Deploy to Cloudflare Pages. Two targets, one script:
 *
 *   demo (default)   demo/dist/    → playground.rut.hpp2334.com
 *   book (--book)    docs/book/    → rut.hpp2334.com
 *
 *   The book target is the single English edition: the rendered,
 *   baked, wasm-staged docs/book/ IS the upload dir — there is no
 *   assembly step and no second edition.
 *
 * Each target is a Pages project with its custom domain attached
 * (Dashboard → Workers & Pages → <project> → Custom domains; the first
 * deploy creates the project, the domain attachment is a one-time
 * dashboard step that drops a CNAME into the zone — the hpp2334.com
 * zone is on Cloudflare, so the apex name for the book flattens
 * automatically).
 *
 * Usage:
 *   node scripts/deploy.cjs [--book] [options]
 *
 * Options:
 *   --book            ship the docs book (mdbook) instead of the demo.
 *                     Builds the single English edition loud-fail:
 *                     `mdbook build docs`. The lane also builds the ▶
 *                     Run buttons' wasm artifact: `rustup target add
 *                     wasm32-unknown-unknown` (preflight) + `wasm-pack
 *                     build crates/rut-wasm --target no-modules
 *                     --out-dir pkg-book --release`, staged to
 *                     docs/wasm/rut.wasm + rut-wasm.js (gitignored
 *                     build output; the build is skipped only when
 *                     --no-build is passed AND the staged pair already
 *                     exists), then copied post-build into the rendered
 *                     book — mdbook 0.5 dropped `additional-resources`,
 *                     so the lane does that copy itself (the buttons
 *                     fetch wasm/rut.wasm relative to the page). The
 *                     post-build step also bakes static highlight
 *                     spans (bake-book.mjs). docs/book/ is the upload
 *                     dir.
 *   --no-build        skip the build step (deploy the existing dist/).
 *                     Book lane: reuses existing docs/book (still bakes
 *                     + stages wasm); missing book → loud death with
 *                     the build command.
 *   --project <name>  Pages project name        (env RUT_PAGES_PROJECT, default rut-playground / rut-book)
 *   --branch <name>   branch to deploy as       (env RUT_PAGES_BRANCH,   default: current git branch, else main)
 *   --dist <dir>      directory to upload       (env RUT_PAGES_DIST,     default demo/dist / docs/book)
 *   --dry-run         build, print the deploy command, upload nothing
 *   -h, --help
 *
 * The branch the Pages project treats as PRODUCTION (and thus what the
 * custom domain serves) defaults to `main`; override with
 * RUT_PAGES_PRODUCTION_BRANCH.
 *
 * Auth (either):
 *   CLOUDFLARE_API_TOKEN (+ CLOUDFLARE_ACCOUNT_ID when the token sees
 *   multiple accounts) — the non-interactive/CI path, or
 *   `npx wrangler login` once — the interactive OAuth path.
 *
 * Deploys from the Pages project's PRODUCTION branch (usually `main`)
 * go live on the custom domain; any other branch lands as a preview
 * deployment at <hash>.<project>.pages.dev.
 */
"use strict";

const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");

const ROOT = path.resolve(__dirname, "..");
const DEMO = path.join(ROOT, "demo");
// the book lane: the rendered book IS the upload dir
const DOCS = path.join(ROOT, "docs");
const BOOK_ROOT = path.join(DOCS, "book");

// ---------------------------------------------------------------------------
// output helpers (the repo's loud-fail culture: say what runs, die loudly)
// ---------------------------------------------------------------------------

const color = process.stdout.isTTY && !process.env.NO_COLOR;
const paint = (code, s) => (color ? `\x1b[${code}m${s}\x1b[0m` : s);
const bold = (s) => paint(1, s);
const dim = (s) => paint(2, s);
const green = (s) => paint(32, s);
const red = (s) => paint(31, s);

const info = (s) => console.log(`${bold("deploy:")} ${s}`);
const ok = (s) => info(green(s));
const die = (s) => {
  info(red(`FAIL — ${s}`));
  process.exit(1);
};

const usage = () => {
  console.log(`usage: node scripts/deploy.cjs [--book] [--no-build] [--project <name>] [--branch <name>] [--dist <dir>] [--dry-run]`);
};

// ---------------------------------------------------------------------------
// args
// ---------------------------------------------------------------------------

const argv = process.argv.slice(2);
if (argv.includes("-h") || argv.includes("--help")) {
  usage();
  process.exit(0);
}

function takeValue(flag) {
  const i = argv.indexOf(flag);
  if (i === -1) return null;
  const v = argv[i + 1];
  if (!v || v.startsWith("--")) die(`${flag} needs a value`);
  argv.splice(i, 2);
  return v;
}

// which thing ships: the demo playground (default) or the docs book
const book = argv.includes("--book");

const doBuild = !argv.includes("--no-build");
const dryRun = argv.includes("--dry-run");
const defaultProject = book ? "rut-book" : "rut-playground";
const defaultDist = book ? "docs/book" : "demo/dist";
const project = takeValue("--project") ?? process.env.RUT_PAGES_PROJECT ?? defaultProject;
const dist = path.resolve(ROOT, takeValue("--dist") ?? process.env.RUT_PAGES_DIST ?? defaultDist);
const branch = takeValue("--branch") ?? process.env.RUT_PAGES_BRANCH ?? gitBranch() ?? "main";
// which branch the Pages project serves the custom domain from
// (this repo deploys from `main`; the Pages projects' production
// branch must be set to main to match — override here if that changes)
const productionBranch = process.env.RUT_PAGES_PRODUCTION_BRANCH ?? "main";
const isProduction = branch === productionBranch;

function gitBranch() {
  const r = spawnSync("git", ["rev-parse", "--abbrev-ref", "HEAD"], { cwd: ROOT, encoding: "utf8" });
  const name = r.status === 0 ? r.stdout.trim() : "";
  return name && name !== "HEAD" ? name : null;
}

const unknown = argv.filter(
  (a) => a.startsWith("-") && a !== "--no-build" && a !== "--dry-run" && a !== "--book"
);
if (unknown.length) {
  usage();
  die(`unknown option(s): ${unknown.join(" ")}`);
}

// ---------------------------------------------------------------------------
// 1. build what ships
//    - demo: preflight-wasm runs inside `npm run build` and fails loudly
//      with the exact build:wasm command when artifacts are missing
//    - book: mdbook renders docs/src into docs/book, then the lane
//      bakes highlight spans and stages the run-button wasm pair
//      into it — docs/book/ itself is what uploads
// ---------------------------------------------------------------------------

// The book's highlighter is a committed BYTE-COPY of the generated
// register.js (docs/book.toml wires docs/theme/rut-highlight.js; see
// integrations/rut-highlightjs/README.md). Drift here ships a stale
// grammar to every book page, so the gate runs for the WHOLE book lane
// — build, --no-build, and --dry-run alike. Pure fs check.
if (book) {
  const grammarSrc = path.join(ROOT, "integrations", "rut-highlightjs", "register.js");
  const grammarCopy = path.join(ROOT, "docs", "theme", "rut-highlight.js");
  if (
    !fs.existsSync(grammarSrc) ||
    !fs.existsSync(grammarCopy) ||
    !fs.readFileSync(grammarSrc).equals(fs.readFileSync(grammarCopy))
  ) {
    die(
      "docs/theme/rut-highlight.js is not byte-identical to integrations/rut-highlightjs/register.js — " +
        "regen and copy: `cd integrations/rut-highlightjs && node scripts/build.mjs && " +
        "cp register.js ../../docs/theme/rut-highlight.js`"
    );
  }
}

if (!doBuild) {
  info(dim("skipping build (--no-build)"));
} else if (book) {
  // ---- the book lane: artifacts, then the rendered book --------------

  // (a) wasm preflight — the run buttons' artifact target. Die loudly
  //     naming the exact command (the repo's no-silent-fallback law).
  const haveTarget = spawnSync("rustup", ["target", "list", "--installed"], {
    encoding: "utf8",
  });
  const installed =
    haveTarget.status === 0 ? haveTarget.stdout.split(/\s+/) : [];
  if (!installed.includes("wasm32-unknown-unknown")) {
    info(dim("adding the wasm32 target — rustup target add wasm32-unknown-unknown"));
    if (!dryRun) {
      const add = spawnSync(
        "rustup",
        ["target", "add", "wasm32-unknown-unknown"],
        { stdio: "inherit" }
      );
      if (add.status !== 0)
        die(
          "`rustup target add wasm32-unknown-unknown` failed (exit " +
            (add.status ?? "?") + ") — install rustup and retry"
        );
    }
  }

  // (b) build crates/rut-wasm (wasm-pack, no-modules: the book's
  //     classic-script page has no module loader — the glue assigns the
  //     `wasm_bindgen` global) and stage BOTH files. docs/wasm/ is
  //     gitignored build output, so --no-build only skips this when the
  //     staged pair is already there; a missing artifact is built even
  //     under --no-build (the sanity check below refuses a book whose
  //     run buttons would 404).
  const artifact = path.join(ROOT, "docs", "wasm", "rut.wasm");
  const glue = path.join(ROOT, "docs", "wasm", "rut-wasm.js");
  const skipWasmBuild = !doBuild && fs.existsSync(artifact) && fs.existsSync(glue);
  if (skipWasmBuild) {
    info(
      dim("skipping the wasm build (--no-build) — docs/wasm/rut.wasm + rut-wasm.js present")
    );
  } else {
    if (!doBuild)
      info(
        dim("docs/wasm/ missing the artifact pair — building it despite --no-build (the artifacts are not committed)")
      );
    const havePack = spawnSync("wasm-pack", ["--version"], { encoding: "utf8" });
    if (havePack.error?.code === "ENOENT") {
      die(
        "wasm-pack not found — install it with `cargo install wasm-pack --locked` " +
          "(or the installer at rustwasm.github.io/wasm-pack/installer)"
      );
    }
    info(
      dim(
        "building the run-button artifact — wasm-pack build crates/rut-wasm --target no-modules --out-dir pkg-book --release"
      )
    );
    // ALWAYS built — --dry-run only skips the upload. The sanity gate
    // below requires the run-button pair, so a dry-run that skipped the
    // build would only pass against a stale staged artifact.
    {
      const built = spawnSync(
        "wasm-pack",
        [
          "build",
          "crates/rut-wasm",
          "--target",
          "no-modules",
          "--out-dir",
          "pkg-book",
          "--release",
        ],
        { cwd: ROOT, stdio: "inherit" }
      );
      if (built.status !== 0)
        die(
          "`wasm-pack build crates/rut-wasm --target no-modules --out-dir pkg-book --release` failed " +
            "(exit " + (built.status ?? "?") + ") — run it directly for the full error"
        );
      const fromWasm = path.join(ROOT, "crates", "rut-wasm", "pkg-book", "rut_wasm_bg.wasm");
      const fromGlue = path.join(ROOT, "crates", "rut-wasm", "pkg-book", "rut_wasm.js");
      if (!fs.existsSync(fromWasm))
        die(
          "wasm-pack produced no crates/rut-wasm/pkg-book/rut_wasm_bg.wasm — " +
            "check crates/rut-wasm's crate-type"
        );
      if (!fs.existsSync(fromGlue))
        die(
          "wasm-pack produced no crates/rut-wasm/pkg-book/rut_wasm.js — " +
            "check crates/rut-wasm's crate-type"
        );
      fs.mkdirSync(path.join(ROOT, "docs", "wasm"), { recursive: true });
      fs.copyFileSync(fromWasm, artifact);
      fs.copyFileSync(fromGlue, glue);
    }
  }

  // (c) render the English edition.
  const v = spawnSync("mdbook", ["--version"], { encoding: "utf8" });
  if (v.error?.code === "ENOENT") {
    die("mdbook not found — install it with `cargo install mdbook --locked`");
  }
  info(dim(`building docs/ — mdbook build docs (${(v.stdout || "").trim()})`));
  // ALWAYS built — under --dry-run too: the lane's promise is that
  // docs/book/ holds REAL renders (a stale gitignored docs/book/ would
  // silently pass the sanity gates against pages that no longer exist
  // in the source).
  const r = spawnSync("mdbook", ["build", "docs"], { cwd: ROOT, stdio: "inherit" });
  if (r.status !== 0) die(`book build failed (exit ${r.status ?? "?"})`);
} else {
  info(dim("building demo/ — npm run build"));
  if (!dryRun) {
    const r = spawnSync("npm", ["run", "build"], { cwd: DEMO, stdio: "inherit", shell: process.platform === "win32" });
    if (r.status !== 0) die(`demo build failed (exit ${r.status ?? "?"})`);
  }
}

// ---------------------------------------------------------------------------
// 1.5 book post-build: bake spans + stage the wasm artifact into the
//     rendered book — docs/book/ IS the upload dir, there is no
//     assembly step. mdbook 0.5 dropped
//     output.html.additional-resources — verified, the build refuses
//     the key — so the lane does the copies itself; every step is
//     idempotent and also self-heals a --no-build deploy. The run
//     buttons fetch wasm/rut.wasm relative to the page, so the book
//     root carries the artifact.
// ---------------------------------------------------------------------------

if (book) {
  const artifact = path.join(ROOT, "docs", "wasm", "rut.wasm");
  const glue = path.join(ROOT, "docs", "wasm", "rut-wasm.js");
  const bake = path.join(
    ROOT,
    "integrations",
    "rut-highlightjs",
    "scripts",
    "bake-book.mjs"
  );

  if (!fs.existsSync(path.join(BOOK_ROOT, "index.html"))) {
    die(
      `${BOOK_ROOT} does not exist or is not a rendered book${doBuild ? "" : " (--no-build)"}` +
        `${dryRun ? " (this dry-run skipped the build step)" : ""} — ` +
        `build it first: \`node scripts/deploy.cjs --book\``
    );
  }

  // (a) bake the static highlight spans into the rendered book
  //     (skipped under --dry-run, like the rest of the build work;
  //     the wasm staging below still runs)
  if (!dryRun && fs.existsSync(bake)) {
    info(dim(`baking static highlight spans — node integrations/rut-highlightjs/scripts/bake-book.mjs ${path.relative(ROOT, BOOK_ROOT)}`));
    const bk = spawnSync("node", [bake, BOOK_ROOT], { cwd: ROOT, stdio: "inherit" });
    if (bk.status !== 0)
      die(`bake-book failed (exit ${bk.status ?? "?"}) — run \`node ${path.relative(ROOT, bake)} ${BOOK_ROOT}\` directly`);
  }

  // (b) stage the run-button artifact into the rendered book. Runs
  //     under --dry-run too: staging is local, only the upload is
  //     dry — that is what makes `--book --dry-run` a real gate.
  if (!fs.existsSync(artifact) || !fs.existsSync(glue)) {
    die(
      "docs/wasm/ is missing the run-button pair (rut.wasm + rut-wasm.js) — run " +
        "`wasm-pack build crates/rut-wasm --target no-modules --out-dir pkg-book --release` and " +
        "copy crates/rut-wasm/pkg-book/{rut_wasm_bg.wasm,rut_wasm.js} to docs/wasm/ as rut.wasm/rut-wasm.js"
    );
  }
  fs.mkdirSync(path.join(BOOK_ROOT, "wasm"), { recursive: true });
  fs.copyFileSync(artifact, path.join(BOOK_ROOT, "wasm", "rut.wasm"));
  fs.copyFileSync(glue, path.join(BOOK_ROOT, "wasm", "rut-wasm.js"));

  // ---------------------------------------------------------------------------
  // 2. sanity-check what we are about to ship:
  //    index.html (the redirect to the intro), the run buttons'
  //    artifact, and a real rendered book (a bare index.html alone
  //    would mean an empty build slipped through)
  // ---------------------------------------------------------------------------

  const htmls = fs.existsSync(dist)
    ? fs
        .readdirSync(dist, { recursive: true })
        .filter((f) => String(f).endsWith(".html"))
    : [];
  if (!fs.existsSync(path.join(dist, "index.html")) || htmls.length < 10) {
    die(
      `${dist} does not look like a rendered book (${htmls.length} html files) — ` +
        `build it (\`node scripts/deploy.cjs --book\`)`
    );
  }
  // the run buttons' artifact ships with the book — a missing one
  // would 404 on every ▶ Run click (the buttons show the loud build
  // panel, but a deploy that knowingly ships it is a broken deploy)
  for (const f of ["rut.wasm", "rut-wasm.js"]) {
    if (!fs.existsSync(path.join(dist, "wasm", f))) {
      die(
        `${dist} is missing wasm/${f} (the ▶ Run buttons would 404) — build the artifact ` +
          `with \`wasm-pack build crates/rut-wasm --target no-modules --out-dir pkg-book --release\`, then ` +
          `\`node scripts/deploy.cjs --book\` (the lane copies the pair into the book)`
      );
    }
  }
  ok(
    `book ready: ${dist} — ${htmls.length} pages, wasm/rut.wasm — ` +
      `${isProduction ? bold("PRODUCTION") : `preview ${bold(branch)}`}`
  );
} else {
  const need = ["index.html", "main.js", "rut.wasm", "rut-lsp.wasm"];
  const missing = need.filter((f) => !fs.existsSync(path.join(dist, f)));
  if (missing.length) {
    die(
      `${dist} is missing ${missing.join(", ")} — run ` +
        `\`cd demo && npm run build\` (wasm artifacts come from \`npm run build:wasm\`)`
    );
  }
  ok(`dist ready: ${dist} — ${isProduction ? bold("PRODUCTION") : `preview ${bold(branch)}`}`);
}

// ---------------------------------------------------------------------------
// 3. wrangler pages deploy
// ---------------------------------------------------------------------------

// --commit-dirty=true: deploying a dirty worktree is normal here; without
// the flag wrangler prompts interactively and hangs a CI run.
const args = [
  "--yes",
  "wrangler",
  "pages",
  "deploy",
  dist,
  "--project-name",
  project,
  "--branch",
  branch,
  "--commit-dirty=true",
];

info(dim(`npx ${args.join(" ")}${dryRun ? "  (dry-run: skipped)" : ""}`));

if (dryRun) {
  ok("dry-run complete — nothing uploaded");
  process.exit(0);
}

const r = spawnSync("npx", args, {
  cwd: ROOT,
  stdio: "inherit",
  shell: process.platform === "win32",
  env: process.env, // CLOUDFLARE_API_TOKEN / CLOUDFLARE_ACCOUNT_ID pass through
});

if (r.error?.code === "ENOENT") die("npx not found — install Node.js (https://nodejs.org)");
if (r.status !== 0) die(`wrangler deploy failed (exit ${r.status ?? "?"})`);

// ---------------------------------------------------------------------------
// 4. what just shipped, and where to look
// ---------------------------------------------------------------------------

const domain = book ? "rut.hpp2334.com" : "playground.rut.hpp2334.com";
const what = book ? "docs/book" : "demo/dist";

ok(`deployed ${what} → Cloudflare Pages project ${bold(project)} (branch ${bold(branch)})`);
console.log(`
  ${bold(isProduction ? "production" : "preview")} deployment — see the URL wrangler printed above.

  Custom domain: ${bold(domain)} serves the PRODUCTION
  branch (${bold(productionBranch)}) of this project. If the domain is not
  attached yet (one-time):
    Dashboard → Workers & Pages → ${project} → Custom domains → Set up a
    custom domain → ${domain} (Cloudflare adds the CNAME${book ? ", flattened at the apex" : ""}).

  Re-deploy without rebuilding:  node scripts/deploy.cjs ${book ? "--book " : ""}--no-build
`);
