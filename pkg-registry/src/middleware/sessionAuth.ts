import type { Context, MiddlewareHandler } from 'hono';
import { cxMiddleware } from '../cx';
import type { AppEnv, Cx, Viewer } from '../env';
import { CsrfTokenSchema } from '../logics/schemas';
import {
    errorResponse,
    parseCookies,
    SESSION_COOKIE_NAME,
    sha256Text,
    timingSafeEqualString,
} from '../logics/security';

async function loadSession(cx: Cx, c: Context<AppEnv>): Promise<Viewer | null> {
    const cookies = parseCookies(c.req.header('cookie') ?? null);
    const rawToken = cookies.get(SESSION_COOKIE_NAME);
    if (rawToken === undefined || rawToken === '') {
        return null;
    }
    const tokenSha256 = await sha256Text(rawToken);
    const session = await cx.storage.session.getSession(tokenSha256);
    if (session === null) {
        return null;
    }
    const nowSeconds = Math.floor(cx.logics.clock.now() / 1000);
    if (!(session.expires_at > nowSeconds)) {
        await cx.storage.session.deleteSession(tokenSha256);
        return null;
    }
    const user = await cx.storage.user.getUser(session.user_id);
    if (user === null) {
        await cx.storage.session.deleteSession(tokenSha256);
        return null;
    }
    return { session, user };
}

export function createSessionViewer(): MiddlewareHandler<AppEnv> {
    return cxMiddleware(async (cx, c, next) => {
        cx.viewer = await loadSession(cx, c);
        await next();
    });
}

export function createRequireApiSession(): MiddlewareHandler<AppEnv> {
    return cxMiddleware(async (cx, c, next) => {
        const viewer = await loadSession(cx, c);
        if (viewer === null) {
            return errorResponse(401, 'unauthorized', 'Sign in required.');
        }
        const csrfToken = CsrfTokenSchema.safeParse(c.req.header('x-csrf-token') ?? '');
        if (
            !csrfToken.success ||
            !timingSafeEqualString(csrfToken.data, viewer.session.csrf_token)
        ) {
            return errorResponse(403, 'invalid_csrf', 'The form could not be verified.');
        }
        cx.viewer = viewer;
        await next();
    });
}
