import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { PackageDetails } from '../../contract';
import { ApiError, api } from '../src/api/client';
import { PackagePage } from '../src/pages/PackagePage';

vi.mock('../src/api/client', async (importOriginal) => {
    const actual = await importOriginal<typeof import('../src/api/client')>();
    return {
        ...actual,
        api: {
            ...actual.api,
            packageDetails: vi.fn(),
            removePublisher: vi.fn(),
        },
    };
});

function stubLocation(pathname = '/packages/my_package'): void {
    Object.defineProperty(window, 'location', {
        value: {
            pathname,
            search: '',
            href: '',
            assign: vi.fn(),
            replace: vi.fn(),
        },
        writable: true,
        configurable: true,
    });
}

const SESSION = { user: { login: 'octocat' }, csrfToken: 'csrf-token' } as const;
const SIGNED_OUT = { user: null, csrfToken: null } as const;

const MANAGEABLE: PackageDetails = {
    package: { name: 'my_package', owner_login: 'octocat', created_at: 1_700_000_000 },
    versions: [
        {
            package: 'my_package',
            version: '1.0.0',
            sha256: 'aa'.repeat(32),
            size: 2048,
            url: 'https://example.com/my_package-1.0.0.zip',
            published_at: '2024-01-15T00:00:00Z',
        },
    ],
    publishers: [
        {
            id: 'pub-1',
            repository: 'owner/repo',
            workflow_path: '.github/workflows/publish.yml',
            environment: '',
            created_at: 1_700_000_000,
        },
    ],
    viewer: { login: 'octocat', can_manage: true },
};

const READ_ONLY_SIGNED_OUT: PackageDetails = {
    package: { name: 'my_package', owner_login: 'octocat', created_at: 1_700_000_000 },
    versions: [],
    publishers: [],
    viewer: { login: null, can_manage: false },
};

describe('the package page', () => {
    beforeEach(() => {
        vi.clearAllMocks();
        stubLocation();
    });

    afterEach(() => {
        cleanup();
    });

    it('renders versions and publishers from the details', async () => {
        vi.mocked(api.packageDetails).mockResolvedValue(MANAGEABLE);
        render(<PackagePage session={SESSION} name="my_package" />);
        expect(await screen.findByText('my_package@1.0.0')).not.toBeNull();
        expect(screen.getByText('2.0 KiB')).not.toBeNull();
        expect(screen.getByText('owner/repo')).not.toBeNull();
        expect(screen.getByText('Any environment')).not.toBeNull();
    });

    it('can_manage shows the publisher form and revoke buttons', async () => {
        vi.mocked(api.packageDetails).mockResolvedValue(MANAGEABLE);
        render(<PackagePage session={SESSION} name="my_package" />);
        await screen.findByText('owner/repo');
        expect(screen.getByText('Add trusted publisher')).not.toBeNull();
        expect(screen.getByRole('button', { name: 'Revoke' })).not.toBeNull();
    });

    it('signed out shows the sign-in hint instead of the form', async () => {
        vi.mocked(api.packageDetails).mockResolvedValue(READ_ONLY_SIGNED_OUT);
        render(<PackagePage session={SIGNED_OUT} name="my_package" />);
        const link = await screen.findByText('Sign in as the owner');
        expect(link.getAttribute('href')).toBe('/auth/github?redirect_to=%2Fpackages%2Fmy_package');
        expect(screen.queryByText('Add trusted publisher')).toBeNull();
        expect(screen.queryByRole('button', { name: 'Revoke' })).toBeNull();
    });

    it('signed in but not the owner shows the owner-only hint', async () => {
        vi.mocked(api.packageDetails).mockResolvedValue({
            ...READ_ONLY_SIGNED_OUT,
            viewer: { login: 'octocat', can_manage: false },
        });
        render(<PackagePage session={SESSION} name="my_package" />);
        expect(
            await screen.findByText('Only the package owner can manage publishers.'),
        ).not.toBeNull();
        expect(screen.queryByRole('button', { name: 'Revoke' })).toBeNull();
    });

    it('revokes a publisher and reloads the details', async () => {
        vi.mocked(api.packageDetails).mockResolvedValue(MANAGEABLE);
        vi.mocked(api.removePublisher).mockResolvedValue(undefined);
        render(<PackagePage session={SESSION} name="my_package" />);
        fireEvent.click(await screen.findByRole('button', { name: 'Revoke' }));
        await waitFor(() =>
            expect(vi.mocked(api.removePublisher)).toHaveBeenCalledWith(
                'my_package',
                'pub-1',
                'csrf-token',
            ),
        );
        await waitFor(() => expect(vi.mocked(api.packageDetails)).toHaveBeenCalledTimes(2));
    });

    it('shows the alert and the back link on a 404', async () => {
        vi.mocked(api.packageDetails).mockRejectedValue(
            new ApiError(404, 'not_found', 'Package not found.'),
        );
        render(<PackagePage session={SESSION} name="my_package" />);
        expect((await screen.findByRole('alert')).textContent).toBe('Package not found.');
        expect(screen.getByText('← Back to packages')).not.toBeNull();
    });
});
