import { env } from 'cloudflare:test';
import { eq } from 'drizzle-orm';
import { describe, expect, it } from 'vitest';
import { sha256Text } from '../src/logics/security';
import {
    oauthStates,
    packages,
    sessions,
    trustedPublishers,
    usage,
    users,
} from '../src/storages/db';
import { addGithubOAuthLogin, getGithubOAuthCalls } from './fixtures/github-oauth';
import {
    accessRequest,
    allRows,
    bytesOf,
    countRows,
    mintToken,
    requestWithEnv,
    seedPackage,
    seedVersion,
    type TestEnvOverrides,
    testDb,
} from './helpers';

const OAUTH_ENV: TestEnvOverrides = {
    GITHUB_CLIENT_ID: 'test-client-id',
    GITHUB_CLIENT_SECRET: 'test-client-secret',
};

class Browser {
    readonly cookies = new Map<string, string>();
    private readonly overrides: TestEnvOverrides;

    constructor(overrides: TestEnvOverrides = {}) {
        this.overrides = { ...OAUTH_ENV, ...overrides };
    }

    async fetch(path: string, init: RequestInit = {}): Promise<Response> {
        const headers = new Headers(init.headers ?? undefined);
        if (this.cookies.size > 0 && !headers.has('cookie')) {
            headers.set(
                'Cookie',
                [...this.cookies.entries()].map(([name, value]) => `${name}=${value}`).join('; '),
            );
        }
        const response = await requestWithEnv(path, { ...init, headers }, this.overrides);
        this.storeCookies(response);
        return response;
    }

    async get(path: string): Promise<Response> {
        return this.fetch(path);
    }

    async postJson(path: string, body?: unknown, csrfToken?: string): Promise<Response> {
        const headers: Record<string, string> = {};
        if (csrfToken !== undefined) {
            headers['X-CSRF-Token'] = csrfToken;
        }
        if (body !== undefined) {
            headers['Content-Type'] = 'application/json';
        }
        return this.fetch(path, {
            method: 'POST',
            headers,
            body: body === undefined ? undefined : JSON.stringify(body),
        });
    }

    private storeCookies(response: Response): void {
        for (const cookie of response.headers.getSetCookie()) {
            const first = cookie.split(';')[0] ?? '';
            const equals = first.indexOf('=');
            if (equals <= 0) {
                continue;
            }
            const name = first.slice(0, equals).trim();
            const value = first.slice(equals + 1).trim();
            const attributes = cookie
                .split(';')
                .slice(1)
                .map((attribute) => attribute.trim().toLowerCase());
            if (value === '' || attributes.includes('max-age=0')) {
                this.cookies.delete(name);
            } else {
                this.cookies.set(name, decodeURIComponent(value));
            }
        }
    }
}

function authorizeState(response: Response): string {
    const location = response.headers.get('location');
    if (location === null) {
        throw new Error('missing authorization redirect');
    }
    const state = new URL(location).searchParams.get('state');
    if (state === null) {
        throw new Error('missing state');
    }
    return state;
}

async function startLogin(
    browser: Browser,
    redirectTo?: string,
): Promise<{ response: Response; state: string }> {
    const query = redirectTo === undefined ? '' : `?redirect_to=${encodeURIComponent(redirectTo)}`;
    const response = await browser.get(`/auth/github${query}`);
    expect(response.status).toBe(302);
    return { response, state: authorizeState(response) };
}

async function completeLogin(browser: Browser, code: string, state: string): Promise<Response> {
    return browser.get(
        `/auth/github/callback?code=${encodeURIComponent(code)}&state=${encodeURIComponent(state)}`,
    );
}

async function login(
    browser: Browser,
    code: string,
    profile: { id: number; login: string },
): Promise<{ response: Response; state: string }> {
    addGithubOAuthLogin(code, `token-${code}`, profile);
    const started = await startLogin(browser);
    const response = await completeLogin(browser, code, started.state);
    return { response, state: started.state };
}

async function csrfToken(browser: Browser): Promise<string> {
    const response = await browser.get('/api/session');
    expect(response.status).toBe(200);
    const body = (await response.json()) as {
        user: { login: string } | null;
        csrfToken: string | null;
    };
    expect(body.csrfToken).toBeTruthy();
    return body.csrfToken ?? '';
}

