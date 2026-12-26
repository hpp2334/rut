import { useCallback, useState } from 'react';
import type {
    CreatePublisherRequest,
    PackageDetails,
    PublisherItem,
    SessionInfo,
    VersionItem,
} from '../../../contract';
import { api, signInHref } from '../api/client';
import { Alert } from '../components/Alert';
import { ChevronLeftIcon, DownloadIcon, PackageIcon, ShieldIcon } from '../components/icons';
import { badgeClass, buttonSubmit, emptyStateClass } from '../components/ui';
import { useResource } from '../hooks/useResource';
import { formatBytes, formatDate } from '../lib/format';

// The add-publisher inputs share a narrower, denser input style than the
// dashboard's (`px-3 py-2`, `mb-1` labels) — one spelling, this file.
const publisherInputClass =
    'w-full rounded-xl border border-slate-200 bg-white px-3 py-2 text-sm shadow-sm outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-100';
const publisherLabelClass =
    'mb-1 block text-xs font-semibold uppercase tracking-wide text-slate-500';

function VersionCard({ version }: { version: VersionItem }) {
    return (
        <article className="flex flex-col gap-4 rounded-2xl border border-slate-200 bg-white p-5 shadow-sm sm:flex-row sm:items-center sm:justify-between">
            <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                    <h3 className="text-lg font-bold tracking-tight text-slate-900">
                        {version.package}@{version.version}
                    </h3>
                    <span className="rounded-full bg-emerald-50 px-2.5 py-0.5 text-xs font-semibold text-emerald-700">
                        immutable
                    </span>
                </div>
                <div className="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-slate-500">
                    <span>{formatBytes(version.size)}</span>
                    <span>Published {formatDate(version.published_at)}</span>
                    <span className="font-mono text-slate-400" title={version.sha256}>
                        sha256:{version.sha256.slice(0, 16)}…
                    </span>
                </div>
            </div>
            <a
                href={version.url}
                className="inline-flex shrink-0 items-center justify-center gap-2 rounded-xl border border-slate-200 bg-white px-4 py-2 text-sm font-semibold text-slate-700 shadow-sm transition hover:border-indigo-200 hover:bg-indigo-50 hover:text-indigo-700"
            >
                <DownloadIcon className="h-4 w-4" />
                Download zip
            </a>
        </article>
    );
}

function PublisherRow({
    publisher,
    canManage,
    revoking,
    onRevoke,
}: {
    publisher: PublisherItem;
    canManage: boolean;
    revoking: boolean;
    onRevoke: (id: string) => void;
}) {
    return (
        <li className="rounded-xl border border-slate-200 bg-slate-50/70 p-3">
            <div className="flex items-start justify-between gap-3">
                <div className="min-w-0">
                    <p className="truncate text-sm font-semibold text-slate-800">
                        {publisher.repository}
                    </p>
                    <p className="mt-0.5 break-all font-mono text-xs text-slate-500">
                        {publisher.workflow_path}
                    </p>
                    <p className="mt-1 text-xs text-slate-500">
                        {publisher.environment === ''
                            ? 'Any environment'
                            : `Environment: ${publisher.environment}`}
                    </p>
                </div>
                {canManage && (
                    <button
                        type="button"
                        disabled={revoking}
                        className="shrink-0 rounded-lg border border-slate-200 bg-white px-2.5 py-1 text-xs font-semibold text-slate-600 transition hover:border-rose-200 hover:text-rose-700"
                        onClick={() => onRevoke(publisher.id)}
                    >
                        Revoke
                    </button>
                )}
            </div>
        </li>
    );
}

