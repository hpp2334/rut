import type { Context } from 'hono';
import { Hono } from 'hono';
import type { z } from 'zod';
import { cxHandler } from '../cx';
import type { AppEnv, Cx } from '../env';
import {
    CreatePackageRequestSchema,
    CreatePublisherRequestSchema,
    GithubProfileSchema,
    GithubTokenResponseSchema,
    hasControlCharacter,
    OAuthCodeSchema,
    OAuthStateSchema,
    PackageNameSchema,
} from '../logics/schemas';
import {
    clearCookie,
    errorResponse,
    jsonResponse,
    OAUTH_STATE_COOKIE_NAME,
    OAUTH_STATE_TTL_SECONDS,
    parseCookies,
    randomToken,
    redirectResponse,
    SESSION_COOKIE_NAME,
    SESSION_TTL_SECONDS,
    serializeCookie,
    sha256Text,
    timingSafeEqualString,
} from '../logics/security';
import { createRateLimit } from '../middleware/rateLimit';
import { createRequireApiSession, createSessionViewer } from '../middleware/sessionAuth';
import { versionMetadata } from '../storages';

function oauthError(status: number, title: string, message: string): Response {
    return new Response(
        `<!doctype html><html lang="en"><head><meta charset="utf-8"><title>${title}</title></head><body><main><h1>${title}</h1><p>${message}</p><p><a href="/">Return to the registry</a></p></main></body></html>`,
        {
            status,
            headers: {
                'Content-Type': 'text/html; charset=UTF-8',
                'Cache-Control': 'no-store',
            },
        },
    );
}

function sanitizeRedirectTo(value: string | undefined): string {
    if (value === undefined) {
        return '/';
    }
    if (
        !value.startsWith('/') ||
        value.startsWith('//') ||
        value.includes('\\') ||
        value.length > 2048 ||
        hasControlCharacter(value)
    ) {
        return '/';
    }
    return value;
}

async function fetchGithubProfileFromCode(
    code: string,
    clientId: string,
    clientSecret: string,
    redirectUri: string,
): Promise<{ githubId: string; login: string; avatarUrl: string | null }> {
    const tokenResponse = await fetch('https://github.com/login/oauth/access_token', {
        method: 'POST',
        headers: {
            Accept: 'application/json',
            'Content-Type': 'application/x-www-form-urlencoded',
        },
        body: new URLSearchParams({
            client_id: clientId,
            client_secret: clientSecret,
            code,
            redirect_uri: redirectUri,
        }).toString(),
    });
    if (!tokenResponse.ok) {
        throw new Error('GitHub token exchange failed');
    }
    const tokenBody = GithubTokenResponseSchema.safeParse(await tokenResponse.json());
    if (!tokenBody.success) {
        throw new Error('GitHub token exchange returned no token');
    }
    const accessToken = tokenBody.data.access_token;
    const userResponse = await fetch('https://api.github.com/user', {
        headers: {
            Authorization: `Bearer ${accessToken}`,
            Accept: 'application/vnd.github+json',
            'User-Agent': 'rut-pkg-registry',
        },
    });
    if (!userResponse.ok) {
        throw new Error('GitHub user request failed');
    }
    const profile = GithubProfileSchema.safeParse(await userResponse.json());
    if (!profile.success) {
        throw new Error('invalid GitHub profile');
    }
    return {
        githubId: profile.data.id,
        login: profile.data.login,
        avatarUrl: profile.data.avatar_url ?? null,
    };
}

async function readJson<T>(
    c: Context<AppEnv>,
    schema: z.ZodType<T>,
): Promise<{ ok: true; data: T } | { ok: false; response: Response }> {
    let body: unknown;
    try {
        body = await c.req.json();
    } catch {
        return {
            ok: false,
            response: errorResponse(400, 'invalid_json', 'Request body must be valid JSON.'),
        };
    }
    const parsed = schema.safeParse(body);
    if (!parsed.success) {
        return {
            ok: false,
            response: errorResponse(
                400,
                'invalid_request',
                parsed.error.issues[0]?.message ?? 'Invalid request.',
            ),
        };
    }
    return { ok: true, data: parsed.data };
}