async function dumpAllTables(): Promise<string> {
    const tables = [
        'users',
        'sessions',
        'oauth_states',
        'packages',
        'trusted_publishers',
        'versions',
        'usage',
    ] as const;
    const dump: unknown[] = [];
    for (const table of tables) {
        dump.push(await allRows(table));
    }
    return JSON.stringify(dump);
}

describe('GitHub OAuth login', () => {
    it('redirects to GitHub with identity-only scope and stores hashed one-time state', async () => {
        const browser = new Browser();
        const response = await browser.get('/auth/github');
        expect(response.status).toBe(302);
        const location = new URL(response.headers.get('location') ?? '');
        expect(location.origin).toBe('https://github.com');
        expect(location.pathname).toBe('/login/oauth/authorize');
        expect(location.searchParams.get('scope')).toBe('read:user');
        expect(location.searchParams.get('scope')).not.toContain('repo');

        const state = authorizeState(response);
        const stateCookie = response.headers
            .getSetCookie()
            .find((cookie) => cookie.startsWith('rut_oauth_state='));
        expect(stateCookie).toContain('HttpOnly');
        expect(stateCookie).toContain('Secure');
        expect(stateCookie).toContain('SameSite=Lax');

        const [row] = await testDb().select().from(oauthStates).limit(1);
        expect(row?.state_sha256).toBe(await sha256Text(state));
        expect(row?.redirect_to).toBe('/');
        expect(await countRows('usage')).toBe(0);
    });

    it('keeps OAuth redirect destinations local', async () => {
        const browser = new Browser();
        const response = await browser.get(
            `/auth/github?redirect_to=${encodeURIComponent('https://evil.example/steal')}`,
        );
        const state = authorizeState(response);
        const [row] = await testDb()
            .select({ redirect_to: oauthStates.redirect_to })
            .from(oauthStates)
            .where(eq(oauthStates.state_sha256, await sha256Text(state)))
            .limit(1);
        expect(row?.redirect_to).toBe('/');
    });

    it('completes callback, discards the GitHub token, and refuses replay', async () => {
        const browser = new Browser();
        const code = 'code-success';
        const accessToken = `gho_discard_me_${crypto.randomUUID()}`;
        addGithubOAuthLogin(code, accessToken, {
            id: 4242,
            login: 'octocat',
            avatar_url: 'https://avatars.example/u/4242',
        });
        const started = await startLogin(browser);
        const callback = await completeLogin(browser, code, started.state);
        expect(callback.status).toBe(303);
        expect(callback.headers.get('location')).toBe('/');
        expect(callback.headers.get('Access-Control-Allow-Origin')).toBeNull();

        const sessionCookie = callback.headers
            .getSetCookie()
            .find((cookie) => cookie.startsWith('rut_session='));
        expect(sessionCookie).toContain('HttpOnly');
        expect(sessionCookie).toContain('Secure');
        const rawSession = browser.cookies.get('rut_session') ?? '';
        expect(rawSession.length).toBeGreaterThan(20);

        const [sessionRow] = await testDb().select().from(sessions).limit(1);
        expect(sessionRow?.token_sha256).toBe(await sha256Text(rawSession));
        expect(sessionRow?.user_id).toBe('4242');
        expect(sessionRow?.csrf_token).toBeTruthy();

        const [userRow] = await testDb().select().from(users).limit(1);
        expect(userRow).toMatchObject({ github_id: '4242', login: 'octocat' });
        expect(await countRows('oauth_states')).toBe(0);

        const exchangeCalls = getGithubOAuthCalls().filter(
            (call) => call.url === 'https://github.com/login/oauth/access_token',
        );
        expect(exchangeCalls).toHaveLength(1);
        expect(exchangeCalls[0]?.body).toContain('client_secret=test-client-secret');
        const userCalls = getGithubOAuthCalls().filter(
            (call) => call.url === 'https://api.github.com/user',
        );
        expect(userCalls[0]?.authorization).toBe(`Bearer ${accessToken}`);

        const sessionResponse = await browser.get('/api/session');
        expect(await sessionResponse.json()).toMatchObject({ user: { login: 'octocat' } });
        expect(await dumpAllTables()).not.toContain(accessToken);

        const replay = await browser.fetch(
            `/auth/github/callback?code=${code}&state=${started.state}`,
            { headers: { Cookie: `rut_oauth_state=${encodeURIComponent(started.state)}` } },
        );
        expect(replay.status).toBe(303);
        expect(replay.headers.get('location')).toBe('/auth/error?code=invalid_state');
        expect(await countRows('sessions')).toBe(1);
    });

    it('rejects missing, mismatched, and expired OAuth state before exchanging code', async () => {
        addGithubOAuthLogin('code-state', 'token-state', { id: 1, login: 'state' });
        const browser = new Browser();
        const started = await startLogin(browser);

        const noCookie = await new Browser().get(
            `/auth/github/callback?code=code-state&state=${started.state}`,
        );
        expect(noCookie.status).toBe(303);
        expect(noCookie.headers.get('location')).toBe('/auth/error?code=invalid_state');
        const mismatched = await browser.get(
            `/auth/github/callback?code=code-state&state=${started.state}-other`,
        );
        expect(mismatched.status).toBe(303);
        expect(mismatched.headers.get('location')).toBe('/auth/error?code=invalid_state');

        const stateHash = await sha256Text(started.state);
        await testDb()
            .update(oauthStates)
            .set({ expires_at: Math.floor(Date.now() / 1000) - 1 })
            .where(eq(oauthStates.state_sha256, stateHash));
        expect((await completeLogin(browser, 'code-state', started.state)).status).toBe(303);
        expect(getGithubOAuthCalls()).toHaveLength(0);
    });

    it('sends every OAuth failure to the web error page by code, with no body', async () => {
        const unconfigured = new Browser({ GITHUB_CLIENT_ID: '' });
        const start = await unconfigured.get('/auth/github');
        expect(start.status).toBe(303);
        expect(start.headers.get('location')).toBe('/auth/error?code=oauth_unavailable');
        expect(start.headers.get('cache-control')).toBe('no-store');
        expect(await start.text()).toBe('');

        const callbackUnconfigured = await unconfigured.get('/auth/github/callback?code=x&state=y');
        expect(callbackUnconfigured.status).toBe(303);
        expect(callbackUnconfigured.headers.get('location')).toBe(
            '/auth/error?code=oauth_unavailable',
        );
        expect(callbackUnconfigured.headers.get('cache-control')).toBe('no-store');
        expect(await callbackUnconfigured.text()).toBe('');

        const browser = new Browser();
        const started = await startLogin(browser);
        const noCode = await browser.get(
            `/auth/github/callback?state=${encodeURIComponent(started.state)}`,
        );
        expect(noCode.status).toBe(303);
        expect(noCode.headers.get('location')).toBe('/auth/error?code=missing_code');
        expect(noCode.headers.get('cache-control')).toBe('no-store');
        expect(await noCode.text()).toBe('');

        const restarted = await startLogin(browser);
        const badCode = await completeLogin(browser, 'code-unregistered', restarted.state);
        expect(badCode.status).toBe(303);
        expect(badCode.headers.get('location')).toBe('/auth/error?code=github_unavailable');
        expect(badCode.headers.get('cache-control')).toBe('no-store');
        expect(await badCode.text()).toBe('');
        expect(await countRows('sessions')).toBe(0);
    });
});

