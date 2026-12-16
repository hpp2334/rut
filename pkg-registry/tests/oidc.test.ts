import { env } from 'cloudflare:test';
import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { trustedPublishers } from '../src/storages/db';
import { githubClaims, installOidcFetchMock, signGithubToken } from './fixtures/oidc';
import { accessRequest, mintToken, request, seedPackage, seedPublisher, testDb } from './helpers';

describe('GitHub OIDC verification', () => {
    it('rejects missing and malformed bearer headers', async () => {
        const missing = await request('/api/v1/packages/flow/access');
        expect(missing.status).toBe(401);
        expect((await missing.json()) as { error: { code: string } }).toMatchObject({
            error: { code: 'unauthorized' },
        });

        const basic = await request('/api/v1/packages/flow/access', {
            headers: { Authorization: 'Basic abc' },
        });
        expect(basic.status).toBe(401);
    });

    it('accepts a valid token', async () => {
        const token = await mintToken();
        const response = await accessRequest('flow', token);
        expect(response.status).toBe(200);
        expect(await response.json()).toEqual({ exists: false, can_publish: false });
        expect(response.headers.get('Access-Control-Allow-Origin')).toBeNull();
    });

    it('refuses wrong issuer, signature, audience, expiry and not-before', async () => {
        installOidcFetchMock();
        const now = Math.floor(Date.now() / 1000);
        const cases: Array<{ name: string; token: string }> = [
            {
                name: 'issuer',
                token: await signGithubToken(githubClaims(), {
                    issuer: 'https://token.example.invalid',
                    audience: env.PUBLIC_ORIGIN,
                }),
            },
            {
                name: 'signature',
                token: await signGithubToken(githubClaims(), {
                    audience: env.PUBLIC_ORIGIN,
                    tamperSignature: true,
                }),
            },
            {
                name: 'audience',
                token: await signGithubToken(githubClaims(), {
                    audience: 'https://other.example',
                }),
            },
            {
                name: 'audience array with extra value',
                token: await signGithubToken(githubClaims(), {
                    audience: [env.PUBLIC_ORIGIN, 'https://other.example'],
                }),
            },
            {
                name: 'missing audience',
                token: await signGithubToken(githubClaims(), { audience: null }),
            },
            {
                name: 'expired',
                token: await signGithubToken(githubClaims(), {
                    audience: env.PUBLIC_ORIGIN,
                    exp: now - 120,
                }),
            },
            {
                name: 'future not-before',
                token: await signGithubToken(githubClaims(), {
                    audience: env.PUBLIC_ORIGIN,
                    nbf: now + 120,
                }),
            },
            {
                name: 'missing expiry',
                token: await signGithubToken(githubClaims(), {
                    audience: env.PUBLIC_ORIGIN,
                    omitExp: true,
                }),
            },
            {
                name: 'missing repository',
                token: await signGithubToken(githubClaims({ repository: undefined }), {
                    audience: env.PUBLIC_ORIGIN,
                }),
            },
            {
                name: 'missing workflow_ref',
                token: await signGithubToken(githubClaims({ workflow_ref: undefined }), {
                    audience: env.PUBLIC_ORIGIN,
                }),
            },
            {
                name: 'missing run_id',
                token: await signGithubToken(githubClaims({ run_id: undefined }), {
                    audience: env.PUBLIC_ORIGIN,
                }),
            },
        ];
        for (const testCase of cases) {
            const response = await accessRequest('flow', testCase.token);
            expect(response.status, testCase.name).toBe(401);
            const body = (await response.json()) as { error: { code: string } };
            expect(body.error.code, testCase.name).toBe('unauthorized');
        }
    });

    it('allows at most 60 seconds of clock skew', async () => {
        const now = Math.floor(Date.now() / 1000);
        const slightlyExpired = await signGithubToken(githubClaims(), {
            audience: env.PUBLIC_ORIGIN,
            exp: now - 30,
        });
        expect((await accessRequest('flow', slightlyExpired)).status).toBe(200);

        const slightlyFutureNbf = await signGithubToken(githubClaims(), {
            audience: env.PUBLIC_ORIGIN,
            nbf: now + 30,
        });
        expect((await accessRequest('flow', slightlyFutureNbf)).status).toBe(200);
    });

    it('rate-limits JWKS refresh for unknown key ids', async () => {
        const valid = await mintToken();
        expect((await accessRequest('flow', valid)).status).toBe(200);
        const fetchCountBefore = (await import('./fixtures/oidc')).getJwksFetchCount();
        const unknownKid = await signGithubToken(githubClaims(), {
            audience: env.PUBLIC_ORIGIN,
            kid: 'unknown-kid',
        });
        expect((await accessRequest('flow', unknownKid)).status).toBe(401);
        expect((await accessRequest('flow', unknownKid)).status).toBe(401);
        const fetchCountAfter = (await import('./fixtures/oidc')).getJwksFetchCount();
        expect(fetchCountAfter).toBe(fetchCountBefore);
    });
});

