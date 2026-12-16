import { env } from 'cloudflare:test';
import { and, asc, eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import type { Clock } from '../src/logics/clock';
import { usage } from '../src/storages/db';
import {
    bytesOf,
    countRows,
    mintToken,
    requestWithEnv,
    seedPackage,
    seedPublisher,
    seedVersion,
    testDb,
} from './helpers';

function fixedClockAt(offsetSeconds: number): {
    clock: Clock;
    hourBucket: number;
    advanceSeconds(seconds: number): void;
} {
    const hourBucket = 500000;
    let timestamp = hourBucket * 3_600_000 + offsetSeconds * 1000;
    return {
        clock: { now: () => timestamp },
        hourBucket,
        advanceSeconds(seconds: number) {
            timestamp += seconds * 1000;
        },
    };
}

describe('D1 hourly budgets', () => {
    it('admits exactly the cap under concurrent requests', async () => {
        await seedPackage('flow');
        await seedVersion('flow', '1.0.0', bytesOf('bytes'));
        const { clock, hourBucket } = fixedClockAt(123);
        const limit = 5;
        const responses = await Promise.all(
            Array.from({ length: 20 }, () =>
                requestWithEnv(
                    '/api/v1/packages/flow/versions/1.0.0',
                    undefined,
                    { HOURLY_LIMIT: String(limit) },
                    clock,
                ),
            ),
        );
        const statuses = responses.map((response) => response.status);
        expect(statuses.filter((status) => status === 200)).toHaveLength(limit);
        expect(statuses.filter((status) => status === 429)).toHaveLength(20 - limit);

        const bodies = await Promise.all(
            responses.map(async (response) => ({
                status: response.status,
                cors: response.headers.get('Access-Control-Allow-Origin'),
                retryAfter: response.headers.get('Retry-After'),
                body: (await response.json()) as Record<string, unknown>,
            })),
        );
        for (const entry of bodies) {
            if (entry.status === 429) {
                expect(entry.cors).toBe('*');
                expect(entry.retryAfter).toBe('3477');
                expect(entry.body).toMatchObject({ error: { code: 'rate_limited' } });
            } else {
                expect(entry.cors).toBe('*');
                expect(entry.body).toMatchObject({ package: 'flow', version: '1.0.0' });
            }
        }

        const [row] = await testDb()
            .select({ count: usage.count })
            .from(usage)
            .where(and(eq(usage.action, 'download'), eq(usage.hour_bucket, hourBucket)));
        expect(row).toEqual({ count: limit });
    });

    it('resets on the next UTC hour bucket and reports Retry-After', async () => {
        await seedPackage('flow');
        await seedVersion('flow', '1.0.0', bytesOf('bytes'));
        const { clock, hourBucket, advanceSeconds } = fixedClockAt(123);
        const overrides = { HOURLY_LIMIT: '2' };
        const first = await requestWithEnv(
            '/api/v1/packages/flow/versions/1.0.0',
            undefined,
            overrides,
            clock,
        );
        const second = await requestWithEnv(
            '/api/v1/packages/flow/versions/1.0.0',
            undefined,
            overrides,
            clock,
        );
        const third = await requestWithEnv(
            '/api/v1/packages/flow/versions/1.0.0',
            undefined,
            overrides,
            clock,
        );
        expect([first.status, second.status, third.status]).toEqual([200, 200, 429]);
        expect(third.headers.get('Retry-After')).toBe('3477');
        expect(await third.json()).toMatchObject({ error: { code: 'rate_limited' } });
        await first.arrayBuffer();
        await second.arrayBuffer();

        const before = await testDb()
            .select({ hour_bucket: usage.hour_bucket, count: usage.count })
            .from(usage)
            .where(eq(usage.action, 'download'))
            .orderBy(asc(usage.hour_bucket));
        expect(before).toEqual([{ hour_bucket: hourBucket, count: 2 }]);

        advanceSeconds(3600);
        const nextHour = await requestWithEnv(
            '/api/v1/packages/flow/versions/1.0.0',
            undefined,
            overrides,
            clock,
        );
        expect(nextHour.status).toBe(200);
        await nextHour.arrayBuffer();

        const after = await testDb()
            .select({ hour_bucket: usage.hour_bucket, count: usage.count })
            .from(usage)
            .where(eq(usage.action, 'download'))
            .orderBy(asc(usage.hour_bucket));
        expect(after).toEqual([
            { hour_bucket: hourBucket, count: 2 },
            { hour_bucket: hourBucket + 1, count: 1 },
        ]);
    });

    it('exempts CORS preflight and rejects with CORS when the budget is exhausted', async () => {
        await seedPackage('flow');
        await seedVersion('flow', '1.0.0', bytesOf('bytes'));
        const preflight = await requestWithEnv(
            '/api/v1/packages/flow/versions/1.0.0',
            { method: 'OPTIONS' },
            { HOURLY_LIMIT: '0' },
        );
        expect(preflight.status).toBe(204);
        expect(preflight.headers.get('Access-Control-Allow-Origin')).toBe('*');
        expect(await countRows('usage')).toBe(0);

        const rejected = await requestWithEnv('/api/v1/packages/flow/versions/1.0.0', undefined, {
            HOURLY_LIMIT: '0',
        });
        expect(rejected.status).toBe(429);
        expect(rejected.headers.get('Access-Control-Allow-Origin')).toBe('*');
        expect(rejected.headers.get('Retry-After')).toMatch(/^\d+$/);
        expect(await rejected.json()).toMatchObject({ error: { code: 'rate_limited' } });
        expect(await countRows('usage')).toBe(0);
    });

    it('charges OIDC access and publish against the publish budget only', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow' });
        await seedVersion('flow', '1.0.0', bytesOf('bytes'));
        const token = await mintToken();
        const headers = { Authorization: `Bearer ${token}` };
        const overrides = { HOURLY_LIMIT: '1' };

        const firstAccess = await requestWithEnv(
            '/api/v1/packages/flow/access',
            { headers },
            overrides,
        );
        expect(firstAccess.status).toBe(200);
        expect(await firstAccess.json()).toEqual({ exists: true, can_publish: true });

        const secondAccess = await requestWithEnv(
            '/api/v1/packages/flow/access',
            { headers },
            overrides,
        );
        expect(secondAccess.status).toBe(429);

        const publish = await requestWithEnv(
            '/api/v1/packages/flow/versions/1.0.0',
            {
                method: 'PUT',
                headers: { ...headers, 'Content-Type': 'application/zip' },
                body: bytesOf('bytes'),
            },
            overrides,
        );
        expect(publish.status).toBe(429);

        const download = await requestWithEnv(
            '/api/v1/packages/flow/versions/1.0.0',
            undefined,
            overrides,
        );
        expect(download.status).toBe(200);
        await download.arrayBuffer();

        const actions = await testDb()
            .select({ action: usage.action, count: usage.count })
            .from(usage)
            .orderBy(asc(usage.action));
        expect(actions).toEqual([
            { action: 'download', count: 1 },
            { action: 'publish', count: 1 },
        ]);
    });

    it('rejects a publish before any R2 or version write', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow' });
        const token = await mintToken();
        const response = await requestWithEnv(
            '/api/v1/packages/flow/versions/1.0.0',
            {
                method: 'PUT',
                headers: {
                    Authorization: `Bearer ${token}`,
                    'Content-Type': 'application/zip',
                },
                body: bytesOf('bytes'),
            },
            { HOURLY_LIMIT: '0' },
        );
        expect(response.status).toBe(429);
        expect(response.headers.get('Access-Control-Allow-Origin')).toBeNull();
        expect(response.headers.get('Retry-After')).toMatch(/^\d+$/);
        expect(await response.json()).toMatchObject({ error: { code: 'rate_limited' } });
        expect(await countRows('versions')).toBe(0);
        expect((await env.PKGS.list()).objects).toHaveLength(0);
    });
});
