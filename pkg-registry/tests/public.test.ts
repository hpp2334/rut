import { env } from 'cloudflare:test';
import { describe, expect, it } from 'vitest';
import {
    accessRequest,
    bytesOf,
    countRows,
    mintToken,
    request,
    seedPackage,
    seedVersion,
} from './helpers';

const IMMUTABLE = 'public, max-age=31536000, immutable';

function expectCors(response: Response): void {
    expect(response.headers.get('Access-Control-Allow-Origin')).toBe('*');
    expect(response.headers.get('Access-Control-Allow-Methods')).toBe('GET, HEAD, OPTIONS');
    expect(response.headers.get('Access-Control-Expose-Headers')).toBe(
        'Content-Length, Content-Type, Content-Disposition, ETag',
    );
    expect(response.headers.get('Access-Control-Allow-Credentials')).toBeNull();
}

describe('version resolution', () => {
    it('resolves exact, x.y, x and latest numerically', async () => {
        await seedPackage('flow');
        const versions = ['0.9.9', '1.2.0', '1.2.9', '1.2.10', '1.9.0', '1.10.2', '2.0.0'];
        for (const version of versions) {
            await seedVersion('flow', version, bytesOf(`bytes-${version}`));
        }

        const expectations: Array<[string, string]> = [
            ['1.2.9', '1.2.9'],
            ['1.2', '1.2.10'],
            ['1', '1.10.2'],
            ['latest', '2.0.0'],
        ];
        for (const [ref, expected] of expectations) {
            const response = await request(`/api/v1/packages/flow/versions/${ref}`);
            expect(response.status, ref).toBe(200);
            const body = (await response.json()) as { version: string };
            expect(body.version, ref).toBe(expected);
        }

        const packageResponse = await request('/api/v1/packages/flow');
        expect(packageResponse.status).toBe(200);
        const listing = (await packageResponse.json()) as {
            package: string;
            versions: Array<{ version: string }>;
        };
        expect(listing.package).toBe('flow');
        expect(listing.versions.map((entry) => entry.version)).toEqual([
            '2.0.0',
            '1.10.2',
            '1.9.0',
            '1.2.10',
            '1.2.9',
            '1.2.0',
            '0.9.9',
        ]);
    });

    it('reports package and version not found and rejects invalid refs', async () => {
        const missingPackage = await request('/api/v1/packages/flow/versions/latest');
        expect(missingPackage.status).toBe(404);
        expect((await missingPackage.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'package_not_found' },
        });

        const missingRoot = await request('/api/v1/packages/flow');
        expect(missingRoot.status).toBe(404);
        expect((await missingRoot.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'package_not_found' },
        });

        await seedPackage('flow');
        await seedVersion('flow', '1.2.3', bytesOf('bytes'));

        const missingVersion = await request('/api/v1/packages/flow/versions/9');
        expect(missingVersion.status).toBe(404);
        expect((await missingVersion.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'version_not_found' },
        });

        for (const badRef of ['v1.2.3', '1.2.3.4', '01.2.3', '1.2.x', '4294967296']) {
            const response = await request(`/api/v1/packages/flow/versions/${badRef}`);
            expect(response.status, badRef).toBe(400);
            expect((await response.json()) as { error: { code: string } }).toMatchObject({
                error: { code: 'invalid_version' },
            });
        }
    });
});

