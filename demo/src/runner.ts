/**
 * RutApi resolution — THE RUNNER LAW: the page runs REAL wasm or it shows
 * the error. There is no preview fallback. A missing/failing `rut.wasm`
 * boots the page into `mode: "error"` naming `npm run build:wasm`.
 *
 * The wasm module is the rut-wasm crate's `RutEngine` class over
 * wasm-bindgen: the glue is bundled here, the exported wasm bytes are
 * fetched and handed to the glue's init. The engine methods are
 * synchronous JSON-envelope calls (`compile`, `run(fuel, heapBytes)`,
 * `resume()`, `abandon()`, `mount_package`, `set_capabilities`,
 * `set_wake`). Pending timer/host work is driven asynchronously by this
 * runner via `nextDeadline` + `set_wake` (never synchronous reentry).
 */

import init, { RutEngine } from "../../crates/rut-wasm/pkg/rut_wasm.js";
import type {
  AbandonResult,
  Budget,
  CapabilityResult,
  CompileResult,
  MountResult,
  RutApi,
  RunResult,
} from "./wasm/rut-api";

export interface RunnerState {
  mode: "wasm" | "error";
  banner: string;
}

/** the exact command the error panel and every loud failure name */
export const BUILD_WASM_COMMAND = "npm run build:wasm";

