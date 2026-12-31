// The self-serving browser acceptance gate:
//   (cd demo && node scripts/e2e-browser.mjs)
// builds the wasm artifact + page bundle (including the test-only
// e2e.html harness), starts a local static server on a random port,
// drives the page with agent-browser (headless), and stops cleanly.
import { execFile, execFileSync } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdtempSync, readFileSync, rmSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, extname, join, normalize, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { strToU8, zipSync } from 'fflate';

const here = dirname(fileURLToPath(import.meta.url));
const DEMO = join(here, '..');
const REPO = join(DEMO, '..');
const DIST = join(DEMO, 'dist');
const SESSION = `rut-e2e-${process.pid}`;

let passes = 0;
let failures = 0;

function check(cond, label, detail) {
  if (cond) {
    passes += 1;
    console.log(`  ok  ${label}`);
  } else {
    failures += 1;
    console.error(`FAIL  ${label}${detail !== undefined ? `\n      ${detail}` : ''}`);
  }
}

function runBuild() {
  console.log('\n[build] npm run build:wasm && npm run build');
  execFileSync('npm', ['run', 'build:wasm'], { cwd: DEMO, stdio: 'inherit', timeout: 600000 });
  execFileSync('npm', ['run', 'build'], { cwd: DEMO, stdio: 'inherit', timeout: 300000 });
}

function packFixture() {
  const scratch = mkdtempSync(join(tmpdir(), 'rut-e2e-fixture-'));
  try {
    const out = join(scratch, 'console_fixture.zip');
    execFileSync(
      'cargo',
      [
        'run',
        '--quiet',
        '--manifest-path',
        join(REPO, 'Cargo.toml'),
        '-p',
        'rut-cli',
        '--bin',
        'rut',
        '--',
        'pack',
        join(REPO, 'crates', 'rut-testkit', 'tests', 'data', 'provider-fixtures', 'console_fixture'),
        '-o',
        out,
      ],
      { cwd: REPO, stdio: ['ignore', 'ignore', 'inherit'], timeout: 300000 },
    );
    return readFileSync(out);
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
}

function sourceOnlyHostZip() {
  const manifest = JSON.stringify({
    name: 'broken',
    host: {
      providers: [
        {
          kind: 'web-wasm',
          target: 'wasm32-unknown-unknown',
          artifact: 'host/web-wasm/broken.web.wasm',
          abi: 1,
        },
      ],
    },
  });
  const src = 'export host function ping() -> int32;\n';
  return Buffer.from(
    zipSync({
      'rut.jsonc': strToU8(manifest),
      'src/index.rut': strToU8(src),
    }),
  );
}

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.wasm': 'application/wasm',
  '.json': 'application/json; charset=utf-8',
  '.zip': 'application/zip',
};

function startServer(fixtures) {
  const server = createServer((req, res) => {
    try {
      const url = new URL(req.url ?? '/', 'http://127.0.0.1');
      let path = decodeURIComponent(url.pathname);
      if (fixtures.has(path)) {
        const bytes = fixtures.get(path);
        res.writeHead(200, { 'content-type': 'application/zip', 'content-length': bytes.length });
        res.end(bytes);
        return;
      }
      if (path === '/') path = '/index.html';
      const file = resolve(DIST, `.${normalize(path)}`);
      if (!file.startsWith(DIST) || !existsSync(file) || !statSync(file).isFile()) {
        res.writeHead(404, { 'content-type': 'text/plain' });
        res.end('not found');
        return;
      }
      const bytes = readFileSync(file);
      res.writeHead(200, {
        'content-type': MIME[extname(file)] ?? 'application/octet-stream',
        'content-length': bytes.length,
      });
      res.end(bytes);
    } catch (err) {
      res.writeHead(500, { 'content-type': 'text/plain' });
      res.end(String(err));
    }
  });
  return new Promise((resolvePromise, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const addr = server.address();
      if (addr === null || typeof addr === 'string') {
        reject(new Error('no server address'));
        return;
      }
      resolvePromise({ server, port: addr.port });
    });
  });
}

function ab(args) {
  return new Promise((resolve, reject) => {
    execFile(
      'agent-browser',
      ['--session', SESSION, ...args],
      { encoding: 'utf8', timeout: 120000 },
      (err, stdout, stderr) => {
        if (err) {
          reject(new Error(`${err.message}\n${stderr ?? ''}`));
          return;
        }
        resolve(stdout);
      },
    );
  });
}

async function evalPage(fnBody) {
  const raw = await ab(['eval', `(async () => { ${fnBody} })()`]);
  return JSON.parse(raw.trim());
}

const HELLO = `import { Logger } from "ink";
offer function main() {
    let log = Logger::new("e2e");
    log.info("hi e2e");
}
`;

const TIMER = `import { launch_future, sleep } from "builtin";
import { Logger } from "ink";
async function tick(log: Logger) {
    log.info("tick-1");
    await sleep(80);
    log.info("tick-2");
}
offer function main() {
    let log = Logger::new("timer");
    launch_future(tick(log));
}
`;