describe('metadata and streamed bytes', () => {
    it('serves exact metadata immutably and alias metadata no-store', async () => {
        await seedPackage('flow');
        const bytes = bytesOf('metadata bytes');
        const { sha256, size, semver } = await seedVersion('flow', '1.2.3', bytes, 1700000000);
        expect(semver).toEqual({ major: 1, minor: 2, patch: 3 });

        const exact = await request('/api/v1/packages/flow/versions/1.2.3');
        expect(exact.status).toBe(200);
        expect(exact.headers.get('Cache-Control')).toBe(IMMUTABLE);
        expect(exact.headers.get('ETag')).toBe(`"${sha256}"`);
        expectCors(exact);
        expect(await exact.json()).toEqual({
            package: 'flow',
            version: '1.2.3',
            sha256,
            size,
            url: `${env.PUBLIC_ORIGIN}/api/v1/packages/flow/versions/1.2.3/pkg.zip`,
            published_at: '2023-11-14T22:13:20.000Z',
        });

        const alias = await request('/api/v1/packages/flow/versions/1.2');
        expect(alias.status).toBe(200);
        expect(alias.headers.get('Cache-Control')).toBe('no-store');
        expect(alias.headers.get('ETag')).toBeNull();
        expectCors(alias);
        expect(await alias.json()).toMatchObject({
            version: '1.2.3',
            url: `${env.PUBLIC_ORIGIN}/api/v1/packages/flow/versions/1.2.3/pkg.zip`,
        });
    });

    it('streams zip bytes from private R2 with the right headers', async () => {
        await seedPackage('flow');
        const bytes = new Uint8Array([0x50, 0x4b, 0x03, 0x04, 0x00, 0xff, 0x01, 0x02, 0x03]);
        const { sha256, size } = await seedVersion('flow', '1.2.3', bytes);

        const response = await request('/api/v1/packages/flow/versions/1.2.3/pkg.zip');
        expect(response.status).toBe(200);
        expect(response.headers.get('Content-Type')).toBe('application/zip');
        expect(response.headers.get('Content-Length')).toBe(String(size));
        expect(response.headers.get('Content-Disposition')).toBe(
            'attachment; filename="flow-1.2.3.zip"',
        );
        expect(response.headers.get('Cache-Control')).toBe(IMMUTABLE);
        expect(response.headers.get('ETag')).toBe(`"${sha256}"`);
        expect(response.headers.get('Cross-Origin-Resource-Policy')).toBe('cross-origin');
        expect(response.headers.get('Location')).toBeNull();
        expectCors(response);
        expect(await response.arrayBuffer()).toEqual(bytes.buffer);

        const alias = await request('/api/v1/packages/flow/versions/1.2/pkg.zip');
        expect(alias.status).toBe(200);
        expect(alias.headers.get('Cache-Control')).toBe('no-store');
        expect(alias.headers.get('ETag')).toBeNull();
        expect(alias.headers.get('Cross-Origin-Resource-Policy')).toBe('cross-origin');
        expectCors(alias);
        expect(await alias.arrayBuffer()).toEqual(bytes.buffer);

        const head = await request('/api/v1/packages/flow/versions/1.2.3/pkg.zip', {
            method: 'HEAD',
        });
        expect(head.status).toBe(200);
        expect(head.headers.get('Content-Length')).toBe(String(size));
        expect(head.headers.get('Content-Type')).toBe('application/zip');
        expect(head.headers.get('Cache-Control')).toBe(IMMUTABLE);
        expect(head.headers.get('ETag')).toBe(`"${sha256}"`);
        expectCors(head);
        expect((await head.arrayBuffer()).byteLength).toBe(0);

        const headAlias = await request('/api/v1/packages/flow/versions/1.2/pkg.zip', {
            method: 'HEAD',
        });
        expect(headAlias.status).toBe(200);
        expect(headAlias.headers.get('Cache-Control')).toBe('no-store');
        expect(headAlias.headers.get('ETag')).toBeNull();
    });

    it('keeps package bytes reachable only through the Worker', async () => {
        await seedPackage('flow');
        const bytes = bytesOf('private bucket payload');
        const { sha256, size } = await seedVersion('flow', '1.2.3', bytes);

        const stored = await env.PKGS.get(`sha256/${sha256}`);
        expect(stored).not.toBeNull();
        expect(stored?.size).toBe(size);
        await stored?.arrayBuffer();

        const directKey = await request(`/sha256/${sha256}`);
        expect(directKey.status).toBe(404);
        expect((await directKey.arrayBuffer()).byteLength).not.toBe(size);

        const directBucket = await request(`/api/v1/packages/flow/versions/1.2.3/pkg.zip`);
        const bodyText = new TextDecoder().decode(await directBucket.arrayBuffer());
        const headersText = [...directBucket.headers.entries()]
            .map(([k, v]) => `${k}: ${v}`)
            .join('\n');
        expect(headersText).not.toContain('r2.dev');
        expect(headersText).not.toContain('rut-pkg-registry-pkgs');
        expect(bodyText).not.toContain('r2.dev');
        expect(directBucket.headers.get('Location')).toBeNull();
    });
});