function toBigUint(n: number): bigint {
  return BigInt(Math.max(0, Math.floor(n)));
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

/** JS wake + timer scheduling channel: the engine's wake callback only
 * flips this channel; the async loop schedules a later `resume`. */
class WakeChannel {
  private notified = false;
  private resolvers = new Set<(notified: boolean) => void>();

  notify(): void {
    this.notified = true;
    const all = [...this.resolvers];
    this.resolvers.clear();
    for (const resolve of all) resolve(true);
  }

  reset(): void {
    this.notified = false;
    this.resolvers.clear();
  }

  /** Wait until notified (true) or the timeout elapses (false). */
  wait(ms?: number): Promise<boolean> {
    if (this.notified) {
      this.notified = false;
      return Promise.resolve(true);
    }
    return new Promise((resolve) => {
      let timer: ReturnType<typeof setTimeout> | null = null;
      const done = (notified: boolean) => {
        if (timer !== null) clearTimeout(timer);
        this.resolvers.delete(done);
        if (notified) this.notified = false;
        resolve(notified);
      };
      this.resolvers.add(done);
      if (ms !== undefined) {
        timer = setTimeout(() => done(false), Math.max(0, ms));
      }
    });
  }
}

class WasmApi implements RutApi {
  private engine: RutEngine;

  constructor(engine: RutEngine) {
    this.engine = engine;
  }

  compile(src: string): CompileResult {
    return JSON.parse(this.engine.compile(src)) as CompileResult;
  }

  compileManifest(src: string, manifest: string): CompileResult {
    return JSON.parse(this.engine.compile_manifest(src, manifest)) as CompileResult;
  }

  mountPackage(zip: Uint8Array): MountResult {
    return JSON.parse(this.engine.mount_package(zip)) as MountResult;
  }

  setCapabilities(grantsJson: string): CapabilityResult {
    return JSON.parse(this.engine.set_capabilities(grantsJson)) as CapabilityResult;
  }

  setWake(callback: (() => void) | null): void {
    this.engine.set_wake(callback);
  }

  run(budget: Budget): RunResult {
    return JSON.parse(
      this.engine.run(toBigUint(budget.fuel), toBigUint(budget.heapBytes)),
    ) as RunResult;
  }

  resume(): RunResult {
    return JSON.parse(this.engine.resume()) as RunResult;
  }

  abandon(): AbandonResult {
    return JSON.parse(this.engine.abandon()) as AbandonResult;
  }
}

/** the browser byte source: same-origin fetch of the shipped artifact */
async function fetchBytes(url: string): Promise<ArrayBuffer> {
  const res = await fetch(url);
  if (!res.ok) throw new Error(`fetch ${url}: HTTP ${res.status}`);
  return res.arrayBuffer();
}

export class Runner {
  readonly state: RunnerState;
  private api: RutApi | null = null;
  private wake = new WakeChannel();

  private constructor(state: RunnerState, api: RutApi | null) {
    this.state = state;
    this.api = api;
  }

  /**
   * Boot the page. `load` overrides the byte source (the headless smoke
   * reads the same file from disk); everything after the bytes — init,
   * the engine construction — is the one shared path the browser uses.
   */
  static async boot(
    load?: (url: string) => Promise<ArrayBuffer>,
  ): Promise<Runner> {
    try {
      const bytes = await (load ?? fetchBytes)("rut.wasm");
      await init({ module_or_path: new Uint8Array(bytes) });
      const engine = new RutEngine();
      const api = new WasmApi(engine);
      const runner = new Runner(
        {
          mode: "wasm",
          banner:
            "live — rut.wasm · embedded compiler + wasmi engine · fixed provider-bearing offers: ink, flow, json, http · browser capabilities: console, fetch",
        },
        api,
      );
      // The JS wake callback only nudges the async pump to schedule a
      // later resume; the engine suppresses stale-generation callbacks.
      api.setWake(() => runner.wake.notify());
      return runner;
    } catch (err) {
      const detail = err instanceof Error ? err.message : String(err);
      return new Runner(
        {
          mode: "error",
          banner:
            `rut.wasm missing or invalid — run \`${BUILD_WASM_COMMAND}\` in demo/ — ${detail}`,
        },
        null,
      );
    }
  }

  get isLive(): boolean {
    return this.api !== null;
  }

  private live(): RutApi {
    if (!this.api) {
      throw new Error(
        `runner is not live — the wasm module failed to boot; run \`${BUILD_WASM_COMMAND}\` in demo/`,
      );
    }
    return this.api;
  }

  /** Replace the compiled program; abandons any pending session first. */
  compile(src: string): CompileResult {
    this.wake.reset();
    this.live().abandon();
    return this.live().compile(src);
  }

  compileManifest(src: string, manifest: string): CompileResult {
    this.wake.reset();
    this.live().abandon();
    return this.live().compileManifest(src, manifest);
  }

  mountPackage(zip: Uint8Array): MountResult {
    this.wake.reset();
    return this.live().mountPackage(zip);
  }

  setCapabilities(grants: string[] | string): CapabilityResult {
    const json = typeof grants === "string" ? grants : JSON.stringify(grants);
    this.wake.reset();
    return this.live().setCapabilities(json);
  }

  setWake(callback: (() => void) | null): void {
    this.live().setWake(callback);
  }

  /** Fresh session at the given budgets; `pending` drives `drivePending`. */
  run(budget: Budget): RunResult {
    this.wake.reset();
    return this.live().run(budget);
  }

  /** One pending leg; never adds fuel. */
  resume(): RunResult {
    return this.live().resume();
  }

  /** Graceful cancel + discard; the next resume is idle. */
  abandon(): AbandonResult {
    const result = this.live().abandon();
    this.wake.reset();
    return result;
  }

  /**
   * Pump a pending session: waits for the absolute `nextDeadline` timer
   * or the engine wake callback, then calls `resume()` until idle. A
   * fresh compile/abandon/new run supersedes via the `alive` token.
   */
  async drivePending(
    first: RunResult,
    onUpdate?: (res: RunResult) => void,
    alive: () => boolean = () => true,
  ): Promise<RunResult> {
    let res = first;
    while (res.pending && alive()) {
      await this.waitForPending(res, alive);
      if (!alive()) break;
      res = this.resume();
      onUpdate?.(res);
    }
    return res;
  }

  private async waitForPending(
    res: RunResult,
    alive: () => boolean,
  ): Promise<void> {
    if (res.nextDeadline === null) {
      // host-future wake path; bounded macrotask fallback without a wake
      await Promise.race([this.wake.wait(), sleep(50)]);
      return;
    }
    const target = BigInt(res.nextDeadline);
    while (alive()) {
      const remaining = target - BigInt(Math.floor(Date.now()));
      if (remaining <= 0n) return;
      const slice = remaining > 50n ? 50 : Number(remaining);
      const woke = await this.wake.wait(slice);
      if (woke) return;
    }
  }
}
