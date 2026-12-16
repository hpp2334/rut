import { env } from 'cloudflare:test';
import { and, asc, eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { sha256Hex } from '../src/logics/security';
import { trustedPublishers, versions } from '../src/storages/db';
import {
    accessRequest,
    bytesOf,
    countRows,
    mintToken,
    putPackage,
    request,
    requestWithEnv,
    seedPackage,
    seedPublisher,
    testDb,
} from './helpers';

describe('package existence and trusted publisher', () => {
    it('returns 404 package_not_found and never auto-creates a package', async () => {
        const token = await mintToken();
        const response = await putPackage('missing', '1.0.0', token, bytesOf('bytes'));
        expect(response.status).toBe(404);
        expect((await response.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'package_not_found' },
        });

        expect(await countRows('packages')).toBe(0);
        expect(await countRows('versions')).toBe(0);
        const listed = await env.PKGS.list();
        expect(listed.objects).toHaveLength(0);

        const access = await accessRequest('missing', token);
        expect(access.status).toBe(200);
        expect(await access.json()).toEqual({ exists: false, can_publish: false });
    });

    it('returns 403 no_trusted_publisher when no publisher matches', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow', repository: 'someone/else' });
        const token = await mintToken();
        const response = await putPackage('flow', '1.0.0', token, bytesOf('bytes'));
        expect(response.status).toBe(403);
        expect((await response.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'no_trusted_publisher' },
        });
        expect(await countRows('versions')).toBe(0);
    });

    it('validates names and versions before querying or writing', async () => {
        const token = await mintToken();
        const badPackage = await putPackage('BadName', '1.0.0', token, bytesOf('bytes'));
        expect(badPackage.status).toBe(400);
        expect((await badPackage.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'invalid_package' },
        });

        for (const badVersion of ['v1.0.0', '01.2.3', '1.2', '1.2.3.4', '4294967296.0.0']) {
            const response = await putPackage(
                'flow',
                '1.0.0',
                token,
                bytesOf('bytes'),
                {},
                badVersion,
            );
            expect(response.status, badVersion).toBe(400);
            expect((await response.json()) as { error: { code: string } }).toMatchObject({
                error: { code: 'invalid_version' },
            });
        }

        const badAccess = await accessRequest('BadName', token);
        expect(badAccess.status).toBe(400);
    });
});

describe('trusted publisher pinning', () => {
    it('pins repository and owner ids on first publish', async () => {
        await seedPackage('flow');
        const publisherId = await seedPublisher({ package: 'flow' });
        const token = await mintToken();
        const bytes = bytesOf('first release bytes');
        const response = await putPackage('flow', '1.2.3', token, bytes);
        expect(response.status).toBe(201);
        const metadata = (await response.json()) as Record<string, unknown>;
        const digest = await sha256Hex(bytes);
        expect(metadata).toEqual({
            package: 'flow',
            version: '1.2.3',
            sha256: digest,
            size: bytes.byteLength,
            url: `${env.PUBLIC_ORIGIN}/api/v1/packages/flow/versions/1.2.3/pkg.zip`,
            published_at: expect.stringMatching(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.000Z$/),
        });
        expect(response.headers.get('Access-Control-Allow-Origin')).toBeNull();

        const [publisher] = await testDb()
            .select({
                repository_id: trustedPublishers.repository_id,
                repository_owner_id: trustedPublishers.repository_owner_id,
            })
            .from(trustedPublishers)
            .where(eq(trustedPublishers.id, publisherId));
        expect(publisher).toEqual({ repository_id: '12345', repository_owner_id: '67890' });

        const [version] = await testDb()
            .select({
                sha256: versions.sha256,
                size: versions.size,
                publisher_repository_id: versions.publisher_repository_id,
                publisher_repository_owner_id: versions.publisher_repository_owner_id,
                publisher_workflow_path: versions.publisher_workflow_path,
                publisher_run_id: versions.publisher_run_id,
            })
            .from(versions)
            .where(and(eq(versions.package, 'flow'), eq(versions.version, '1.2.3')));
        expect(version).toMatchObject({
            sha256: digest,
            size: bytes.byteLength,
            publisher_repository_id: '12345',
            publisher_repository_owner_id: '67890',
            publisher_workflow_path: '.github/workflows/publish-package.yml',
            publisher_run_id: '999',
        });
        const stored = await env.PKGS.get(`sha256/${digest}`);
        expect(stored).not.toBeNull();
        await stored?.arrayBuffer();
    });

    it('allows a repository rename within the same owner after pinning', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow' });
        const first = await mintToken();
        expect((await putPackage('flow', '1.0.0', first, bytesOf('v1'))).status).toBe(201);

        const renamed = await mintToken({
            repository: 'octo/renamed',
            workflow_ref:
                'octo/renamed/.github/workflows/publish-package.yml@refs/tags/flow@v1.0.1',
        });
        const access = await accessRequest('flow', renamed);
        expect(await access.json()).toEqual({ exists: true, can_publish: true });
        const publish = await putPackage('flow', '1.0.1', renamed, bytesOf('v1.0.1'));
        expect(publish.status).toBe(201);
    });

    it('refuses a repository transfer, repository id change and workflow rename', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow' });
        const first = await mintToken();
        expect((await putPackage('flow', '1.0.0', first, bytesOf('v1'))).status).toBe(201);

        const transferred = await mintToken({
            repository: 'newowner/repo',
            repository_owner_id: '54321',
            workflow_ref:
                'newowner/repo/.github/workflows/publish-package.yml@refs/tags/flow@v1.0.1',
        });
        expect(await (await accessRequest('flow', transferred)).json()).toEqual({
            exists: true,
            can_publish: false,
        });
        const transferPublish = await putPackage('flow', '1.0.1', transferred, bytesOf('v1.0.1'));
        expect(transferPublish.status).toBe(403);

        const changedRepoId = await mintToken({ repository_id: '54321' });
        expect((await putPackage('flow', '1.0.2', changedRepoId, bytesOf('v1.0.2'))).status).toBe(
            403,
        );

        const workflowRenamed = await mintToken({
            workflow_ref: 'octo/repo/.github/workflows/renamed.yml@refs/tags/flow@v1.0.3',
        });
        expect((await putPackage('flow', '1.0.3', workflowRenamed, bytesOf('v1.0.3'))).status).toBe(
            403,
        );

        const rows = await testDb()
            .select({ version: versions.version })
            .from(versions)
            .where(eq(versions.package, 'flow'))
            .orderBy(asc(versions.version));
        expect(rows).toEqual([{ version: '1.0.0' }]);
    });

    it('does not pin identifiers when the publish is refused', async () => {
        await seedPackage('flow');
        const publisherId = await seedPublisher({
            package: 'flow',
            environment: 'production',
        });
        const token = await mintToken({ environment: 'staging' });
        const response = await putPackage('flow', '1.0.0', token, bytesOf('bytes'));
        expect(response.status).toBe(403);
        const [row] = await testDb()
            .select({
                repository_id: trustedPublishers.repository_id,
                repository_owner_id: trustedPublishers.repository_owner_id,
            })
            .from(trustedPublishers)
            .where(eq(trustedPublishers.id, publisherId));
        expect(row).toEqual({ repository_id: null, repository_owner_id: null });
    });
});

