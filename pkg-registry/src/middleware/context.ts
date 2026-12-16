import type { MiddlewareHandler } from 'hono';
import { createCx } from '../cx';
import type { AppEnv } from '../env';
import type { Clock } from '../logics/clock';
import type { OidcVerifier } from '../logics/oidc';
import { createStorage, type Storage } from '../storages';

export interface ContextDependencies {
    clock: Clock;
    oidc: OidcVerifier;
    storage?: (d1: D1Database) => Storage;
}

export function provideContext(deps: ContextDependencies): MiddlewareHandler<AppEnv> {
    const storage = deps.storage ?? createStorage;
    return async (c, next) => {
        c.set(
            'cx',
            createCx({
                env: c.env,
                clock: deps.clock,
                oidc: deps.oidc,
                storage: storage(c.env.DB),
            }),
        );
        await next();
    };
}
