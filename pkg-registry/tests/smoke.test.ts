import { env, SELF } from 'cloudflare:test';
import { describe, expect, it } from 'vitest';
import { countRows } from './helpers';

describe('smoke', () => {
    it('boots with d1, r2 and migrations', async () => {
        expect(env.PUBLIC_ORIGIN).toBe('https://registry.example');
        const res = await SELF.fetch('https://registry.example/api/v1/packages/missing');
        expect(res.status).toBe(404);
        expect(await res.json()).toMatchObject({ error: { code: 'package_not_found' } });
        expect(await countRows('packages')).toBe(0);
    });
});
