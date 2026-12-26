import type { ReactNode } from 'react';
import { useCallback } from 'react';
import type { SessionInfo } from '../../contract';
import { api } from './api/client';
import { Alert } from './components/Alert';
import { Shell } from './components/Shell';
import { useResource } from './hooks/useResource';
import { AuthErrorPage } from './pages/AuthErrorPage';
import { Dashboard } from './pages/Dashboard';
import { Landing } from './pages/Landing';
import { NotFoundPage } from './pages/NotFoundPage';
import { PackagePage } from './pages/PackagePage';
import { type Route, routeFromLocation } from './router';

const SIGNED_OUT: SessionInfo = { user: null, csrfToken: null };

function page(route: Route, session: SessionInfo): ReactNode {
    switch (route.kind) {
        case 'home':
            return session.user === null ? <Landing /> : <Dashboard session={session} />;
        case 'package':
            return <PackagePage session={session} name={route.name} />;
        case 'authError':
            return <AuthErrorPage code={route.code} />;
        case 'notFound':
            return <NotFoundPage />;
    }
}

export function App() {
    const session = useResource(
        useCallback(async (): Promise<SessionInfo> => {
            try {
                return await api.session();
            } catch (error) {
                throw new Error(error instanceof Error ? error.message : 'Could not load session');
            }
        }, []),
    );
    const route = routeFromLocation(window.location);
    return (
        <Shell session={session.status === 'ready' ? session.data : SIGNED_OUT}>
            {session.status === 'error' ? (
                <div className="mx-auto max-w-xl">
                    <Alert>{session.message}</Alert>
                </div>
            ) : session.status === 'loading' ? (
                <p>Loading registry…</p>
            ) : (
                page(route, session.data)
            )}
        </Shell>
    );
}
