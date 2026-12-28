/**
 * Test-only browser harness page (`/e2e.html`) exposing
 * `window.__rutE2E`; not imported by the normal App UI. Drives the same
 * Runner / RutEngine path as the page: compile/run/pending/resume,
 * mount_package, set_capabilities, abandon, fuel traps, timers and
 * provider failures.
 */
import { Runner } from "../runner";
import type {
  AbandonResult,
  CapabilityResult,
  CompileResult,
  MountResult,
  RunResult,
} from "../wasm/rut-api";

interface RunAndDrive {
  compile: CompileResult;
  first: RunResult;
  final: RunResult;
}

interface E2EHarness {
  ready: Promise<boolean>;
  compile(src: string): Promise<CompileResult>;
  run(fuel?: number, heapBytes?: number): Promise<RunResult>;
  resume(): Promise<RunResult>;
  drivePending(first: RunResult): Promise<RunResult>;
  runAndDrive(src: string, fuel?: number, heapBytes?: number): Promise<RunAndDrive>;
  abandon(): Promise<AbandonResult>;
  mountUrl(url: string): Promise<MountResult>;
  mountInvalid(): Promise<MountResult>;
  setCapabilities(grants: string[] | string): Promise<CapabilityResult>;
  status(): Promise<string>;
}

async function fetchBytes(url: string): Promise<Uint8Array> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`fetch ${url}: HTTP ${res.status}`);
  return new Uint8Array(await res.arrayBuffer());
}

let runner: Runner | null = null;
const ready: Promise<boolean> = Runner.boot().then((r) => {
  runner = r;
  const status = document.getElementById("rut-e2e-status");
  if (status) {
    status.textContent = r.state.mode === "wasm" ? "ready" : r.state.banner;
  }
  if (!r.isLive) throw new Error(r.state.banner);
  return true;
});

function live(): Runner {
  if (!runner || !runner.isLive) throw new Error("harness not ready");
  return runner;
}

const harness: E2EHarness = {
  ready,
  async compile(src) {
    await ready;
    return live().compile(src);
  },
  async run(fuel = 0, heapBytes = 4 * 1024 * 1024) {
    await ready;
    return live().run({ fuel, heapBytes });
  },
  async resume() {
    await ready;
    return live().resume();
  },
  async drivePending(first) {
    await ready;
    return live().drivePending(first);
  },
  async runAndDrive(src, fuel = 0, heapBytes = 4 * 1024 * 1024) {
    await ready;
    const r = live();
    const compile = r.compile(src);
    if (!compile.runnable) {
      const first: RunResult = {
        lines: [],
        trap: "NotRunnable",
        err: null,
        fuelUsed: "0",
        heapBytes: "0",
        pending: false,
        nextDeadline: null,
      };
      return { compile, first, final: first };
    }
    const first = r.run({ fuel, heapBytes });
    const final = await r.drivePending(first);
    return { compile, first, final };
  },
  async abandon() {
    await ready;
    return live().abandon();
  },
  async mountUrl(url) {
    await ready;
    const bytes = await fetchBytes(url);
    return live().mountPackage(bytes);
  },
  async mountInvalid() {
    await ready;
    return live().mountPackage(new Uint8Array([0, 1, 2, 3]));
  },
  async setCapabilities(grants) {
    await ready;
    return live().setCapabilities(grants);
  },
  async status() {
    await ready;
    return live().state.banner;
  },
};

declare global {
  interface Window {
    __rutE2E?: E2EHarness;
  }
}

window.__rutE2E = harness;
