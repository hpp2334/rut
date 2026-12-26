// The URL is the router: `routeFromLocation` runs once per document and
// navigation between pages is ordinary `<a href>` full loads.

export type Route =
    | { kind: 'home' }
    | { kind: 'package'; name: string }
    | { kind: 'authError'; code: string | null }
    | { kind: 'notFound' };

export function routeFromLocation(location: { pathname: string; search: string }): Route {
    if (location.pathname === '/' || location.pathname === '') {
        return { kind: 'home' };
    }
    const packageMatch = /^\/packages\/([^/]+)\/?$/.exec(location.pathname);
    if (packageMatch !== null) {
        const raw = packageMatch[1] ?? '';
        let name: string;
        try {
            name = decodeURIComponent(raw);
        } catch {
            // a malformed segment stays raw
            name = raw;
        }
        return { kind: 'package', name };
    }
    if (location.pathname === '/auth/error') {
        return { kind: 'authError', code: new URLSearchParams(location.search).get('code') };
    }
    return { kind: 'notFound' };
}