const BOUNDED = `import { Logger } from "ink";
offer function main() {
    let log = Logger::new("fuel");
    let i = 0;
    while (i < 1000) {
        i += 1;
    }
    log.info("done");
}
`;

async function main() {
  runBuild();
  const providerZip = packFixture();
  const fixtures = new Map([
    ['/fixtures/console_fixture.zip', providerZip],
    ['/fixtures/source_only_host.zip', sourceOnlyHostZip()],
  ]);
  const { server, port } = await startServer(fixtures);
  const base = `http://127.0.0.1:${port}`;
  try {
    console.log(`\n[open] ${base}/e2e.html`);
    await ab(['open', `${base}/e2e.html`]);
    let ready = false;
    for (let i = 0; i < 100; i++) {
      const v = await evalPage('return window.__rutE2E ? await window.__rutE2E.ready : false;');
      if (v === true) {
        ready = true;
        break;
      }
      await new Promise((r) => setTimeout(r, 100));
    }
    check(ready, 'e2e harness boots and reports ready');

    console.log('\n[1] compile -> run -> line capture');
    {
      const out = await evalPage(`
        const h = window.__rutE2E;
        await h.ready;
        const compile = await h.compile(${JSON.stringify(HELLO)});
        const run = await h.run(0, 4 * 1024 * 1024);
        return { compile, run };
      `);
      check(out.compile.runnable === true && out.compile.diags.length === 0, 'compile clean + runnable');
      check(out.compile.error === null && out.compile.ast !== null, 'CompileResult ast/error fields');
      check(
        typeof out.compile.dump === 'string' && out.compile.dump.startsWith('wasm:'),
        'structured wasm dump present',
        out.compile.dump,
      );
      check(
        JSON.stringify(out.run.lines) === JSON.stringify(['hi e2e']),
        'line capture through ink provider',
        JSON.stringify(out.run),
      );
      check(
        out.run.trap === null && out.run.err === null && out.run.pending === false,
        'clean run envelope',
        JSON.stringify(out.run),
      );
      check(
        typeof out.run.fuelUsed === 'string' && /^[0-9]+$/.test(out.run.fuelUsed),
        'fuelUsed is a decimal string',
        out.run.fuelUsed,
      );
      check(
        typeof out.run.heapBytes === 'string' && /^[0-9]+$/.test(out.run.heapBytes),
        'heapBytes is a decimal string',
        out.run.heapBytes,
      );
    }

    console.log('\n[2] pending/resume timer');
    {
      const out = await evalPage(`
        const h = window.__rutE2E;
        await h.ready;
        const out = await h.runAndDrive(${JSON.stringify(TIMER)}, 0, 0);
        return out;
      `);
      check(out.compile.runnable === true, 'timer compiles', JSON.stringify(out.compile));
      check(out.first.pending === true, 'timer run parks pending', JSON.stringify(out.first));
      check(
        typeof out.first.nextDeadline === 'string' && /^[0-9]+$/.test(out.first.nextDeadline),
        'nextDeadline is an absolute decimal string',
        String(out.first.nextDeadline),
      );
      check(
        JSON.stringify(out.first.lines) === JSON.stringify(['tick-1']),
        'first leg line captured',
        JSON.stringify(out.first.lines),
      );
      check(
        out.final.pending === false && out.final.trap === null,
        'resume finishes the timer session',
        JSON.stringify(out.final),
      );
      check(
        JSON.stringify(out.final.lines) === JSON.stringify(['tick-1', 'tick-2']),
        'resume lines accumulate',
        JSON.stringify(out.final.lines),
      );
    }

    console.log('\n[3] provider mount / failure + mounted host row + fetch start');
    {
      const out = await evalPage(`
        const h = window.__rutE2E;
        await h.ready;
        const mount = await h.mountUrl("/fixtures/console_fixture.zip");
        const repeat = await h.mountUrl("/fixtures/console_fixture.zip");
        const bad = await h.mountUrl("/fixtures/source_only_host.zip");
        const invalid = await h.mountInvalid();
        const src = [
          'import { say, probe_fetch } from "console_fixture";',
          'import { Logger } from "ink";',
          'offer function main() {',
          '    let log = Logger::new("prov");',
          '    log.info(say("hi"));',
          '    let id = probe_fetch();',
          '    let idok = "bad";',
          '    if (id > 0) { idok = "ok"; }',
          '    log.info(f"fetch={idok}");',
          '}',
        ].join("\\n");
        const compile = await h.compile(src);
        const run = await h.run(0, 0);
        return { mount, repeat, bad, invalid, compile, run };
      `);
      check(
        out.mount.ok === true &&
          out.mount.package === 'console_fixture' &&
          /^[0-9a-f]{16}$/.test(out.mount.spec) &&
          out.mount.error === null,
        'provider-bearing fixture mounts with exact envelope',
        JSON.stringify(out.mount),
      );
      check(
        out.repeat.ok === true && out.repeat.spec === out.mount.spec,
        'exact duplicate mount is idempotent',
        JSON.stringify(out.repeat),
      );
      check(
        out.bad.ok === false &&
          out.bad.package === null &&
          out.bad.spec === null &&
          typeof out.bad.error === 'string' &&
          out.bad.error.length > 0,
        'provider-missing zip mount fails loudly',
        JSON.stringify(out.bad),
      );
      check(
        out.invalid.ok === false && typeof out.invalid.error === 'string',
        'invalid mount zip fails loudly',
        JSON.stringify(out.invalid),
      );
      check(out.compile.runnable === true, 'mounted provider package compiles', JSON.stringify(out.compile));
      check(
        out.run.trap === null &&
          out.run.err === null &&
          out.run.pending === false &&
          out.run.lines.includes('hi') &&
          out.run.lines.includes('say:hi') &&
          out.run.lines.includes('fetch=ok'),
        'mounted host row + browser fetch start run cleanly',
        JSON.stringify(out.run),
      );
    }

    console.log('\n[4] capability denial');
    {
      const out = await evalPage(`
        const h = window.__rutE2E;
        await h.ready;
        const denied = await h.setCapabilities([]);
        const notRunnable = await h.run(0, 0);
        const compileDenied = await h.compile(${JSON.stringify(HELLO)});
        const restore = await h.setCapabilities(["browser:console", "browser:fetch"]);
        const compileOk = await h.compile(${JSON.stringify(HELLO)});
        return { denied, notRunnable, compileDenied, restore, compileOk };
      `);
      check(out.denied.ok === true && out.denied.error === null, 'set_capabilities([]) accepted', JSON.stringify(out.denied));
      check(out.notRunnable.trap === 'NotRunnable', 'capability change invalidates compiled state', JSON.stringify(out.notRunnable));
      check(
        out.compileDenied.runnable === false &&
          typeof out.compileDenied.error === 'string' &&
          out.compileDenied.error.includes('denied by policy'),
        'capability denial surfaces in CompileResult.error',
        JSON.stringify(out.compileDenied),
      );
      check(out.restore.ok === true && out.compileOk.runnable === true, 'grants restore and recompile works');
    }

    console.log('\n[5] abandon');
    {
      const slow = TIMER.replace('sleep(80)', 'sleep(5000)');
      const out = await evalPage(`
        const h = window.__rutE2E;
        await h.ready;
        const compile = await h.compile(${JSON.stringify(slow)});
        const first = await h.run(0, 0);
        const abandoned = await h.abandon();
        const idle = await h.resume();
        return { compile, first, abandoned, idle };
      `);
      check(out.first.pending === true, 'long timer is pending before abandon', JSON.stringify(out.first));
      check(
        out.abandoned.ok === true && out.abandoned.trap === null,
        'abandon reports ok/null trap',
        JSON.stringify(out.abandoned),
      );
      check(
        out.idle.pending === false &&
          out.idle.trap === null &&
          out.idle.lines.length === 0 &&
          out.idle.fuelUsed === '0',
        'resume after abandon is idle with fuelUsed 0',
        JSON.stringify(out.idle),
      );
    }

    console.log('\n[6] fuel trap / fresh new run');
    {
      const out = await evalPage(`
        const h = window.__rutE2E;
        await h.ready;
        const compile = await h.compile(${JSON.stringify(BOUNDED)});
        const trapped = await h.run(5, 0);
        const afterTrap = await h.resume();
        const fresh = await h.run(0, 0);
        const repeated = await h.resume();
        return { compile, trapped, afterTrap, fresh, repeated };
      `);
      check(out.compile.runnable === true, 'bounded loop compiles');
      check(
        out.trapped.trap === 'OutOfFuel' && out.trapped.pending === false,
        'fuel trap is terminal OutOfFuel',
        JSON.stringify(out.trapped),
      );
      check(
        out.afterTrap.trap === 'OutOfFuel' && out.afterTrap.pending === false,
        'resume after trap never refuels/restarts',
        JSON.stringify(out.afterTrap),
      );
      check(
        out.fresh.trap === null &&
          JSON.stringify(out.fresh.lines) === JSON.stringify(['done']) &&
          out.fresh.pending === false,
        'fresh run after trap succeeds',
        JSON.stringify(out.fresh),
      );
      check(
        JSON.stringify(out.repeated) === JSON.stringify(out.fresh),
        'resume after completed session returns last envelope unchanged',
        JSON.stringify(out.repeated),
      );
    }
  } finally {
    try {
      await ab(['close']);
    } catch {
      // browser session already gone
    }
    server.close();
  }

  console.log(`\ne2e-browser: ${passes} passed, ${failures} failed`);
  if (failures > 0) process.exit(1);
  console.log('E2E BROWSER GREEN');
}

main().catch(async (err) => {
  console.error(err);
  try {
    await ab(['close']);
  } catch {
    // ignore
  }
  process.exit(1);
});