describe('public CORS boundary', () => {
    it('answers preflight with 204 before charging the budget', async () => {
        for (const path of [
            '/api/v1/packages/flow',
            '/api/v1/packages/flow/versions/1.2.3',
            '/api/v1/packages/flow/versions/1.2.3/pkg.zip',
        ]) {
            const response = await request(path, {
                method: 'OPTIONS',
                headers: {
                    Origin: 'https://consumer.example',
                    'Access-Control-Request-Method': 'GET',
                },
            });
            expect(response.status, path).toBe(204);
            expectCors(response);
            expect(response.headers.get('Access-Control-Allow-Credentials')).toBeNull();
            expect(await response.text()).toBe('');
        }
        expect(await countRows('usage')).toBe(0);
    });

    it('adds CORS headers to success and error responses but not OIDC routes', async () => {
        await seedPackage('flow');
        await seedVersion('flow', '1.2.3', bytesOf('bytes'));

        expectCors(await request('/api/v1/packages/flow'));
        expectCors(await request('/api/v1/packages/flow/versions/1.2.3'));

        const missingPackage = await request('/api/v1/packages/missing/versions/latest');
        expect(missingPackage.status).toBe(404);
        expectCors(missingPackage);
        expect(await missingPackage.json()).toMatchObject({
            error: { code: 'package_not_found' },
        });

        const missingVersion = await request('/api/v1/packages/flow/versions/9');
        expect(missingVersion.status).toBe(404);
        expectCors(missingVersion);
        expect(await missingVersion.json()).toMatchObject({
            error: { code: 'version_not_found' },
        });

        const invalidRef = await request('/api/v1/packages/flow/versions/v1.2.3');
        expect(invalidRef.status).toBe(400);
        expectCors(invalidRef);
        expect(await invalidRef.json()).toMatchObject({
            error: { code: 'invalid_version' },
        });

        const token = await mintToken();
        const access = await accessRequest('flow', token);
        expect(access.status).toBe(200);
        expect(access.headers.get('Access-Control-Allow-Origin')).toBeNull();

        const unauthorized = await request('/api/v1/packages/flow/access');
        expect(unauthorized.status).toBe(401);
        expect(unauthorized.headers.get('Access-Control-Allow-Origin')).toBeNull();
    });
});

describe('package listing', () => {
    it('lists version metadata in descending numeric order', async () => {
        await seedPackage('flow');
        for (const version of ['0.9.9', '1.2.0', '1.2.9', '1.2.10', '1.9.0', '1.10.2', '2.0.0']) {
            await seedVersion('flow', version, bytesOf(`bytes-${version}`));
        }
        const response = await request('/api/v1/packages/flow');
        expect(response.status).toBe(200);
        expect(response.headers.get('Cache-Control')).toBe('no-store');
        expectCors(response);
        const body = (await response.json()) as {
            package: string;
            versions: Array<{ version: string; url: string; sha256: string }>;
        };
        expect(body.package).toBe('flow');
        expect(body.versions.map((entry) => entry.version)).toEqual([
            '2.0.0',
            '1.10.2',
            '1.9.0',
            '1.2.10',
            '1.2.9',
            '1.2.0',
            '0.9.9',
        ]);
        expect(body.versions[0]?.url).toBe(
            `${env.PUBLIC_ORIGIN}/api/v1/packages/flow/versions/2.0.0/pkg.zip`,
        );
        expect(body.versions[0]?.sha256).toMatch(/^[0-9a-f]{64}$/);
    });
});
