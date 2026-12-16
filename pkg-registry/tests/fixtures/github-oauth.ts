export interface GithubOAuthProfile {
    id: number;
    login: string;
    avatar_url?: string | null;
}

export interface GithubOAuthCall {
    url: string;
    method: string;
    authorization: string | null;
    body: string | null;
}

interface OAuthLogin {
    token: string;
    profile: GithubOAuthProfile;
}

interface FixtureState {
    installed: boolean;
    calls: GithubOAuthCall[];
    logins: Map<string, OAuthLogin>;
    issuedTokens: Map<string, GithubOAuthProfile>;
}

const STATE_KEY = Symbol.for('rut.pkg-registry.test.github-oauth-fixture');
const globals = globalThis as Record<PropertyKey, unknown>;

const TOKEN_EXCHANGE_URL = 'https://github.com/login/oauth/access_token';
const USER_URL = 'https://api.github.com/user';

function state(): FixtureState {
    const existing = globals[STATE_KEY] as FixtureState | undefined;
    if (existing !== undefined) {
        return existing;
    }
    const created: FixtureState = {
        installed: false,
        calls: [],
        logins: new Map(),
        issuedTokens: new Map(),
    };
    globals[STATE_KEY] = created;
    return created;
}

function requestUrl(input: Parameters<typeof fetch>[0]): string {
    if (typeof input === 'string') {
        return input;
    }
    if (input instanceof URL) {
        return input.href;
    }
    if (input instanceof Request) {
        return input.url;
    }
    return String(input);
}

function requestBody(init: Parameters<typeof fetch>[1]): string | null {
    if (init?.body === undefined || init.body === null) {
        return null;
    }
    if (typeof init.body === 'string') {
        return init.body;
    }
    if (init.body instanceof URLSearchParams) {
        return init.body.toString();
    }
    return null;
}

export function addGithubOAuthLogin(
    code: string,
    token: string,
    profile: GithubOAuthProfile,
): void {
    state().logins.set(code, { token, profile });
}

export function installGithubOAuthFetchMock(): void {
    const current = state();
    if (current.installed) {
        return;
    }
    current.installed = true;
    const original = globalThis.fetch;
    globalThis.fetch = (async (
        input: Parameters<typeof fetch>[0],
        init?: Parameters<typeof fetch>[1],
    ): Promise<Response> => {
        const url = requestUrl(input);
        const headers = new Headers(init?.headers ?? undefined);
        const authorization = headers.get('authorization');
        const method = (init?.method ?? 'GET').toUpperCase();
        const body = requestBody(init);

        if (url === TOKEN_EXCHANGE_URL) {
            current.calls.push({ url, method, authorization, body });
            const params = new URLSearchParams(body ?? '');
            const code = params.get('code') ?? '';
            const login = current.logins.get(code);
            if (login === undefined) {
                return new Response(JSON.stringify({ error: 'bad_verification_code' }), {
                    status: 200,
                    headers: { 'Content-Type': 'application/json' },
                });
            }
            current.issuedTokens.set(login.token, login.profile);
            return new Response(
                JSON.stringify({
                    access_token: login.token,
                    token_type: 'bearer',
                    scope: 'read:user',
                }),
                {
                    status: 200,
                    headers: { 'Content-Type': 'application/json' },
                },
            );
        }

        if (url === USER_URL) {
            current.calls.push({ url, method, authorization, body });
            const match = /^Bearer\s+(\S+)$/i.exec((authorization ?? '').trim());
            const token = match ? match[1] : null;
            const profile = token === null ? undefined : current.issuedTokens.get(token);
            if (profile === undefined) {
                return new Response(JSON.stringify({ message: 'Bad credentials' }), {
                    status: 401,
                    headers: { 'Content-Type': 'application/json' },
                });
            }
            return new Response(
                JSON.stringify({
                    id: profile.id,
                    login: profile.login,
                    avatar_url: profile.avatar_url ?? null,
                }),
                {
                    status: 200,
                    headers: { 'Content-Type': 'application/json' },
                },
            );
        }

        return original(input, init);
    }) as typeof fetch;
}

export function resetGithubOAuthFetchMock(): void {
    const current = state();
    current.calls = [];
    current.logins.clear();
    current.issuedTokens.clear();
}

export function getGithubOAuthCalls(): GithubOAuthCall[] {
    return state().calls;
}