async function oauthStartHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const clientId = (cx.env.GITHUB_CLIENT_ID ?? '').trim();
    if (clientId === '') {
        return oauthError(500, 'OAuth unavailable', 'GitHub OAuth is not configured.');
    }
    const rawState = randomToken();
    const stateSha256 = await sha256Text(rawState);
    const nowSeconds = Math.floor(cx.logics.clock.now() / 1000);
    const redirectTo = sanitizeRedirectTo(c.req.query('redirect_to'));
    await cx.storage.oauth.createOAuthState(
        stateSha256,
        redirectTo,
        nowSeconds + OAUTH_STATE_TTL_SECONDS,
    );

    const authorizeUrl = new URL('https://github.com/login/oauth/authorize');
    authorizeUrl.searchParams.set('client_id', clientId);
    authorizeUrl.searchParams.set('redirect_uri', `${cx.env.PUBLIC_ORIGIN}/auth/github/callback`);
    authorizeUrl.searchParams.set('scope', 'read:user');
    authorizeUrl.searchParams.set('state', rawState);

    const response = redirectResponse(authorizeUrl.toString(), 302);
    response.headers.append(
        'Set-Cookie',
        serializeCookie(OAUTH_STATE_COOKIE_NAME, rawState, {
            maxAge: OAUTH_STATE_TTL_SECONDS,
        }),
    );
    return response;
}

async function oauthCallbackHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const clientId = (cx.env.GITHUB_CLIENT_ID ?? '').trim();
    const clientSecret = cx.env.GITHUB_CLIENT_SECRET ?? '';
    if (clientId === '' || clientSecret === '') {
        return oauthError(500, 'OAuth unavailable', 'GitHub OAuth is not configured.');
    }
    const parsedQueryState = OAuthStateSchema.safeParse(c.req.query('state') ?? '');
    const cookies = parseCookies(c.req.header('cookie') ?? null);
    const cookieState = cookies.get(OAUTH_STATE_COOKIE_NAME) ?? '';
    if (
        !parsedQueryState.success ||
        cookieState === '' ||
        !timingSafeEqualString(parsedQueryState.data, cookieState)
    ) {
        return oauthError(
            400,
            'Invalid OAuth state',
            'The login request is invalid or has expired.',
        );
    }

    const stateSha256 = await sha256Text(parsedQueryState.data);
    const nowSeconds = Math.floor(cx.logics.clock.now() / 1000);
    const stateRow = await cx.storage.oauth.consumeOAuthState(stateSha256);
    if (stateRow === null || stateRow.expires_at === null || !(stateRow.expires_at > nowSeconds)) {
        return oauthError(
            400,
            'Invalid OAuth state',
            'The login request is invalid or has expired.',
        );
    }
    const parsedCode = OAuthCodeSchema.safeParse(c.req.query('code') ?? '');
    if (!parsedCode.success) {
        return oauthError(400, 'Missing authorization code', 'GitHub did not return a code.');
    }

    let profile: { githubId: string; login: string; avatarUrl: string | null };
    try {
        profile = await fetchGithubProfileFromCode(
            parsedCode.data,
            clientId,
            clientSecret,
            `${cx.env.PUBLIC_ORIGIN}/auth/github/callback`,
        );
    } catch {
        return oauthError(
            502,
            'GitHub login failed',
            'The GitHub authorization could not be completed.',
        );
    }

    const sessionNow = Math.floor(cx.logics.clock.now() / 1000);
    const user = await cx.storage.user.upsertUser(profile, sessionNow);
    const rawSessionToken = randomToken();
    const sessionTokenSha256 = await sha256Text(rawSessionToken);
    const csrfToken = randomToken();
    await cx.storage.session.createSession({
        token_sha256: sessionTokenSha256,
        user_id: user.github_id,
        csrf_token: csrfToken,
        created_at: sessionNow,
        expires_at: sessionNow + SESSION_TTL_SECONDS,
    });

    const response = redirectResponse(stateRow.redirect_to, 303);
    response.headers.append(
        'Set-Cookie',
        serializeCookie(SESSION_COOKIE_NAME, rawSessionToken, {
            maxAge: SESSION_TTL_SECONDS,
        }),
    );
    response.headers.append('Set-Cookie', clearCookie(OAUTH_STATE_COOKIE_NAME));
    return response;
}

