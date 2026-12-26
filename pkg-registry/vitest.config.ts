import { readFileSync } from 'node:fs';
import { cloudflareTest, readD1Migrations } from '@cloudflare/vitest-pool-workers';
import { parse } from 'jsonc-parser';
import { defineConfig } from 'vitest/config';

declare module 'vitest' {
    export interface ProvidedContext {
        wranglerConfig: unknown;
    }
}

const wranglerConfig = parse(readFileSync('./wrangler.jsonc', 'utf8'));

export default defineConfig({
    plugins: [
        cloudflareTest({
            wrangler: { configPath: './wrangler.jsonc' },
            miniflare: {
                bindings: {
                    TEST_MIGRATIONS: await readD1Migrations('./migrations'),
                },
            },
        }),
    ],
    test: {
        include: ['tests/**/*.test.ts'],
        setupFiles: ['./tests/setup.ts'],
        provide: { wranglerConfig },
    },
});
