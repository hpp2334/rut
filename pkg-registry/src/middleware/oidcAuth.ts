import type { MiddlewareHandler } from 'hono';
import { cxMiddleware } from '../cx';
import type { AppEnv } from '../env';
import { errorResponse } from '../logics/security';

function extractBearerToken(authorization: string | null): string | null {
    if (authorization === null) {
        return null;
    }
    const match = /^Bearer\s+(\S+)$/i.exec(authorization.trim());
    return match ? match[1] : null;
}

function unauthorized(): Response {
    return errorResponse(401, 'unauthorized', 'Valid GitHub OIDC token required.', {
        'WWW-Authenticate': 'Bearer',
    });
}

export function createOidcAuth(): MiddlewareHandler<AppEnv> {
    return cxMiddleware(async (cx, c, next) => {
        const token = extractBearerToken(c.req.header('authorization') ?? null);
        if (token === null) {
            return unauthorized();
        }
        try {
            cx.oidcIdentity = await cx.logics.oidc.verify(
                token,
                cx.env.PUBLIC_ORIGIN,
                cx.logics.clock,
            );
        } catch {
            return unauthorized();
        }
        await next();
    });
}