async function sessionHandler(cx: Cx): Promise<Response> {
    const viewer = cx.viewer;
    return jsonResponse(
        {
            user: viewer === null ? null : { login: viewer.user.login },
            csrfToken: viewer?.session.csrf_token ?? null,
        },
        200,
        { 'Cache-Control': 'no-store' },
    );
}

async function logoutHandler(cx: Cx): Promise<Response> {
    const viewer = cx.viewer;
    if (viewer === null) {
        return errorResponse(401, 'unauthorized', 'Sign in required.');
    }
    await cx.storage.session.deleteSession(viewer.session.token_sha256);
    const response = new Response(null, { status: 204 });
    response.headers.append('Set-Cookie', clearCookie(SESSION_COOKIE_NAME));
    return response;
}

async function listPackagesHandler(cx: Cx): Promise<Response> {
    const viewer = cx.viewer;
    if (viewer === null) {
        return errorResponse(401, 'unauthorized', 'Sign in required.');
    }
    const packages = await cx.storage.package.listPackagesByOwner(viewer.user.github_id);
    return jsonResponse({ packages }, 200, { 'Cache-Control': 'no-store' });
}

async function createPackageHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const viewer = cx.viewer;
    if (viewer === null) {
        return errorResponse(401, 'unauthorized', 'Sign in required.');
    }
    const body = await readJson(c, CreatePackageRequestSchema);
    if (!body.ok) {
        return body.response;
    }
    const createdAt = Math.floor(cx.logics.clock.now() / 1000);
    const created = await cx.storage.package.createPackage(
        body.data.name,
        viewer.user.github_id,
        createdAt,
    );
    if (!created) {
        return errorResponse(409, 'package_exists', 'That package name already exists.');
    }
    return jsonResponse({ package: { name: body.data.name } }, 201);
}

async function packageDetailsHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const parsedPkg = PackageNameSchema.safeParse(c.req.param('pkg') ?? '');
    if (!parsedPkg.success) {
        return errorResponse(400, 'invalid_package', 'That package name is not valid.');
    }
    const pkg = parsedPkg.data;
    const pkgRow = await cx.storage.package.getPackage(pkg);
    if (pkgRow === null) {
        return errorResponse(404, 'package_not_found', 'That package does not exist.');
    }
    const owner = await cx.storage.user.getUser(pkgRow.owner_github_id);
    const versions = await cx.storage.version.listVersions(pkg);
    const publishers = await cx.storage.publisher.getTrustedPublishers(pkg);
    const viewer = cx.viewer;
    return jsonResponse(
        {
            package: {
                name: pkg,
                owner_login: owner?.login ?? pkgRow.owner_github_id,
                created_at: pkgRow.created_at,
            },
            versions: versions.map((row) => versionMetadata(row, cx.env.PUBLIC_ORIGIN)),
            publishers: publishers.map((publisher) => ({
                id: publisher.id,
                repository: publisher.repository,
                workflow_path: publisher.workflow_path,
                environment: publisher.environment,
                created_at: publisher.created_at,
            })),
            viewer: {
                login: viewer?.user.login ?? null,
                can_manage: viewer !== null && viewer.user.github_id === pkgRow.owner_github_id,
            },
        },
        200,
        { 'Cache-Control': 'no-store' },
    );
}