describe('immutable versions', () => {
    it('returns unchanged for an equal retry and conflicts for different bytes', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow' });
        const token = await mintToken();
        const bytesA = bytesOf('identical release bytes');
        const bytesB = bytesOf('different release bytes');

        const first = await putPackage('flow', '2.0.0', token, bytesA);
        expect(first.status).toBe(201);
        const firstMetadata = (await first.json()) as { published_at: string; sha256: string };
        const digestA = await sha256Hex(bytesA);

        const retry = await putPackage('flow', '2.0.0', token, bytesA);
        expect(retry.status).toBe(200);
        expect(await retry.json()).toEqual({ status: 'unchanged' });
        expect(retry.headers.get('Access-Control-Allow-Origin')).toBeNull();

        const conflict = await putPackage('flow', '2.0.0', token, bytesB);
        expect(conflict.status).toBe(409);
        expect((await conflict.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'version_exists' },
        });

        const rows = await testDb()
            .select({
                version: versions.version,
                sha256: versions.sha256,
                size: versions.size,
                published_at: versions.published_at,
            })
            .from(versions)
            .where(eq(versions.package, 'flow'));
        expect(rows).toHaveLength(1);
        expect(rows[0]).toMatchObject({
            version: '2.0.0',
            sha256: digestA,
            size: bytesA.byteLength,
        });
        const digestB = await sha256Hex(bytesB);
        expect(await env.PKGS.get(`sha256/${digestB}`)).toBeNull();

        const metadataResponse = await request('/api/v1/packages/flow/versions/2.0.0');
        expect(metadataResponse.status).toBe(200);
        expect(await metadataResponse.json()).toMatchObject({
            version: '2.0.0',
            sha256: digestA,
            published_at: firstMetadata.published_at,
        });
    });

    it('allows publishing a lower version later', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow' });
        const token = await mintToken();
        expect((await putPackage('flow', '2.0.0', token, bytesOf('two'))).status).toBe(201);
        expect((await putPackage('flow', '1.0.0', token, bytesOf('one'))).status).toBe(201);
        const rows = await testDb()
            .select({ version: versions.version })
            .from(versions)
            .where(eq(versions.package, 'flow'))
            .orderBy(asc(versions.version));
        expect(rows).toEqual([{ version: '1.0.0' }, { version: '2.0.0' }]);
    });
});

describe('publish request limits', () => {
    it('requires application/zip content type', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow' });
        const token = await mintToken();
        const response = await putPackage('flow', '1.0.0', token, bytesOf('bytes'), {
            'Content-Type': 'text/plain',
        });
        expect(response.status).toBe(415);
        expect((await response.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'unsupported_media_type' },
        });
        expect(await countRows('versions')).toBe(0);
        expect((await env.PKGS.list()).objects).toHaveLength(0);
    });

    it('rejects a body over MAX_PACKAGE_BYTES without writing anything', async () => {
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
                body: bytesOf('more than eight bytes'),
            },
            { MAX_PACKAGE_BYTES: '8' },
        );
        expect(response.status).toBe(413);
        expect((await response.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'payload_too_large' },
        });
        expect(await countRows('versions')).toBe(0);
        expect((await env.PKGS.list()).objects).toHaveLength(0);
    });
});
