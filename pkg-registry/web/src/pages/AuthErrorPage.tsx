import type { OAuthErrorCode } from '../../../contract';

// The OAuth failure copy moved verbatim from the worker's old `oauthError`
// call sites; the `Record` annotation makes a new contract code without copy
// a `tsc` error.
const COPY: Record<OAuthErrorCode, { title: string; message: string }> = {
    oauth_unavailable: { title: 'OAuth unavailable', message: 'GitHub OAuth is not configured.' },
    invalid_state: {
        title: 'Invalid OAuth state',
        message: 'The login request is invalid or has expired.',
    },
    missing_code: { title: 'Missing authorization code', message: 'GitHub did not return a code.' },
    github_unavailable: {
        title: 'GitHub login failed',
        message: 'The GitHub authorization could not be completed.',
    },
};

const GENERIC_COPY = {
    title: 'Sign-in failed',
    message: COPY.github_unavailable.message,
};

function isKnownCode(code: string): code is OAuthErrorCode {
    return Object.hasOwn(COPY, code);
}

export function AuthErrorPage({ code }: { code: string | null }) {
    const copy = code !== null && isKnownCode(code) ? COPY[code] : GENERIC_COPY;
    return (
        <div className="mx-auto max-w-xl text-center">
            <h1 className="mt-2 text-3xl font-bold tracking-tight text-slate-900">{copy.title}</h1>
            <p className="mt-3 text-slate-600">{copy.message}</p>
            <a
                href="/"
                className="mt-6 inline-flex rounded-xl bg-indigo-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm hover:bg-indigo-500"
            >
                Return to the registry
            </a>
        </div>
    );
}
