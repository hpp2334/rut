import { useEffect, useState } from 'react';

export type Resource<T> =
    | { status: 'loading' }
    | { status: 'error'; message: string; retry: () => void }
    | { status: 'ready'; data: T; reload: () => Promise<void> };

// The loader identity IS the resource key: callers pass a `useCallback`-stable
// loader (e.g. `useCallback(() => api.packageDetails(name), [name])`), and a new
// identity restarts the resource. A cancelled run (unmount / key change) writes
// nothing. `reload()` re-runs the loader and resolves when the new data is in.
export function useResource<T>(load: () => Promise<T>): Resource<T> {
    const [resource, setResource] = useState<Resource<T>>({ status: 'loading' });
    useEffect(() => {
        let cancelled = false;
        setResource({ status: 'loading' });
        const run = (): Promise<void> =>
            load()
                .then((data) => {
                    if (!cancelled) {
                        setResource({ status: 'ready', data, reload: () => run() });
                    }
                })
                .catch((cause: unknown) => {
                    if (!cancelled) {
                        setResource({
                            status: 'error',
                            message: cause instanceof Error ? cause.message : String(cause),
                            retry: () => {
                                setResource({ status: 'loading' });
                                void run();
                            },
                        });
                    }
                });
        void run();
        return () => {
            cancelled = true;
        };
    }, [load]);
    return resource;
}
