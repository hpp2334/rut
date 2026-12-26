import type { ReactNode } from 'react';
import { useState } from 'react';
import type { SessionInfo } from '../../../contract';
import { api, signInHref } from '../api/client';
import { Alert } from './Alert';
import { GitHubIcon, PackageIcon } from './icons';
import { buttonGhost, buttonSignIn } from './ui';

export function Shell({ session, children }: { session: SessionInfo; children: ReactNode }) {
    const [signingOut, setSigningOut] = useState(false);
    const [signOutError, setSignOutError] = useState<string | null>(null);
    const signOut = async (csrfToken: string): Promise<void> => {
        setSigningOut(true);
        setSignOutError(null);
        try {
            await api.logout(csrfToken);
            window.location.href = '/';
        } catch (error) {
            setSignOutError(error instanceof Error ? error.message : 'Sign out failed');
            setSigningOut(false);
        }
    };
    return (
        <div className="flex min-h-screen flex-col">
            <header className="sticky top-0 z-20 border-b border-slate-200/80 bg-white/80 backdrop-blur">
                <div className="mx-auto flex h-16 max-w-6xl items-center justify-between px-4 sm:px-6">
                    <a href="/" className="group flex items-center gap-2.5">
                        <span className="flex h-9 w-9 items-center justify-center rounded-xl bg-indigo-600 text-white shadow-sm shadow-indigo-200 transition group-hover:bg-indigo-500">
                            <PackageIcon />
                        </span>
                        <span className="text-lg font-bold tracking-tight text-slate-900">
                            rut <span className="font-medium text-slate-500">registry</span>
                        </span>
                    </a>
                    <div className="flex items-center gap-3">
                        {session.user === null ? (
                            <a href={signInHref()} className={buttonSignIn}>
                                <GitHubIcon className="h-4 w-4" />
                                Sign in with GitHub
                            </a>
                        ) : (
                            <>
                                <span className="hidden items-center gap-2 text-sm text-slate-600 sm:flex">
                                    <span className="flex h-7 w-7 items-center justify-center rounded-full bg-indigo-100 text-xs font-bold text-indigo-700">
                                        {session.user.login.slice(0, 1).toUpperCase()}
                                    </span>
                                    {session.user.login}
                                </span>
                                <button
                                    type="button"
                                    disabled={signingOut}
                                    className={buttonGhost}
                                    onClick={() => void signOut(session.csrfToken)}
                                >
                                    Sign out
                                </button>
                            </>
                        )}
                    </div>
                </div>
            </header>
            {signOutError !== null && (
                <div className="mx-auto w-full max-w-6xl px-4 pt-4 sm:px-6">
                    <Alert>{signOutError}</Alert>
                </div>
            )}
            <main className="mx-auto w-full max-w-6xl flex-1 px-4 py-10 sm:px-6">{children}</main>
            <footer className="mt-16 border-t border-slate-200 py-8 text-center text-xs text-slate-400">
                Immutable source packages · GitHub OIDC publishing · D1 + R2
            </footer>
        </div>
    );
}
