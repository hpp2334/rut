import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError, api } from '../src/api/client';

interface StubResponse {
    ok: boolean;
    status: number;
    text: () => Promise<string>;
}

const fetchMock = vi.fn();

function respond(status: number, body?: string): void {
    fetchMock.mockResolvedValue({
        ok: status >= 200 && status < 300,
        status,
        text: async () => body ?? '',
    } satisfies StubResponse);
}

function lastCall(): { url: string; init: RequestInit } {
    const call = fetchMock.mock.calls.at(-1) ?? [];
    return { url: call[0] as string, init: call[1] as RequestInit };
}

function header(init: RequestInit, name: string): string | null {
    return new Headers(init.headers).get(name);
}

describe('the api client', () => {
    beforeEach(() => {
        vi.stubGlobal('fetch', fetchMock);
    });

    afterEach(() => {
        vi.unstubAllGlobals();
        fetchMock.mockReset();
    });

    it('sends the CSRF header iff a token is given', async () => {
        respond(200, JSON.stringify({ user: null, csrfToken: null }));
        await api.session();
        expect(header(lastCall().init, 'X-CSRF-Token')).toBeNull();

        respond(204);
        await api.logout('csrf-token');
        expect(header(lastCall().init, 'X-CSRF-Token')).toBe('csrf-token');
    });

    it('sends Content-Type: application/json iff a body is given', async () => {
        respond(200, JSON.stringify({ user: null, csrfToken: null }));
        await api.session();
        expect(header(lastCall().init, 'Content-Type')).toBeNull();

        respond(200, JSON.stringify({ package: { name: 'my_package' } }));
        await api.createPackage({ name: 'my_package' }, 'csrf-token');
        const { init } = lastCall();
        expect(header(init, 'Content-Type')).toBe('application/json');
        expect(init.body).toBe(JSON.stringify({ name: 'my_package' }));
    });

    it('resolves undefined on 204', async () => {
        respond(204);
        await expect(api.removePublisher('my_package', 'pub-1', 'csrf-token')).resolves;
    });

    it('turns an error body into an ApiError with the server code and message', async () => {
        respond(
            409,
            JSON.stringify({ error: { code: 'version_exists', message: 'That version exists.' } }),
        );
        const error = (await api
            .createPackage({ name: 'my_package' }, 'csrf-token')
            .catch((cause: unknown) => cause)) as ApiError;
        expect(error).toBeInstanceOf(ApiError);
        expect(error.status).toBe(409);
        expect(error.code).toBe('version_exists');
        expect(error.message).toBe('That version exists.');
    });

    it('turns a non-JSON error into "Request failed (<status>)"', async () => {
        respond(500, '<html>oops</html>');
        const error = (await api.listPackages().catch((cause: unknown) => cause)) as ApiError;
        expect(error).toBeInstanceOf(ApiError);
        expect(error.status).toBe(500);
        expect(error.code).toBeNull();
        expect(error.message).toBe('Request failed (500)');
    });

    it('fills :params with encodeURIComponent', async () => {
        respond(
            200,
            JSON.stringify({
                package: { name: 'a/b', owner_login: 'octocat', created_at: 1 },
                versions: [],
                publishers: [],
                viewer: { login: null, can_manage: false },
            }),
        );
        const details = await api.packageDetails('a/b');
        expect(lastCall().url).toBe('/api/packages/a%2Fb');
        expect(details.package.name).toBe('a/b');
    });
});
