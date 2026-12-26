import type { ReactNode } from 'react';

export function Alert({ children }: { children: ReactNode }) {
    return (
        <div
            className="rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800"
            role="alert"
        >
            {children}
        </div>
    );
}
