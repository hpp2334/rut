import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../src/api/client';
import { Dashboard } from '../src/pages/Dashboard';

vi.mock('../src/api/client', async (importOriginal) => {
    const actual = await importOriginal<typeof import('../src/api/client')>();
    return {
        ...actual,
        api: {
            ...actual.api,
            listPackages: vi.fn(),
            createPackage: vi.fn(),
        },
    };
});

function stubLocation(): void {
    Object.defineProperty(window, 'location', {
        value: {
            pathname: '/',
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

function createForm(): HTMLFormElement {
    const form = screen.getByRole('button', { name: 'Create package' }).closest('form');
    if (form === null) {
        throw new Error('missing create-package form');
    }
    return form;
}

describe('the dashboard', () => {
    beforeEach(() => {
        vi.clearAllMocks();
    });

    afterEach(() => {
        cleanup();
    });

    it('shows the empty state when there are no packages', async () => {
        vi.mocked(api.listPackages).mockResolvedValue({ packages: [] });
        render(<Dashboard session={SESSION} />);
        expect(await screen.findByText('No packages yet')).not.toBeNull();
    });

    it('renders a card per package', async () => {
        vi.mocked(api.listPackages).mockResolvedValue({
            packages: [{ name: 'my_package', owner_github_id: '1', created_at: 1_700_000_000 }],
        });
        render(<Dashboard session={SESSION} />);
        expect(await screen.findByText('my_package')).not.toBeNull();
        const card = screen.getByText('my_package').closest('a');
        expect(card?.getAttribute('href')).toBe('/packages/my_package');
    });

    it('creates a package with the CSRF token and navigates to it', async () => {
        vi.mocked(api.listPackages).mockResolvedValue({ packages: [] });
        vi.mocked(api.createPackage).mockResolvedValue({ package: { name: 'my_package' } });
        stubLocation();
        render(<Dashboard session={SESSION} />);
        fireEvent.change(await screen.findByLabelText('Package name'), {
            target: { value: 'my_package' },
        });
        fireEvent.submit(createForm());
        await waitFor(() =>
            expect(vi.mocked(api.createPackage)).toHaveBeenCalledWith(
                { name: 'my_package' },
                'csrf-token',
            ),
        );
        await waitFor(() =>
            expect(window.location.assign).toHaveBeenCalledWith('/packages/my_package'),
        );
    });

    it('shows the server message on a rejected create and re-enables the button', async () => {
        vi.mocked(api.listPackages).mockResolvedValue({ packages: [] });
        vi.mocked(api.createPackage).mockRejectedValue(new Error('That name is taken.'));
        stubLocation();
        render(<Dashboard session={SESSION} />);
        fireEvent.change(await screen.findByLabelText('Package name'), {
            target: { value: 'my_package' },
        });
        fireEvent.submit(createForm());
        expect((await screen.findByRole('alert')).textContent).toBe('That name is taken.');
        const button = screen.getByRole('button', { name: 'Create package' }) as HTMLButtonElement;
        expect(button.disabled).toBe(false);
    });
});
