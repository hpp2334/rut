import { createRemoteJWKSet, jwtVerify } from 'jose';
import type { Clock } from './clock';
import { createOidcClaimsSchema, GITHUB_OIDC_ISSUER } from './schemas';

export { GITHUB_OIDC_ISSUER };

export const GITHUB_OIDC_JWKS_URL = 'https://token.actions.githubusercontent.com/.well-known/jwks';

const CLOCK_TOLERANCE_SECONDS = 60;

export interface OidcIdentity {
    repository: string;
    repositoryId: string;
    repositoryOwnerId: string;
    workflowRef: string;
    runId: string;
    environment: string;
}

export class OidcTokenError extends Error {
    constructor(message: string) {
        super(message);
        this.name = 'OidcTokenError';
    }
}

export interface OidcVerifier {
    verify(token: string, publicOrigin: string, clock: Clock): Promise<OidcIdentity>;
}

export interface GithubOidcVerifierOptions {
    jwksUrl?: string;
    cooldownMs?: number;
    cacheMaxAgeMs?: number;
    timeoutMs?: number;
}

export function createGithubOidcVerifier(options: GithubOidcVerifierOptions = {}): OidcVerifier {
    const githubJwks = createRemoteJWKSet(new URL(options.jwksUrl ?? GITHUB_OIDC_JWKS_URL), {
        cooldownDuration: options.cooldownMs ?? 30_000,
        cacheMaxAge: options.cacheMaxAgeMs ?? 600_000,
        timeoutDuration: options.timeoutMs ?? 5_000,
    });

    return {
        async verify(token, publicOrigin, clock) {
            let payload: unknown;
            try {
                const verified = await jwtVerify(token, githubJwks, {
                    issuer: GITHUB_OIDC_ISSUER,
                    audience: publicOrigin,
                    algorithms: ['RS256'],
                    clockTolerance: CLOCK_TOLERANCE_SECONDS,
                    currentDate: new Date(clock.now()),
                });
                payload = verified.payload;
            } catch {
                throw new OidcTokenError('invalid token');
            }

            const claims = createOidcClaimsSchema(publicOrigin).safeParse(payload);
            if (!claims.success) {
                throw new OidcTokenError('invalid token claims');
            }
            return claims.data;
        },
    };
}
