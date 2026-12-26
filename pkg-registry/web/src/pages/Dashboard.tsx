import { useCallback, useState } from 'react';
import type { PackageSummary, SessionInfo } from '../../../contract';
import { api } from '../api/client';
import { Alert } from '../components/Alert';
import { ChevronRightIcon, PackageIcon } from '../components/icons';
import { buttonSubmit, emptyStateClass, inputClass, labelClass } from '../components/ui';
import { useResource } from '../hooks/useResource';
import { formatDate } from '../lib/format';

// Dashboard renders only for a signed-in session (App's route switch), so the
// prop is the signed-in branch of the contract's `SessionInfo` union.
type SignedInSession = Extract<SessionInfo, { user: { login: string } }>;

function PackageCard({ pkg }: { pkg: PackageSummary }) {
    return (
        <a
            href={`/packages/${encodeURIComponent(pkg.name)}`}
            className="group flex items-center justify-between rounded-2xl border border-slate-200 bg-white p-5 shadow-sm transition hover:-translate-y-0.5 hover:border-indigo-200 hover:shadow-md"
        >
            <div className="flex items-center gap-4">
                <span className="flex h-10 w-10 items-center justify-center rounded-xl bg-slate-100 text-slate-600 transition group-hover:bg-indigo-50 group-hover:text-indigo-600">
                    <PackageIcon />
                </span>
                <div>
                    <p className="font-semibold text-slate-900">{pkg.name}</p>
                    <p className="text-xs text-slate-500">
                        Created {formatDate(new Date(pkg.created_at * 1000).toISOString())}
                    </p>
                </div>
            </div>
            <ChevronRightIcon className="h-5 w-5 text-slate-300 transition group-hover:translate-x-0.5 group-hover:text-indigo-500" />
        </a>
    );
}

export function Dashboard({ session }: { session: SignedInSession }) {
    const packages = useResource(useCallback(() => api.listPackages(), []));
    const [creating, setCreating] = useState(false);
    const [createError, setCreateError] = useState<string | null>(null);

    const create = async (form: HTMLFormElement): Promise<void> => {
        const name = String(new FormData(form).get('name') ?? '');
        setCreating(true);
        setCreateError(null);
        try {
            await api.createPackage({ name }, session.csrfToken);
            window.location.assign(`/packages/${encodeURIComponent(name)}`);
        } catch (error) {
            setCreateError(error instanceof Error ? error.message : 'Could not create package');
            setCreating(false);
        }
    };

    if (packages.status === 'loading') {
        return <p>Loading registry…</p>;
    }
    if (packages.status === 'error') {
        return (
            <div className="mx-auto max-w-xl">
                <Alert>{packages.message}</Alert>
            </div>
        );
    }
    return (
        <div className="grid gap-8 lg:grid-cols-[1fr_320px]">
            <section>
                <div className="flex items-end justify-between">
                    <div>
                        <p className="text-sm font-semibold uppercase tracking-wider text-indigo-600">
                            Workspace
                        </p>
                        <h1 className="mt-1 text-3xl font-bold tracking-tight text-slate-900">
                            Your packages
                        </h1>
                        <p className="mt-2 text-sm text-slate-600">
                            Create a package here before publishing it from a GitHub Release.
                        </p>
                    </div>
                </div>
                <div className="mt-6 grid gap-4 sm:grid-cols-2">
                    {packages.data.packages.length === 0 ? (
                        <div className={`col-span-full ${emptyStateClass}`}>
                            <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-2xl bg-slate-100 text-slate-500">
                                <PackageIcon />
                            </div>
                            <p className="mt-4 font-medium text-slate-700">No packages yet</p>
                            <p className="mt-1 text-sm text-slate-500">
                                Create your first package to reserve its name and configure trusted
                                publishers.
                            </p>
                        </div>
                    ) : (
                        packages.data.packages.map((pkg) => (
                            <PackageCard key={pkg.name} pkg={pkg} />
                        ))
                    )}
                </div>
            </section>
            <aside className="h-fit rounded-2xl border border-slate-200 bg-white p-6 shadow-sm">
                <div className="flex items-center gap-2 text-slate-900">
                    <PackageIcon />
                    <h2 className="font-semibold">Create package</h2>
                </div>
                <p className="mt-2 text-sm text-slate-600">
                    Package names are globally unique, lowercase letters, digits, and underscores.
                </p>
                <form
                    className="mt-5 space-y-4"
                    onSubmit={(event) => {
                        event.preventDefault();
                        void create(event.currentTarget);
                    }}
                >
                    <label className="block">
                        <span className={labelClass}>Package name</span>
                        <input
                            name="name"
                            required
                            pattern="[a-z][a-z0-9_]{0,63}"
                            placeholder="my_package"
                            autoComplete="off"
                            className={inputClass}
                        />
                    </label>
                    {createError !== null && <Alert>{createError}</Alert>}
                    <button type="submit" disabled={creating} className={buttonSubmit}>
                        Create package
                    </button>
                </form>
            </aside>
        </div>
    );
}
