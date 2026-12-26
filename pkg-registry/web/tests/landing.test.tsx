import { cleanup, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it } from 'vitest';
import { Landing } from '../src/pages/Landing';

describe('the landing page', () => {
    afterEach(() => {
        cleanup();
    });

    it('shows the hero and the three feature cards', () => {
        render(<Landing />);
        expect(screen.getByText('Packages that stay exactly what you published.')).not.toBeNull();
        expect(screen.getByText('Per-package releases')).not.toBeNull();
        expect(screen.getByText('Trusted publishers')).not.toBeNull();
        expect(screen.getByText('Exact pins for consumers')).not.toBeNull();
    });

    it('signs in from the hero and anchors to the features', () => {
        render(<Landing />);
        expect(screen.getByText('Sign in to create a package').getAttribute('href')).toBe(
            '/auth/github',
        );
        expect(screen.getByText('How it works').getAttribute('href')).toBe('#features');
    });
});