export function PackagePage({ session, name }: { session: SessionInfo; name: string }) {
    const details = useResource(useCallback(() => api.packageDetails(name), [name]));
    const [adding, setAdding] = useState(false);
    const [revoking, setRevoking] = useState<string | null>(null);
    const [panelError, setPanelError] = useState<string | null>(null);

    if (details.status === 'loading') {
        return <p>Loading registry…</p>;
    }
    if (details.status === 'error') {
        return (
            <div className="mx-auto max-w-xl space-y-4">
                <a
                    href="/"
                    className="inline-flex items-center gap-1 text-sm font-medium text-slate-500 hover:text-indigo-600"
                >
                    ← Back to packages
                </a>
                <Alert>{details.message}</Alert>
            </div>
        );
    }
    const pkg: PackageDetails = details.data;
    const canManage = pkg.viewer.can_manage;

    // `can_manage` implies a signed-in session; the guards keep the csrf token's
    // type honest for the calls below.
    const addPublisher = async (payload: CreatePublisherRequest): Promise<void> => {
        if (session.user === null) {
            return;
        }
        setAdding(true);
        setPanelError(null);
        try {
            await api.addPublisher(name, payload, session.csrfToken);
            await details.reload();
        } catch (error) {
            setPanelError(error instanceof Error ? error.message : 'Could not add publisher');
        } finally {
            setAdding(false);
        }
    };
    const revoke = async (id: string): Promise<void> => {
        if (session.user === null) {
            return;
        }
        setRevoking(id);
        setPanelError(null);
        try {
            await api.removePublisher(name, id, session.csrfToken);
            await details.reload();
        } catch (error) {
            setPanelError(error instanceof Error ? error.message : 'Could not revoke publisher');
        } finally {
            setRevoking(null);
        }
    };

    return (
        <>
            <div className="mb-6">
                <a
                    href="/"
                    className="inline-flex items-center gap-1 text-sm font-medium text-slate-500 transition hover:text-indigo-600"
                >
                    <ChevronLeftIcon className="h-4 w-4" />
                    All packages
                </a>
            </div>
            <header className="flex flex-col gap-4 rounded-2xl border border-slate-200 bg-white p-6 shadow-sm sm:flex-row sm:items-center sm:justify-between">
                <div className="flex items-center gap-4">
                    <span className="flex h-14 w-14 items-center justify-center rounded-2xl bg-indigo-600 text-white shadow-sm shadow-indigo-200">
                        <PackageIcon />
                    </span>
                    <div>
                        <h1 className="text-3xl font-bold tracking-tight text-slate-900">
                            {pkg.package.name}
                        </h1>
                        <p className="mt-1 text-sm text-slate-500">
                            Owned by{' '}
                            <span className="font-semibold text-slate-700">
                                {pkg.package.owner_login}
                            </span>
                        </p>
                    </div>
                </div>
                <div className="flex flex-wrap gap-2">
                    <span className={badgeClass}>
                        {pkg.versions.length} version{pkg.versions.length === 1 ? '' : 's'}
                    </span>
                    <span className={badgeClass}>
                        {pkg.publishers.length} trusted publisher
                        {pkg.publishers.length === 1 ? '' : 's'}
                    </span>
                </div>
            </header>
            <div className="mt-8 grid gap-8 lg:grid-cols-[1fr_340px]">
                <section>
                    <h2 className="text-lg font-semibold text-slate-900">Versions</h2>
                    <p className="mt-1 text-sm text-slate-600">
                        Publish with a GitHub Release tagged{' '}
                        <code className="rounded bg-slate-100 px-1.5 py-0.5 font-mono text-xs text-slate-700">
                            {pkg.package.name}@vX.Y.Z
                        </code>
                        .
                    </p>
                    <div className="mt-5 space-y-4">
                        {pkg.versions.length === 0 ? (
                            <div className={emptyStateClass}>
                                <p className="font-medium text-slate-700">
                                    No versions published yet
                                </p>
                                <p className="mt-1 text-sm text-slate-500">
                                    Create a GitHub Release for a trusted publisher to publish the
                                    first version.
                                </p>
                            </div>
                        ) : (
                            pkg.versions.map((version) => (
                                <VersionCard key={version.version} version={version} />
                            ))
                        )}
                    </div>
                </section>
                <aside className="space-y-5">
                    <section className="rounded-2xl border border-slate-200 bg-white p-5 shadow-sm">
                        <div className="flex items-center gap-2 text-slate-900">
                            <ShieldIcon />
                            <h2 className="font-semibold">Trusted publishers</h2>
                        </div>
                        <p className="mt-2 text-sm leading-6 text-slate-600">
                            Only these GitHub repositories, workflows, and environments can publish
                            to this package.
                        </p>
                        <ul className="mt-4 space-y-3">
                            {pkg.publishers.length === 0 ? (
                                <li className="rounded-xl border border-dashed border-slate-300 p-4 text-center text-sm text-slate-500">
                                    No trusted publishers configured.
                                </li>
                            ) : (
                                pkg.publishers.map((publisher) => (
                                    <PublisherRow
                                        key={publisher.id}
                                        publisher={publisher}
                                        canManage={canManage}
                                        revoking={revoking === publisher.id}
                                        onRevoke={(id) => void revoke(id)}
                                    />
                                ))
                            )}
                        </ul>
                        {canManage ? (
                            <form
                                className="mt-5 space-y-3 border-t border-slate-100 pt-5"
                                onSubmit={(event) => {
                                    event.preventDefault();
                                    const data = new FormData(event.currentTarget);
                                    void addPublisher({
                                        repository: String(data.get('repository') ?? ''),
                                        workflow_path: String(data.get('workflow_path') ?? ''),
                                        environment: String(data.get('environment') ?? ''),
                                    });
                                }}
                            >
                                <p className="text-sm font-semibold text-slate-800">
                                    Add trusted publisher
                                </p>
                                <label className="block">
                                    <span className={publisherLabelClass}>Repository</span>
                                    <input
                                        name="repository"
                                        required
                                        placeholder="owner/repo"
                                        autoComplete="off"
                                        className={publisherInputClass}
                                    />
                                </label>
                                <label className="block">
                                    <span className={publisherLabelClass}>Workflow path</span>
                                    <input
                                        name="workflow_path"
                                        required
                                        defaultValue=".github/workflows/publish-package.yml"
                                        autoComplete="off"
                                        className={`${publisherInputClass} font-mono text-xs`}
                                    />
                                </label>
                                <label className="block">
                                    <span className={publisherLabelClass}>
                                        Environment{' '}
                                        <span className="font-normal normal-case text-slate-400">
                                            (optional)
                                        </span>
                                    </span>
                                    <input
                                        name="environment"
                                        placeholder="production"
                                        autoComplete="off"
                                        className={publisherInputClass}
                                    />
                                </label>
                                {panelError !== null && <Alert>{panelError}</Alert>}
                                <button type="submit" disabled={adding} className={buttonSubmit}>
                                    Add publisher
                                </button>
                            </form>
                        ) : (
                            <p className="mt-5 border-t border-slate-100 pt-4 text-xs text-slate-500">
                                {pkg.viewer.login === null ? (
                                    <>
                                        <a
                                            href={signInHref(window.location.pathname)}
                                            className="font-semibold text-indigo-600 hover:underline"
                                        >
                                            Sign in as the owner
                                        </a>{' '}
                                        to manage publishers.
                                    </>
                                ) : (
                                    'Only the package owner can manage publishers.'
                                )}
                            </p>
                        )}
                    </section>
                </aside>
            </div>
        </>
    );
}
