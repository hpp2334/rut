// The complete list of worker edges the web knows — data only, NO imports
// (the worker's gate reads this file; `client.ts` builds every URL from it).

export const ENDPOINTS = {
    session: { method: 'GET', path: '/api/session' },
    logout: { method: 'POST', path: '/api/auth/logout' },
    listPackages: { method: 'GET', path: '/api/packages' },
    createPackage: { method: 'POST', path: '/api/packages' },
    packageDetails: { method: 'GET', path: '/api/packages/:pkg' },
    addPublisher: { method: 'POST', path: '/api/packages/:pkg/publishers' },
    removePublisher: { method: 'POST', path: '/api/packages/:pkg/publishers/:id/remove' },
    signIn: { method: 'GET', path: '/auth/github' },
} as const;

export type Endpoint = (typeof ENDPOINTS)[keyof typeof ENDPOINTS];

export function href(
    endpoint: Endpoint,
    params: Record<string, string> = {},
    query: Record<string, string> = {},
): string {
    let path: string = endpoint.path;
    for (const [name, value] of Object.entries(params)) {
        path = path.replaceAll(`:${name}`, encodeURIComponent(value));
    }
    const search = new URLSearchParams(query).toString();
    return search.length > 0 ? `${path}?${search}` : path;
}
