import { importJWK, type JWK, SignJWT } from 'jose';

export const GITHUB_ISSUER = 'https://token.actions.githubusercontent.com';
export const GITHUB_JWKS_URL = 'https://token.actions.githubusercontent.com/.well-known/jwks';
export const TEST_KID = 'local-test-key';
export const DEFAULT_REPOSITORY = 'octo/repo';
export const DEFAULT_WORKFLOW_PATH = '.github/workflows/publish-package.yml';
export const DEFAULT_WORKFLOW_REF = `${DEFAULT_REPOSITORY}/${DEFAULT_WORKFLOW_PATH}@refs/tags/flow@v1.0.0`;

interface FixtureKeys {
    kid: string;
    signingKey: CryptoKey;
    jwks: { keys: JWK[] };
}

interface FixtureState {
    keys?: Promise<FixtureKeys>;
    fetchMockInstalled: boolean;
    jwksFetchCount: number;
    originalFetch?: typeof fetch;
}

const STATE_KEY = Symbol.for('rut.pkg-registry.test.oidc-fixture');
const globals = globalThis as Record<PropertyKey, unknown>;

function state(): FixtureState {
    const existing = globals[STATE_KEY] as FixtureState | undefined;
    if (existing !== undefined) {
        return existing;
    }
    const created: FixtureState = { fetchMockInstalled: false, jwksFetchCount: 0 };
    globals[STATE_KEY] = created;
    return created;
}

async function generateKeys(): Promise<FixtureKeys> {
    const pair = (await crypto.subtle.generateKey(
        {
            name: 'RSASSA-PKCS1-v1_5',
            modulusLength: 2048,
            publicExponent: new Uint8Array([1, 0, 1]),
            hash: 'SHA-256',
        },
        true,
        ['sign', 'verify'],
    )) as CryptoKeyPair;
    const privateJwk = await crypto.subtle.exportKey('jwk', pair.privateKey);
    const publicJwk = await crypto.subtle.exportKey('jwk', pair.publicKey);
    const kid = `${TEST_KID}-${crypto.randomUUID()}`;
    const publicKey: JWK = { ...publicJwk, kid, alg: 'RS256', use: 'sig' };
    const privateKey: JWK = { ...privateJwk, kid, alg: 'RS256', use: 'sig' };
    const signingKey = await importJWK(privateKey, 'RS256');
    if (signingKey instanceof Uint8Array) {
        throw new Error('expected an asymmetric signing key');
    }
    return { kid, signingKey, jwks: { keys: [publicKey] } };
}

export function getFixtureKeys(): Promise<FixtureKeys> {
    const current = state();
    if (current.keys === undefined) {
        current.keys = generateKeys();
    }
    return current.keys;
}

export function installOidcFetchMock(): void {
    const current = state();
    if (current.fetchMockInstalled) {
        return;
    }
    current.fetchMockInstalled = true;
    const original = globalThis.fetch;
    current.originalFetch = original;
    globalThis.fetch = (async (
        input: Parameters<typeof fetch>[0],
        init?: Parameters<typeof fetch>[1],
    ): Promise<Response> => {
        const url =
            typeof input === 'string'
                ? input
                : input instanceof URL
                  ? input.href
                  : input instanceof Request
                    ? input.url
                    : String(input);
        if (url === GITHUB_JWKS_URL) {
            current.jwksFetchCount += 1;
            const keys = await getFixtureKeys();
            return new Response(JSON.stringify(keys.jwks), {
                status: 200,
                headers: { 'Content-Type': 'application/json' },
            });
        }
        return original(input, init);
    }) as typeof fetch;
}

export function getJwksFetchCount(): number {
    return state().jwksFetchCount;
}

export interface SignTokenOptions {
    issuer?: string | null;
    audience?: string | string[] | null;
    kid?: string;
    exp?: number;
    nbf?: number;
    iat?: number;
    omitExp?: boolean;
    tamperSignature?: boolean;
}

export async function signGithubToken(
    claims: Record<string, unknown>,
    options: SignTokenOptions = {},
): Promise<string> {
    const keys = await getFixtureKeys();
    const now = Math.floor(Date.now() / 1000);
    const payload: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(claims)) {
        if (value !== undefined) {
            payload[key] = value;
        }
    }
    const jwt = new SignJWT(payload)
        .setProtectedHeader({ alg: 'RS256', kid: options.kid ?? keys.kid, typ: 'JWT' })
        .setIssuedAt(options.iat ?? now - 10);
    if (options.issuer !== null) {
        jwt.setIssuer(options.issuer ?? GITHUB_ISSUER);
    }
    if (options.audience !== null && options.audience !== undefined) {
        jwt.setAudience(options.audience);
    }
    if (!options.omitExp) {
        jwt.setExpirationTime(options.exp ?? now + 300);
    }
    if (options.nbf !== undefined) {
        jwt.setNotBefore(options.nbf);
    }
    const signed = await jwt.sign(keys.signingKey);
    if (!options.tamperSignature) {
        return signed;
    }
    const parts = signed.split('.');
    const signature = parts[2];
    const first = signature[0] === 'A' ? 'B' : 'A';
    parts[2] = `${first}${signature.slice(1)}`;
    return parts.join('.');
}

export function githubClaims(overrides: Record<string, unknown> = {}): Record<string, unknown> {
    const claims: Record<string, unknown> = {
        sub: 'repo:octo/repo:ref:refs/tags/flow@v1.0.0',
        repository: DEFAULT_REPOSITORY,
        repository_id: '12345',
        repository_owner_id: '67890',
        workflow_ref: DEFAULT_WORKFLOW_REF,
        run_id: '999',
        ...overrides,
    };
    for (const [key, value] of Object.entries(claims)) {
        if (value === undefined) {
            delete claims[key];
        }
    }
    return claims;
}
