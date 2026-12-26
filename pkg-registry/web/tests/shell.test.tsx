import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { api } from '../src/api/client';
import { Shell } from '../src/components/Shell';

vi.mock('../src/api/client', async (importOriginal) => {
    const actual = await importOriginal<typeof import('../src/api/client')>();
    return {
        ...actual,
        api: { ...actual.api, logout: vi.fn().mockResolvedValue(undefined) },
    };
});

function stubLocation(): void {
    Object.defineProperty(window, 'location', {
        value: { ...window.location, href: '', assign: vi.fn(), replace: vi.fn() },
        writable: true,
        configurable: true,
    });
}

describe('the shell', () => {
    afterEach(() => {
        cleanup();
    });

    it('signed out offers Sign in with GitHub', () => {
        render(<Shell session={{ user: null, csrfToken: null }}>Loading registry…</Shell>);
        const link = screen.getByRole('link', { name: 'Sign in with GitHub' });
        expect(link.getAttribute('href')).toBe('/auth/github');
        expect(screen.queryByRole('button', { name: 'Sign out' })).toBeNull();
    });

    it('signed in shows the login and Sign out', () => {
        render(
            <Shell session={{ user: { login: 'octocat' }, csrfToken: 'csrf-token' }}>
                Loading registry…
            </Shell>,
        );
        expect(screen.getByText('octocat')).not.toBeNull();
        expect(screen.getByRole('button', { name: 'Sign out' })).not.toBeNull();
    });

    it('sign out posts the CSRF token and navigates to /', async () => {
        stubLocation();
        render(
            <Shell session={{ user: { login: 'octocat' }, csrfToken: 'csrf-token' }}>
                Loading registry…
            </Shell>,
        );
        fireEvent.click(screen.getByRole('button', { name: 'Sign out' }));
        await waitFor(() => expect(vi.mocked(api.logout)).toHaveBeenCalledWith('csrf-token'));
        expect(window.location.href).toBe('/');
    });
});
