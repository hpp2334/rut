/// <reference types="vitest/config" />

import { readFileSync } from 'node:fs';
import tailwindcss from '@tailwindcss/vite';
import react from '@vitejs/plugin-react';
import { parse } from 'jsonc-parser';
import { defineConfig } from 'vite';

const wrangler = parse(readFileSync(new URL('../wrangler.jsonc', import.meta.url), 'utf8')) as {
    assets: { run_worker_first: string[] };
};

// the ONE glob spelling of the seam (`run_worker_first`: `*` matches deeply; the gate reuses it)
export function globToRegExp(pattern: string): RegExp {
    const escaped = pattern
        .split('*')
        .map((part) => part.replaceAll(/[.*+?^${}()|[\]\\]/g, '\\$&'))
        .join('.*');
    return new RegExp(`^${escaped}$`);
}

// The gate matches PATHS (`^…$`); the dev proxy matcher sees `req.url`, which
// carries the query string, so the same glob gains an optional-query tail.
const proxyKey = (pattern: string): string =>
    `${globToRegExp(pattern).source.slice(0, -1)}(?:\\?.*)?$`;

const proxy = Object.fromEntries(
    wrangler.assets.run_worker_first.map((pattern) => [
        // Vite treats a key as a regex iff the KEY STRING starts with `^`
        // (createProxyContextMatcher) — a RegExp object key stringifies with a
        // leading `/` and is matched as a literal prefix, so hand it the source.
        proxyKey(pattern),
        { target: 'http://localhost:8787', changeOrigin: true },
    ]),
);

export default defineConfig({
    plugins: [react(), tailwindcss()],
    server: { proxy },
    test: { environment: 'happy-dom', include: ['tests/**/*.test.{ts,tsx}'] },
});
