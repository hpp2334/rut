import { describe, expect, inject, it } from 'vitest';
import app from '../src/index';
import { ENDPOINTS } from '../web/src/api/endpoints';

interface WranglerConfig {
    assets: { run_worker_first: true | string[] };
}
const { assets } = inject('wranglerConfig') as WranglerConfig;

// the ONE glob spelling of the seam (run_worker_first: `*` matches deeply; Vite proxy reuses it)
function globToRegExp(pattern: string): RegExp {
    const escaped = pattern
        .split('*')
        .map((part) => part.replaceAll(/[.*+?^${}()|[\]\\]/g, '\\$&'))
        .join('.*');
    return new RegExp(`^${escaped}$`);
}
function matchesAny(patterns: string[], path: string): boolean {
    const negative = patterns.filter((pattern) => pattern.startsWith('!'));
    const positive = patterns.filter((pattern) => !pattern.startsWith('!'));
    return (
        positive.some((pattern) => globToRegExp(pattern).test(path)) &&
        !negative.some((pattern) => globToRegExp(pattern.slice(1)).test(path))
    );
}
function workerRoutes(): Array<{ method: string; path: string }> {
    const seen = new Map<string, { method: string; path: string }>();
    for (const route of app.routes) {
        if (route.method === 'ALL') continue; // `app.use('*')` rows
        seen.set(`${route.method} ${route.path}`, { method: route.method, path: route.path });
    }
    return [...seen.values()];
}

describe('the routes gate', () => {
    it('run_worker_first covers every worker route, and every pattern is live', () => {
        expect(Array.isArray(assets.run_worker_first)).toBe(true);
        const patterns = assets.run_worker_first as string[];
        const routes = workerRoutes();
        const uncovered = routes.filter((route) => !matchesAny(patterns, route.path));
        expect(uncovered).toEqual([]);
        const dead = patterns.filter(
            (pattern) => !routes.some((route) => globToRegExp(pattern).test(route.path)),
        );
        expect(dead).toEqual([]);
    });

    it('every ENDPOINTS entry exists on the worker', () => {
        const routes = workerRoutes();
        const missing = Object.entries(ENDPOINTS)
            .filter(
                ([, endpoint]) =>
                    !routes.some(
                        (route) => route.method === endpoint.method && route.path === endpoint.path,
                    ),
            )
            .map(([name]) => name);
        expect(missing).toEqual([]);
    });

    it('every worker /api/ route outside /api/v1/ is an ENDPOINTS entry', () => {
        const known = new Set(
            Object.values(ENDPOINTS).map((endpoint) => `${endpoint.method} ${endpoint.path}`),
        );
        const extra = workerRoutes()
            .filter((route) => route.path.startsWith('/api/') && !route.path.startsWith('/api/v1/'))
            .filter((route) => !known.has(`${route.method} ${route.path}`));
        expect(extra).toEqual([]);
    });
});
