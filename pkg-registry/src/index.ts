import { Hono } from 'hono';
import type { AppEnv } from './env';
import { type Clock, createSystemClock } from './logics/clock';
import { createGithubOidcVerifier, type OidcVerifier } from './logics/oidc';
import { applySecurityHeaders, errorResponse } from './logics/security';
import { provideContext } from './middleware/context';
import { createOidcAuth } from './middleware/oidcAuth';
import { createSecurityHeaders } from './middleware/securityHeaders';
import { createOidcApi } from './routes/oidc';
import { createPublicApi } from './routes/public';
import { createWeb } from './routes/web';
import type { Storage } from './storages';

export interface SetupAppOptions {
    clock?: Clock;
    storage?: (d1: D1Database) => Storage;
    oidcVerifier?: OidcVerifier;
}

export function setupApp(options: SetupAppOptions = {}): Hono<AppEnv> {
    const clock = options.clock ?? createSystemClock();
    const oidcVerifier = options.oidcVerifier ?? createGithubOidcVerifier();
    const app = new Hono<AppEnv>();

    app.use('*', provideContext({ clock, oidc: oidcVerifier, storage: options.storage }));
    app.use('*', createSecurityHeaders());

    app.onError((error, _c) => {
        console.error(error);
        return applySecurityHeaders(errorResponse(500, 'internal_error', 'Internal server error.'));
    });

    app.notFound(() => applySecurityHeaders(errorResponse(404, 'not_found', 'Not found.')));

    app.route('/api/v1', createPublicApi());
    app.route('/api/v1', createOidcApi(createOidcAuth()));
    app.route('/', createWeb());

    return app;
}

export default setupApp();