describe('trusted publisher matching', () => {
    it('matches workflow path exactly and repository prefix case-insensitively', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow' });

        const exact = await mintToken();
        expect(await (await accessRequest('flow', exact)).json()).toEqual({
            exists: true,
            can_publish: true,
        });

        const caseInsensitiveRepository = await mintToken({
            repository: 'Octo/Repo',
            workflow_ref: 'octo/repo/.github/workflows/publish-package.yml@refs/heads/main',
        });
        expect(await (await accessRequest('flow', caseInsensitiveRepository)).json()).toEqual({
            exists: true,
            can_publish: true,
        });

        const otherWorkflow = await mintToken({
            workflow_ref: 'octo/repo/.github/workflows/other.yml@refs/heads/main',
        });
        expect(await (await accessRequest('flow', otherWorkflow)).json()).toEqual({
            exists: true,
            can_publish: false,
        });

        const pathPrefixOnly = await mintToken({
            workflow_ref: 'octo/repo/.github/workflows/publish-package.yml.extra@refs/heads/main',
        });
        expect(await (await accessRequest('flow', pathPrefixOnly)).json()).toEqual({
            exists: true,
            can_publish: false,
        });
    });

    it('matches an optional environment binding', async () => {
        await seedPackage('prodonly');
        await seedPublisher({ package: 'prodonly', environment: 'production' });
        await seedPackage('anyenv');
        await seedPublisher({ package: 'anyenv', environment: '' });

        const productionToken = await mintToken({ environment: 'production' });
        expect(await (await accessRequest('prodonly', productionToken)).json()).toEqual({
            exists: true,
            can_publish: true,
        });
        expect(await (await accessRequest('anyenv', productionToken)).json()).toEqual({
            exists: true,
            can_publish: true,
        });

        const stagingToken = await mintToken({ environment: 'staging' });
        expect(await (await accessRequest('prodonly', stagingToken)).json()).toEqual({
            exists: true,
            can_publish: false,
        });
        expect(await (await accessRequest('anyenv', stagingToken)).json()).toEqual({
            exists: true,
            can_publish: true,
        });

        const noEnvironmentToken = await mintToken();
        expect(await (await accessRequest('prodonly', noEnvironmentToken)).json()).toEqual({
            exists: true,
            can_publish: false,
        });
        expect(await (await accessRequest('anyenv', noEnvironmentToken)).json()).toEqual({
            exists: true,
            can_publish: true,
        });
    });

    it('requires the repository full name for unpinned publishers', async () => {
        await seedPackage('flow');
        await seedPublisher({ package: 'flow', repository: 'octo/repo' });

        const wrongRepo = await mintToken({
            repository: 'octo/other',
            workflow_ref: 'octo/other/.github/workflows/publish-package.yml@refs/tags/flow@v1.0.0',
        });
        expect(await (await accessRequest('flow', wrongRepo)).json()).toEqual({
            exists: true,
            can_publish: false,
        });
    });

    it('does not pin identifiers on the access check', async () => {
        await seedPackage('flow');
        const publisherId = await seedPublisher({ package: 'flow' });
        const token = await mintToken();
        expect((await accessRequest('flow', token)).status).toBe(200);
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
