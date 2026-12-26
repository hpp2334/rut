import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { AuthErrorPage } from '../src/pages/AuthErrorPage';

describe('the auth error page', () => {
    afterEach(() => {
        cleanup();
    });

    it('shows the copy for each known code', () => {
        const cases: Array<[string, string, string]> = [
            ['oauth_unavailable', 'OAuth unavailable', 'GitHub OAuth is not configured.'],
            [
                'invalid_state',
                'Invalid OAuth state',
                'The login request is invalid or has expired.',
            ],
            ['missing_code', 'Missing authorization code', 'GitHub did not return a code.'],
            [
                'github_unavailable',
                'GitHub login failed',
                'The GitHub authorization could not be completed.',
            ],
        ];
        for (const [code, title, message] of cases) {
            render(<AuthErrorPage code={code} />);
            expect(screen.getByText(title)).not.toBeNull();
            expect(screen.getByText(message)).not.toBeNull();
            cleanup();
        }
    });

    it('shows the generic copy for a missing or unknown code', () => {
        render(<AuthErrorPage code={null} />);
        expect(screen.getByText('Sign-in failed')).not.toBeNull();
        expect(screen.getByText('The GitHub authorization could not be completed.')).not.toBeNull();
        cleanup();
        render(<AuthErrorPage code="weird" />);
        expect(screen.getByText('Sign-in failed')).not.toBeNull();
    });

    it('links back to the registry', () => {
        render(<AuthErrorPage code="missing_code" />);
        expect(screen.getByText('Return to the registry').getAttribute('href')).toBe('/');
    });
});