async function addPublisherHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const viewer = cx.viewer;
    if (viewer === null) {
        return errorResponse(401, 'unauthorized', 'Sign in required.');
    }
    const parsedPkg = PackageNameSchema.safeParse(c.req.param('pkg') ?? '');
    if (!parsedPkg.success) {
        return errorResponse(400, 'invalid_package', 'That package name is not valid.');
    }
    const pkg = parsedPkg.data;
    const pkgRow = await cx.storage.package.getPackage(pkg);
    if (pkgRow === null) {
        return errorResponse(404, 'package_not_found', 'That package does not exist.');
    }
    if (pkgRow.owner_github_id !== viewer.user.github_id) {
        return errorResponse(
            403,
            'forbidden',
            'Only the package owner can manage trusted publishers.',
        );
    }
    const body = await readJson(c, CreatePublisherRequestSchema);
    if (!body.ok) {
        return body.response;
    }
    const createdAt = Math.floor(cx.logics.clock.now() / 1000);
    const created = await cx.storage.publisher.createTrustedPublisher({
        id: crypto.randomUUID(),
        package: pkg,
        repository: body.data.repository,
        workflow_path: body.data.workflow_path,
        environment: body.data.environment,
        created_at: createdAt,
    });
    if (!created) {
        return errorResponse(
            409,
            'publisher_exists',
            'That repository, workflow path, and environment is already trusted.',
        );
    }
    return jsonResponse({ ok: true }, 201);
}

async function removePublisherHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const viewer = cx.viewer;
    if (viewer === null) {
        return errorResponse(401, 'unauthorized', 'Sign in required.');
    }
    const parsedPkg = PackageNameSchema.safeParse(c.req.param('pkg') ?? '');
    if (!parsedPkg.success) {
        return errorResponse(400, 'invalid_package', 'That package name is not valid.');
    }
    const pkg = parsedPkg.data;
    const pkgRow = await cx.storage.package.getPackage(pkg);
    if (pkgRow === null) {
        return errorResponse(404, 'package_not_found', 'That package does not exist.');
    }
    if (pkgRow.owner_github_id !== viewer.user.github_id) {
        return errorResponse(
            403,
            'forbidden',
            'Only the package owner can manage trusted publishers.',
        );
    }
    const id = c.req.param('id') ?? '';
    if (id === '') {
        return errorResponse(400, 'invalid_publisher', 'A trusted publisher id is required.');
    }
    const deleted = await cx.storage.publisher.deleteTrustedPublisher(pkg, id);
    if (!deleted) {
        return errorResponse(
            404,
            'publisher_not_found',
            'That trusted publisher does not exist on this package.',
        );
    }
    return new Response(null, { status: 204 });
}

export function createWeb(): Hono<AppEnv> {
    const web = new Hono<AppEnv>();
    const manageRateLimit = createRateLimit('manage');
    const downloadRateLimit = createRateLimit('download');
    const sessionViewer = createSessionViewer();
    const requireApiSession = createRequireApiSession();

    web.get('/auth/github', cxHandler(oauthStartHandler));
    web.get('/auth/github/callback', manageRateLimit, cxHandler(oauthCallbackHandler));
    web.post('/api/auth/logout', manageRateLimit, requireApiSession, cxHandler(logoutHandler));
    web.get('/api/session', manageRateLimit, sessionViewer, cxHandler(sessionHandler));
    web.get('/api/packages', manageRateLimit, sessionViewer, cxHandler(listPackagesHandler));
    web.post('/api/packages', manageRateLimit, requireApiSession, cxHandler(createPackageHandler));
    web.get(
        '/api/packages/:pkg',
        downloadRateLimit,
        sessionViewer,
        cxHandler(packageDetailsHandler),
    );
    web.post(
        '/api/packages/:pkg/publishers',
        manageRateLimit,
        requireApiSession,
        cxHandler(addPublisherHandler),
    );
    web.post(
        '/api/packages/:pkg/publishers/:id/remove',
        manageRateLimit,
        requireApiSession,
        cxHandler(removePublisherHandler),
    );

    return web;
}