describe('API sessions and CSRF', () => {
    it('expires, rejects, and logs out sessions with a cleared cookie', async () => {
        const browser = new Browser();
        await login(browser, 'code-session', { id: 100, login: 'owner' });
        const csrf = await csrfToken(browser);
        const rawSession = browser.cookies.get('rut_session') ?? '';
        const sessionHash = await sha256Text(rawSession);

        await testDb()
            .update(sessions)
            .set({ expires_at: Math.floor(Date.now() / 1000) - 10 })
            .where(eq(sessions.token_sha256, sessionHash));
        const expired = await browser.get('/api/session');
        expect(await expired.json()).toEqual({ user: null, csrfToken: null });
        expect(await countRows('sessions')).toBe(0);

        const expiredCreate = await browser.postJson('/api/packages', { name: 'flow' }, csrf);
        expect(expiredCreate.status).toBe(401);

        await login(browser, 'code-logout', { id: 101, login: 'second' });
        const csrf2 = await csrfToken(browser);
        const logout = await browser.postJson('/api/auth/logout', undefined, csrf2);
        expect(logout.status).toBe(204);
        const cleared = logout.headers.getSetCookie().find((c) => c.startsWith('rut_session='));
        expect(cleared).toContain('Max-Age=0');
        expect(await countRows('sessions')).toBe(0);
        const after = await browser.get('/api/session');
        expect(await after.json()).toEqual({ user: null, csrfToken: null });
    });

    it('rejects missing and cross-session CSRF tokens on every mutation', async () => {
        const alice = new Browser();
        await login(alice, 'code-alice', { id: 100, login: 'alice' });
        const aliceCsrf = await csrfToken(alice);
        const bob = new Browser();
        await login(bob, 'code-bob', { id: 200, login: 'bob' });
        const bobCsrf = await csrfToken(bob);

        for (const token of [undefined, 'not-a-real-token', bobCsrf]) {
            const response = await alice.postJson('/api/packages', { name: 'flow' }, token);
            expect(response.status).toBe(403);
        }
        const created = await alice.postJson('/api/packages', { name: 'flow' }, aliceCsrf);
        expect(created.status).toBe(201);

        const noCsrf = await alice.postJson(
            '/api/packages/flow/publishers',
            {
                repository: 'octo/repo',
                workflow_path: '.github/workflows/publish-package.yml',
            },
            undefined,
        );
        expect(noCsrf.status).toBe(403);
        const cross = await alice.postJson(
            '/api/packages/flow/publishers',
            {
                repository: 'octo/repo',
                workflow_path: '.github/workflows/publish-package.yml',
            },
            bobCsrf,
        );
        expect(cross.status).toBe(403);
    });

    it('never accepts a GitHub OIDC token as a human session', async () => {
        const token = await mintToken();
        const response = await requestWithEnv(
            '/api/session',
            { headers: { Authorization: `Bearer ${token}` } },
            OAUTH_ENV,
        );
        expect(response.status).toBe(200);
        expect(await response.json()).toEqual({ user: null, csrfToken: null });
        const create = await requestWithEnv(
            '/api/packages',
            {
                method: 'POST',
                headers: {
                    Authorization: `Bearer ${token}`,
                    'Content-Type': 'application/json',
                },
                body: JSON.stringify({ name: 'flow' }),
            },
            OAUTH_ENV,
        );
        expect(create.status).toBe(401);
    });

    it('charges manage and download budgets while exempting OAuth start', async () => {
        const zero = new Browser({ HOURLY_LIMIT: '0' });
        const start = await zero.get('/auth/github');
        expect(start.status).toBe(302);
        expect(await countRows('usage')).toBe(0);
        const session = await zero.get('/api/session');
        expect(session.status).toBe(429);
        expect(session.headers.get('Retry-After')).toMatch(/^\d+$/);
        expect(session.headers.get('Access-Control-Allow-Origin')).toBeNull();

        const browser = new Browser({ HOURLY_LIMIT: '1' });
        addGithubOAuthLogin('code-budget', 'token-budget', { id: 300, login: 'budget' });
        const started = await startLogin(browser);
        expect((await completeLogin(browser, 'code-budget', started.state)).status).toBe(303);
        expect((await browser.get('/api/session')).status).toBe(429);

        await seedPackage('flow');
        expect((await browser.get('/api/packages/flow')).status).toBe(200);
        const usageRows = await testDb()
            .select({ action: usage.action, count: usage.count })
            .from(usage)
            .orderBy(usage.action);
        expect(usageRows).toEqual([
            { action: 'download', count: 1 },
            { action: 'manage', count: 1 },
        ]);
    });
});

