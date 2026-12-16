import type { Context, Handler, MiddlewareHandler, Next } from 'hono';
import type { AppEnv, Cx, Env } from './env';
import { getHourlyLimit, getMaxPackageBytes } from './logics/budget';
import type { Clock } from './logics/clock';
import type { OidcVerifier } from './logics/oidc';
import type { Storage } from './storages';

export function createCx(input: {
    env: Env;
    clock: Clock;
    oidc: OidcVerifier;
    storage: Storage;
}): Cx {
    return {
        env: input.env,
        logics: {
            clock: input.clock,
            oidc: input.oidc,
            budget: {
                hourlyLimit: () => getHourlyLimit(input.env),
                maxPackageBytes: () => getMaxPackageBytes(input.env),
            },
        },
        storage: input.storage,
        viewer: null,
        oidcIdentity: null,
    };
}

export function cxOf(c: Context<AppEnv>): Cx {
    return c.get('cx');
}

export function cxMiddleware(
    // biome-ignore lint/suspicious/noConfusingVoidType: Hono middleware handlers finish by calling next() and may return no response.
    handler: (cx: Cx, c: Context<AppEnv>, next: Next) => Promise<Response | void>,
): MiddlewareHandler<AppEnv> {
    return (c, next) => handler(cxOf(c), c, next);
}

export function cxHandler(
    handler: (cx: Cx, c: Context<AppEnv>) => Promise<Response> | Response,
): Handler<AppEnv> {
    return (c) => handler(cxOf(c), c);
}
