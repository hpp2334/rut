import { describe, expect, it } from 'vitest';
import { routeFromLocation } from '../src/router';

describe('routeFromLocation', () => {
    it('matches / and the empty path as home', () => {
        expect(routeFromLocation({ pathname: '/', search: '' })).toEqual({ kind: 'home' });
        expect(routeFromLocation({ pathname: '', search: '' })).toEqual({ kind: 'home' });
    });

    it('matches a package path with or without the trailing slash', () => {
        expect(routeFromLocation({ pathname: '/packages/my_package', search: '' })).toEqual({
            kind: 'package',
            name: 'my_package',
        });
        expect(routeFromLocation({ pathname: '/packages/my_package/', search: '' })).toEqual({
            kind: 'package',
            name: 'my_package',
        });
    });

    it('decodes an encoded package name and keeps a malformed segment raw', () => {
        expect(routeFromLocation({ pathname: '/packages/a%2Fb', search: '' })).toEqual({
            kind: 'package',
            name: 'a/b',
        });
        expect(routeFromLocation({ pathname: '/packages/%zz', search: '' })).toEqual({
            kind: 'package',
            name: '%zz',
        });
    });

    it('matches /auth/error and carries the code query', () => {
        expect(
            routeFromLocation({ pathname: '/auth/error', search: '?code=invalid_state' }),
        ).toEqual({ kind: 'authError', code: 'invalid_state' });
        expect(routeFromLocation({ pathname: '/auth/error', search: '' })).toEqual({
            kind: 'authError',
            code: null,
        });
    });

    it('falls back to notFound', () => {
        expect(routeFromLocation({ pathname: '/nope', search: '' })).toEqual({ kind: 'notFound' });
        expect(routeFromLocation({ pathname: '/packages', search: '' })).toEqual({
            kind: 'notFound',
        });
    });
});
