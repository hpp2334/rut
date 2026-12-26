export function NotFoundPage() {
    return (
        <div className="mx-auto max-w-xl text-center">
            <p className="text-sm font-semibold uppercase tracking-wider text-indigo-600">404</p>
            <h1 className="mt-2 text-3xl font-bold tracking-tight text-slate-900">
                Page not found
            </h1>
            <p className="mt-3 text-slate-600">
                The page you requested does not exist in this registry.
            </p>
            <a
                href="/"
                className="mt-6 inline-flex rounded-xl bg-indigo-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm hover:bg-indigo-500"
            >
                Go to the dashboard
            </a>
        </div>
    );
}