describe('package control plane API', () => {
    it('creates packages for the logged-in user and rejects duplicates and invalid names', async () => {
        const alice = new Browser();
        await login(alice, 'code-alice', { id: 100, login: 'alice' });
        const csrf = await csrfToken(alice);
        const created = await alice.postJson('/api/packages', { name: 'flow' }, csrf);
        expect(created.status).toBe(201);
        expect(await created.json()).toEqual({ package: { name: 'flow' } });

        const [pkgRow] = await testDb().select().from(packages).where(eq(packages.name, 'flow'));
        expect(pkgRow?.owner_github_id).toBe('100');
        const list = await alice.get('/api/packages');
        expect(await list.json()).toMatchObject({ packages: [{ name: 'flow' }] });

        expect((await alice.postJson('/api/packages', { name: 'flow' }, csrf)).status).toBe(409);
        const bob = new Browser();
        await login(bob, 'code-bob', { id: 200, login: 'bob' });
        const bobCsrf = await csrfToken(bob);
        expect((await bob.postJson('/api/packages', { name: 'flow' }, bobCsrf)).status).toBe(409);
        for (const badName of ['BadName', '1flow', 'with-dash', '', 'a'.repeat(65)]) {
            const response = await bob.postJson('/api/packages', { name: badName }, bobCsrf);
            expect(response.status, badName).toBe(400);
        }
        expect(await countRows('packages')).toBe(1);
    });

    it('enforces ownership and applies trusted publishers immediately through add and revoke', async () => {
        const alice = new Browser();
        await login(alice, 'code-alice', { id: 100, login: 'alice' });
        const aliceCsrf = await csrfToken(alice);
        await alice.postJson('/api/packages', { name: 'flow' }, aliceCsrf);

        const fields = {
            repository: 'Octo/Repo',
            workflow_path: '.github/workflows/publish-package.yml',
            environment: 'production',
        };
        const added = await alice.postJson('/api/packages/flow/publishers', fields, aliceCsrf);
        expect(added.status).toBe(201);
        const [publisher] = await testDb().select().from(trustedPublishers).limit(1);
        expect(publisher).toMatchObject({
            package: 'flow',
            repository: 'octo/repo',
            workflow_path: '.github/workflows/publish-package.yml',
            environment: 'production',
        });
        const access = await accessRequest(
            'flow',
            await mintToken({
                environment: 'production',
                workflow_ref:
                    'octo/repo/.github/workflows/publish-package.yml@refs/tags/flow@v1.0.0',
            }),
        );
        expect(await access.json()).toEqual({ exists: true, can_publish: true });

        const bob = new Browser();
        await login(bob, 'code-bob', { id: 200, login: 'bob' });
        const bobCsrf = await csrfToken(bob);
        const bobAdd = await bob.postJson(
            '/api/packages/flow/publishers',
            { repository: 'bob/repo', workflow_path: '.github/workflows/publish-package.yml' },
            bobCsrf,
        );
        expect(bobAdd.status).toBe(403);
        const bobRemove = await bob.postJson(
            `/api/packages/flow/publishers/${publisher?.id ?? ''}/remove`,
            undefined,
            bobCsrf,
        );
        expect(bobRemove.status).toBe(403);

        const removed = await alice.postJson(
            `/api/packages/flow/publishers/${publisher?.id ?? ''}/remove`,
            undefined,
            aliceCsrf,
        );
        expect(removed.status).toBe(204);
        expect(await countRows('trusted_publishers')).toBe(0);
    });

    it('serves public package details with versions, publishers, and security headers', async () => {
        const alice = new Browser();
        await login(alice, 'code-alice', { id: 100, login: 'alice' });
        const csrf = await csrfToken(alice);
        await alice.postJson('/api/packages', { name: 'flow' }, csrf);
        const bytes = bytesOf('release bytes');
        await seedVersion('flow', '1.2.3', bytes);
        await alice.postJson(
            '/api/packages/flow/publishers',
            { repository: 'octo/repo', workflow_path: '.github/workflows/publish-package.yml' },
            csrf,
        );

        const response = await new Browser().get('/api/packages/flow');
        expect(response.status).toBe(200);
        expect(response.headers.get('Access-Control-Allow-Origin')).toBeNull();
        expect(response.headers.get('X-Content-Type-Options')).toBe('nosniff');
        const body = (await response.json()) as {
            package: { name: string; owner_login: string };
            versions: Array<{ version: string; url: string; sha256: string }>;
            publishers: Array<{ repository: string }>;
            viewer: { login: string | null; can_manage: boolean };
        };
        expect(body.package).toMatchObject({ name: 'flow', owner_login: 'alice' });
        expect(body.versions).toHaveLength(1);
        expect(body.versions[0]).toMatchObject({
            version: '1.2.3',
            url: `${env.PUBLIC_ORIGIN}/api/v1/packages/flow/versions/1.2.3/pkg.zip`,
        });
        expect(body.publishers).toMatchObject([{ repository: 'octo/repo' }]);
        expect(body.viewer).toEqual({ login: null, can_manage: false });

        const ownerView = await alice.get('/api/packages/flow');
        expect(((await ownerView.json()) as { viewer: unknown }).viewer).toEqual({
            login: 'alice',
            can_manage: true,
        });
        expect((await new Browser().get('/api/packages/missing')).status).toBe(404);
    });
});
