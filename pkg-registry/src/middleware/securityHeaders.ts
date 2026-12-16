import type { MiddlewareHandler } from 'hono';
import type { AppEnv } from '../env';
import { applySecurityHeaders } from '../logics/security';

export function createSecurityHeaders(): MiddlewareHandler<AppEnv> {
    return async (c, next) => {
        await next();
        applySecurityHeaders(c.res);
    };
}
