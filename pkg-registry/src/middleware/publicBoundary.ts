import type { MiddlewareHandler } from 'hono';
import type { AppEnv } from '../env';
import { applyCors, corsHeaders, errorResponse } from '../logics/security';

export function createPublicBoundary(): MiddlewareHandler<AppEnv> {
    return async (c, next) => {
        try {
            await next();
            return applyCors(c.res);
        } catch (error) {
            console.error(error);
            return applyCors(errorResponse(500, 'internal_error', 'Internal server error.'));
        }
    };
}

export function preflight(): Response {
    return new Response(null, { status: 204, headers: corsHeaders() });
}
