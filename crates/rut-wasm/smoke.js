// smoke: pinned envelope + browser engine laws through the wasm-bindgen
// glue (the same outer module the demo playground bundles). Run after
//   wasm-pack build crates/rut-wasm --target web --release
//   node crates/rut-wasm/smoke.js            (from the repo root)
const fs = require("fs");
const path = require("path");

const PKG = path.join(__dirname, "pkg");

function expect(cond, label, detail) {
  if (!cond) throw new Error(`${label}${detail ? `: ${detail}` : ""}`);
}

function parse(s) {
  return JSON.parse(s);
}

(async () => {
  const bytes = fs.readFileSync(path.join(PKG, "rut_wasm_bg.wasm"));
  const glue = await import(
    "file://" + path.join(PKG, "rut_wasm.js").replaceAll("\\", "/")
  );
  await glue.default({ module_or_path: bytes });
  const engine = new glue.RutEngine();

  let wake = () => {};
  engine.set_wake(() => wake());

  const hello = `import { Logger } from "ink";
offer function main() {
    let log = Logger::new("case");
    log.info("hi rut!");
}
`;
  const compiled = parse(engine.compile(hello));
  expect(
    JSON.stringify(Object.keys(compiled).sort()) ===
      JSON.stringify(["ast", "diags", "dump", "error", "runnable"].sort()),
    "compile result keys",
    JSON.stringify(Object.keys(compiled))
  );
  expect(compiled.diags.length === 0 && compiled.runnable, "compile clean", JSON.stringify(compiled));
  expect(compiled.error === null && compiled.ast !== null, "compile ast/error fields");
  expect(compiled.dump.startsWith("wasm:"), "structured dump", compiled.dump);

  const run = parse(engine.run(0n, 4n * 1024n * 1024n));
  expect(
    JSON.stringify(Object.keys(run).sort()) ===
      JSON.stringify(["err", "fuelUsed", "heapBytes", "lines", "nextDeadline", "pending", "trap"].sort()),
    "run result keys",
    JSON.stringify(Object.keys(run))
  );
  expect(JSON.stringify(run.lines) === '["hi rut!"]', "line capture", JSON.stringify(run));
  expect(run.trap === null && run.err === null && run.pending === false, "clean run", JSON.stringify(run));
  expect(typeof run.fuelUsed === "string" && /^[0-9]+$/.test(run.fuelUsed), "fuelUsed string", run.fuelUsed);
  expect(typeof run.heapBytes === "string" && /^[0-9]+$/.test(run.heapBytes), "heapBytes string", run.heapBytes);

  // fresh run resets the session; a timer parks pending and resume finishes
  const timer = `import { launch_future, sleep } from "builtin";
import { Logger } from "ink";
async function tick(log: Logger) {
    await sleep(25);
    log.info("tick");
}
offer function main() {
    let log = Logger::new("timer");
    launch_future(tick(log));
}
`;
  expect(parse(engine.compile(timer)).runnable, "timer compile");
  const first = parse(engine.run(0n, 0n));
  expect(first.pending === true, "timer pending", JSON.stringify(first));
  expect(typeof first.nextDeadline === "string", "timer nextDeadline", JSON.stringify(first));
  let awakened = false;
  wake = () => {
    awakened = true;
  };
  await new Promise((r) => setTimeout(r, 50));
  let res = parse(engine.resume());
  for (let i = 0; i < 10 && res.pending; i++) {
    res = parse(engine.resume());
  }
  expect(!res.pending && res.trap === null, "resume completes timer", JSON.stringify(res));
  expect(JSON.stringify(res.lines) === '["tick"]', "timer line", JSON.stringify(res));

  // fuel trap is terminal; fresh run resets fuelUsed to 0 first
  const loop = `import { Logger } from "ink";
offer function main() {
    let log = Logger::new("fuel");
    let i = 0;
    while (i < 100000) { i += 1; }
    log.info("done");
}
`;
  expect(parse(engine.compile(loop)).runnable, "loop compile");
  const trapped = parse(engine.run(5n, 0n));
  expect(trapped.trap === "OutOfFuel" && trapped.pending === false, "fuel trap", JSON.stringify(trapped));
  const fresh = parse(engine.run(0n, 0n));
  expect(fresh.trap === null && JSON.stringify(fresh.lines) === '["done"]', "fresh run after trap", JSON.stringify(fresh));

  // pending session can be abandoned; next resume is idle
  expect(parse(engine.compile(timer)).runnable, "timer recompile");
  expect(parse(engine.run(0n, 0n)).pending === true, "timer re-pending");
  const ab = parse(engine.abandon());
  expect(ab.ok === true && ab.trap === null, "abandon", JSON.stringify(ab));
  const idle = parse(engine.resume());
  expect(
    idle.fuelUsed === "0" && idle.pending === false && idle.trap === null && idle.lines.length === 0,
    "resume after abandon is idle",
    JSON.stringify(idle)
  );

  // capability grants: denial invalidates compile and rejects recompile
  expect(parse(engine.set_capabilities('["browser:console","browser:fetch"]')).ok, "default grants");
  expect(parse(engine.compile(hello)).runnable, "compile under default grants");
  expect(parse(engine.set_capabilities("[]")).ok, "set empty grants");
  const notRunnable = parse(engine.run(0n, 0n));
  expect(notRunnable.trap === "NotRunnable", "compile invalidated", JSON.stringify(notRunnable));
  const denied = parse(engine.compile(hello));
  expect(denied.runnable === false && denied.error !== null, "capability denial compile", JSON.stringify(denied));
  expect(parse(engine.set_capabilities('["browser:console","browser:fetch"]')).ok, "restore grants");
  expect(parse(engine.compile(hello)).runnable, "recompile after restore");

  // mount_package accepts source zips (pure-rut flow) and rejects garbage
  const bad = parse(engine.mount_package(new Uint8Array([1, 2, 3])));
  expect(bad.ok === false && bad.package === null && bad.error !== null, "bad mount", JSON.stringify(bad));

  console.log("rut-wasm smoke: ALL CHECKS PASSED", { awakened });
})().catch((err) => {
  console.error(err);
  process.exit(1);
});
