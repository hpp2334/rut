interface SessionInfo {
    user: { login: string } | null;
    csrfToken: string | null;
}

interface PackageSummary {
    name: string;
    owner_github_id: string;
    created_at: number;
}

interface VersionItem {
    package: string;
    version: string;
    sha256: string;
    size: number;
    url: string;
    published_at: string;
}

interface PublisherItem {
    id: string;
    repository: string;
    workflow_path: string;
    environment: string;
    created_at: number;
}

interface PackageDetails {
    package: {
        name: string;
        owner_login: string;
        created_at: number;
    };
    versions: VersionItem[];
    publishers: PublisherItem[];
    viewer: {
        login: string | null;
        can_manage: boolean;
    };
}

interface ApiErrorBody {
    error?: { message?: string };
}

const appRoot = document.getElementById('app');
if (appRoot === null) {
    throw new Error('missing #app root');
}
const root = appRoot;

let session: SessionInfo = { user: null, csrfToken: null };

function escapeHtml(value: unknown): string {
    return String(value)
        .replaceAll('&', '&amp;')
        .replaceAll('<', '&lt;')
        .replaceAll('>', '&gt;')
        .replaceAll('"', '&quot;')
        .replaceAll("'", '&#39;');
}

async function api<T>(path: string, init: RequestInit = {}): Promise<T> {
    const headers = new Headers(init.headers ?? undefined);
    if (init.body !== undefined) {
        headers.set('Content-Type', 'application/json');
    }
    if (session.csrfToken !== null) {
        headers.set('X-CSRF-Token', session.csrfToken);
    }
    const response = await fetch(path, { ...init, headers });
    if (response.status === 204) {
        return undefined as T;
    }
    const text = await response.text();
    let body: unknown = null;
    if (text.length > 0) {
        try {
            body = JSON.parse(text);
        } catch {
            body = null;
        }
    }
    if (!response.ok) {
        const errorBody = body as ApiErrorBody | null;
        throw new Error(errorBody?.error?.message ?? `Request failed (${response.status})`);
    }
    return body as T;
}

function formatBytes(bytes: number): string {
    if (bytes < 1024) {
        return `${bytes} B`;
    }
    if (bytes < 1024 * 1024) {
        return `${(bytes / 1024).toFixed(1)} KiB`;
    }
    return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

function formatDate(iso: string): string {
    const date = new Date(iso);
    if (Number.isNaN(date.valueOf())) {
        return iso;
    }
    return date.toLocaleDateString(undefined, {
        year: 'numeric',
        month: 'short',
        day: 'numeric',
    });
}

function shieldIcon(): string {
    return `<svg class="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="M12 3 5 6v6c0 4.4 2.9 7.7 7 9 4.1-1.3 7-4.6 7-9V6l-7-3Z"/><path stroke-linecap="round" stroke-linejoin="round" d="m9 12 2 2 4-4"/></svg>`;
}

function packageIcon(): string {
    return `<svg class="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="m12 3 8 4.5v9L12 21l-8-4.5v-9L12 3Z"/><path stroke-linecap="round" stroke-linejoin="round" d="m4.3 7.6 7.7 4.3 7.7-4.3M12 12v9"/></svg>`;
}

function navHtml(): string {
    const user = session.user;
    return `<header class="sticky top-0 z-20 border-b border-slate-200/80 bg-white/80 backdrop-blur">
        <div class="mx-auto flex h-16 max-w-6xl items-center justify-between px-4 sm:px-6">
            <a href="/" class="group flex items-center gap-2.5">
                <span class="flex h-9 w-9 items-center justify-center rounded-xl bg-indigo-600 text-white shadow-sm shadow-indigo-200 transition group-hover:bg-indigo-500">${packageIcon()}</span>
                <span class="text-lg font-bold tracking-tight text-slate-900">rut <span class="font-medium text-slate-500">registry</span></span>
            </a>
            <div class="flex items-center gap-3">
                ${
                    user === null
                        ? `<a href="/auth/github" class="inline-flex items-center gap-2 rounded-lg bg-slate-900 px-4 py-2 text-sm font-semibold text-white shadow-sm transition hover:bg-slate-700">
                            <svg class="h-4 w-4" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M12 .5C5.7.5.6 5.6.6 11.9c0 5 3.2 9.3 7.7 10.8.6.1.8-.2.8-.6v-2.2c-3.1.7-3.8-1.3-3.8-1.3-.5-1.3-1.2-1.6-1.2-1.6-1-.7.1-.7.1-.7 1.1.1 1.7 1.1 1.7 1.1 1 1.7 2.6 1.2 3.2.9.1-.7.4-1.2.7-1.5-2.5-.3-5.1-1.2-5.1-5.5 0-1.2.4-2.2 1.1-3-.1-.3-.5-1.4.1-2.9 0 0 .9-.3 3.1 1.2a10 10 0 0 1 5.6 0c2.2-1.5 3.1-1.2 3.1-1.2.6 1.5.2 2.6.1 2.9.7.8 1.1 1.8 1.1 3 0 4.3-2.6 5.2-5.1 5.5.4.3.8 1 .8 2.1v3.1c0 .3.2.7.8.6a11.4 11.4 0 0 0 7.7-10.8C23.4 5.6 18.3.5 12 .5Z"/></svg>
                            Sign in with GitHub
                        </a>`
                        : `<span class="hidden items-center gap-2 text-sm text-slate-600 sm:flex">
                            <span class="flex h-7 w-7 items-center justify-center rounded-full bg-indigo-100 text-xs font-bold text-indigo-700">${escapeHtml(user.login.slice(0, 1).toUpperCase())}</span>
                            ${escapeHtml(user.login)}
                        </span>
                        <button id="logout-button" type="button" class="rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-sm font-medium text-slate-700 shadow-sm transition hover:border-slate-300 hover:bg-slate-50">Sign out</button>`
                }
            </div>
        </div>
    </header>`;
}

function alertHtml(message: string): string {
    return `<div class="rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800" role="alert">${escapeHtml(message)}</div>`;
}

function footerHtml(): string {
    return `<footer class="mt-16 border-t border-slate-200 py-8 text-center text-xs text-slate-400">
        Immutable source packages · GitHub OIDC publishing · D1 + R2
    </footer>`;
}

function mount(content: string): void {
    root.innerHTML = `<div class="flex min-h-screen flex-col">${navHtml()}<main class="mx-auto w-full max-w-6xl flex-1 px-4 py-10 sm:px-6">${content}</main>${footerHtml()}</div>`;
    const logout = document.getElementById('logout-button');
    logout?.addEventListener('click', async () => {
        logout.setAttribute('disabled', 'true');
        try {
            await api<void>('/api/auth/logout', { method: 'POST' });
            window.location.href = '/';
        } catch (error) {
            window.alert(error instanceof Error ? error.message : 'Sign out failed');
            logout.removeAttribute('disabled');
        }
    });
}

function renderLanding(): void {
    const feature = (title: string, text: string, icon: string): string =>
        `<div class="rounded-2xl border border-slate-200 bg-white p-6 shadow-sm">
            <div class="mb-4 flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-50 text-indigo-600">${icon}</div>
            <h3 class="text-base font-semibold text-slate-900">${title}</h3>
            <p class="mt-2 text-sm leading-6 text-slate-600">${text}</p>
        </div>`;
    mount(`<section class="relative overflow-hidden rounded-3xl border border-slate-200 bg-white px-6 py-14 shadow-sm sm:px-12">
            <div class="pointer-events-none absolute -right-24 -top-24 h-72 w-72 rounded-full bg-indigo-100 blur-3xl"></div>
            <div class="pointer-events-none absolute -bottom-32 left-1/3 h-64 w-64 rounded-full bg-sky-100 blur-3xl"></div>
            <div class="relative max-w-2xl">
                <span class="inline-flex items-center gap-1.5 rounded-full border border-indigo-200 bg-indigo-50 px-3 py-1 text-xs font-semibold text-indigo-700">${shieldIcon()} Trusted publishing from GitHub Releases</span>
                <h1 class="mt-5 text-4xl font-extrabold tracking-tight text-slate-900 sm:text-5xl">Packages that stay exactly what you published.</h1>
                <p class="mt-4 text-lg leading-8 text-slate-600">Publish immutable source packages with a GitHub Release, pin every dependency to an exact digest, and download publicly from the edge.</p>
                <div class="mt-8 flex flex-wrap gap-3">
                    <a href="/auth/github" class="inline-flex items-center justify-center rounded-xl bg-indigo-600 px-5 py-3 text-sm font-semibold text-white shadow-sm shadow-indigo-200 transition hover:bg-indigo-500">Sign in to create a package</a>
                    <a href="#features" class="inline-flex items-center justify-center rounded-xl border border-slate-200 bg-white px-5 py-3 text-sm font-semibold text-slate-700 transition hover:bg-slate-50">How it works</a>
                </div>
            </div>
        </section>
        <section id="features" class="mt-10 grid gap-5 md:grid-cols-3">
            ${feature('Per-package releases', 'Each package owns its version. Publishing the same version again is a no-op or a conflict — never an overwrite.', packageIcon())}
            ${feature('Trusted publishers', 'A package names the repository, workflow, and optional environment allowed to publish through GitHub OIDC.', shieldIcon())}
            ${feature('Exact pins for consumers', 'Resolve x, x.y, or latest once. The lockfile keeps the exact version, URL, and SHA-256 for offline runs.', '<svg class="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="M9 12.8 11.2 15 15 11.2M7.5 7.5 6 6a4.2 4.2 0 0 0-5.9 5.9l3 3A4.2 4.2 0 0 0 9 14.6m7.5-7.5L18 6a4.2 4.2 0 0 1 5.9 5.9l-3 3a4.2 4.2 0 0 1-5.9.3"/></svg>')}
        </section>`);
}

function packageCard(pkg: PackageSummary): string {
    return `<a href="/packages/${encodeURIComponent(pkg.name)}" class="group flex items-center justify-between rounded-2xl border border-slate-200 bg-white p-5 shadow-sm transition hover:-translate-y-0.5 hover:border-indigo-200 hover:shadow-md">
        <div class="flex items-center gap-4">
            <span class="flex h-10 w-10 items-center justify-center rounded-xl bg-slate-100 text-slate-600 transition group-hover:bg-indigo-50 group-hover:text-indigo-600">${packageIcon()}</span>
            <div><p class="font-semibold text-slate-900">${escapeHtml(pkg.name)}</p><p class="text-xs text-slate-500">Created ${formatDate(new Date(pkg.created_at * 1000).toISOString())}</p></div>
        </div>
        <svg class="h-5 w-5 text-slate-300 transition group-hover:translate-x-0.5 group-hover:text-indigo-500" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="m9 5 7 7-7 7"/></svg>
    </a>`;
}

function bindCreatePackage(): void {
    const form = document.getElementById('create-package-form') as HTMLFormElement | null;
    const errorBox = document.getElementById('create-package-error');
    form?.addEventListener('submit', async (event) => {
        event.preventDefault();
        if (errorBox) {
            errorBox.innerHTML = '';
        }
        const data = new FormData(form);
        const name = String(data.get('name') ?? '');
        const submit = form.querySelector('button[type="submit"]') as HTMLButtonElement | null;
        if (submit) {
            submit.disabled = true;
        }
        try {
            const created = await api<{ package: { name: string } }>('/api/packages', {
                method: 'POST',
                body: JSON.stringify({ name }),
            });
            window.location.href = `/packages/${encodeURIComponent(created.package.name)}`;
        } catch (error) {
            if (errorBox) {
                errorBox.innerHTML = alertHtml(
                    error instanceof Error ? error.message : 'Could not create package',
                );
            }
            if (submit) {
                submit.disabled = false;
            }
        }
    });
}

async function renderDashboard(): Promise<void> {
    if (session.user === null) {
        renderLanding();
        return;
    }
    try {
        const response = await api<{ packages: PackageSummary[] }>('/api/packages');
        const packages = response.packages;
        mount(`<div class="grid gap-8 lg:grid-cols-[1fr_320px]">
            <section>
                <div class="flex items-end justify-between">
                    <div><p class="text-sm font-semibold uppercase tracking-wider text-indigo-600">Workspace</p><h1 class="mt-1 text-3xl font-bold tracking-tight text-slate-900">Your packages</h1><p class="mt-2 text-sm text-slate-600">Create a package here before publishing it from a GitHub Release.</p></div>
                </div>
                <div class="mt-6 grid gap-4 sm:grid-cols-2">
                    ${packages.length === 0 ? `<div class="col-span-full rounded-2xl border border-dashed border-slate-300 bg-white/60 p-10 text-center"><div class="mx-auto flex h-12 w-12 items-center justify-center rounded-2xl bg-slate-100 text-slate-500">${packageIcon()}</div><p class="mt-4 font-medium text-slate-700">No packages yet</p><p class="mt-1 text-sm text-slate-500">Create your first package to reserve its name and configure trusted publishers.</p></div>` : packages.map(packageCard).join('')}
                </div>
            </section>
            <aside class="h-fit rounded-2xl border border-slate-200 bg-white p-6 shadow-sm">
                <div class="flex items-center gap-2 text-slate-900">${packageIcon()}<h2 class="font-semibold">Create package</h2></div>
                <p class="mt-2 text-sm text-slate-600">Package names are globally unique, lowercase letters, digits, and underscores.</p>
                <form id="create-package-form" class="mt-5 space-y-4">
                    <label class="block"><span class="mb-1.5 block text-xs font-semibold uppercase tracking-wide text-slate-500">Package name</span><input name="name" required pattern="[a-z][a-z0-9_]{0,63}" placeholder="my_package" autocomplete="off" class="w-full rounded-xl border border-slate-200 bg-white px-3.5 py-2.5 text-sm shadow-sm outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-100" /></label>
                    <div id="create-package-error"></div>
                    <button type="submit" class="w-full rounded-xl bg-indigo-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm shadow-indigo-200 transition hover:bg-indigo-500 disabled:opacity-60">Create package</button>
                </form>
            </aside>
        </div>`);
        bindCreatePackage();
    } catch (error) {
        mount(
            `<div class="mx-auto max-w-xl">${alertHtml(error instanceof Error ? error.message : 'Could not load dashboard')}</div>`,
        );
    }
}

function versionCard(version: VersionItem): string {
    return `<article class="flex flex-col gap-4 rounded-2xl border border-slate-200 bg-white p-5 shadow-sm sm:flex-row sm:items-center sm:justify-between">
        <div class="min-w-0">
            <div class="flex flex-wrap items-center gap-2"><h3 class="text-lg font-bold tracking-tight text-slate-900">${escapeHtml(version.package)}@${escapeHtml(version.version)}</h3><span class="rounded-full bg-emerald-50 px-2.5 py-0.5 text-xs font-semibold text-emerald-700">immutable</span></div>
            <div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-slate-500">
                <span>${formatBytes(version.size)}</span>
                <span>Published ${formatDate(version.published_at)}</span>
                <span class="font-mono text-slate-400" title="${escapeHtml(version.sha256)}">sha256:${escapeHtml(version.sha256.slice(0, 16))}…</span>
            </div>
        </div>
        <a href="${escapeHtml(version.url)}" class="inline-flex shrink-0 items-center justify-center gap-2 rounded-xl border border-slate-200 bg-white px-4 py-2 text-sm font-semibold text-slate-700 shadow-sm transition hover:border-indigo-200 hover:bg-indigo-50 hover:text-indigo-700">
            <svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="M12 3v12m0 0 4-4m-4 4-4-4M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/></svg>
            Download zip
        </a>
    </article>`;
}

function publisherRow(publisher: PublisherItem, canManage: boolean): string {
    return `<li class="rounded-xl border border-slate-200 bg-slate-50/70 p-3">
        <div class="flex items-start justify-between gap-3">
            <div class="min-w-0">
                <p class="truncate text-sm font-semibold text-slate-800">${escapeHtml(publisher.repository)}</p>
                <p class="mt-0.5 break-all font-mono text-xs text-slate-500">${escapeHtml(publisher.workflow_path)}</p>
                <p class="mt-1 text-xs text-slate-500">${publisher.environment === '' ? 'Any environment' : `Environment: ${escapeHtml(publisher.environment)}`}</p>
            </div>
            ${
                canManage
                    ? `<button type="button" data-remove-publisher="${escapeHtml(publisher.id)}" class="shrink-0 rounded-lg border border-slate-200 bg-white px-2.5 py-1 text-xs font-semibold text-slate-600 transition hover:border-rose-200 hover:text-rose-700">Revoke</button>`
                    : ''
            }
        </div>
    </li>`;
}

function bindPackageActions(pkg: string): void {
    const form = document.getElementById('add-publisher-form') as HTMLFormElement | null;
    const errorBox = document.getElementById('publisher-error');
    form?.addEventListener('submit', async (event) => {
        event.preventDefault();
        if (errorBox) {
            errorBox.innerHTML = '';
        }
        const data = new FormData(form);
        const payload = {
            repository: String(data.get('repository') ?? ''),
            workflow_path: String(data.get('workflow_path') ?? ''),
            environment: String(data.get('environment') ?? ''),
        };
        const submit = form.querySelector('button[type="submit"]') as HTMLButtonElement | null;
        if (submit) {
            submit.disabled = true;
        }
        try {
            await api(`/api/packages/${encodeURIComponent(pkg)}/publishers`, {
                method: 'POST',
                body: JSON.stringify(payload),
            });
            await renderPackage(pkg);
        } catch (error) {
            if (errorBox) {
                errorBox.innerHTML = alertHtml(
                    error instanceof Error ? error.message : 'Could not add publisher',
                );
            }
            if (submit) {
                submit.disabled = false;
            }
        }
    });

    for (const button of root.querySelectorAll<HTMLButtonElement>('[data-remove-publisher]')) {
        button.addEventListener('click', async () => {
            const id = button.dataset.removePublisher ?? '';
            button.disabled = true;
            try {
                await api(
                    `/api/packages/${encodeURIComponent(pkg)}/publishers/${encodeURIComponent(id)}/remove`,
                    { method: 'POST' },
                );
                await renderPackage(pkg);
            } catch (error) {
                button.disabled = false;
                if (errorBox) {
                    errorBox.innerHTML = alertHtml(
                        error instanceof Error ? error.message : 'Could not revoke publisher',
                    );
                }
            }
        });
    }
}

async function renderPackage(pkg: string): Promise<void> {
    try {
        const details = await api<PackageDetails>(`/api/packages/${encodeURIComponent(pkg)}`);
        const versions = details.versions;
        const publishers = details.publishers;
        const owner = details.package.owner_login;
        const canManage = details.viewer.can_manage;
        mount(`<div class="mb-6"><a href="/" class="inline-flex items-center gap-1 text-sm font-medium text-slate-500 transition hover:text-indigo-600"><svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="m15 19-7-7 7-7"/></svg>All packages</a></div>
            <header class="flex flex-col gap-4 rounded-2xl border border-slate-200 bg-white p-6 shadow-sm sm:flex-row sm:items-center sm:justify-between">
                <div class="flex items-center gap-4">
                    <span class="flex h-14 w-14 items-center justify-center rounded-2xl bg-indigo-600 text-white shadow-sm shadow-indigo-200">${packageIcon()}</span>
                    <div><h1 class="text-3xl font-bold tracking-tight text-slate-900">${escapeHtml(details.package.name)}</h1><p class="mt-1 text-sm text-slate-500">Owned by <span class="font-semibold text-slate-700">${escapeHtml(owner)}</span></p></div>
                </div>
                <div class="flex flex-wrap gap-2"><span class="rounded-full border border-slate-200 bg-slate-50 px-3 py-1 text-xs font-semibold text-slate-600">${versions.length} version${versions.length === 1 ? '' : 's'}</span><span class="rounded-full border border-slate-200 bg-slate-50 px-3 py-1 text-xs font-semibold text-slate-600">${publishers.length} trusted publisher${publishers.length === 1 ? '' : 's'}</span></div>
            </header>
            <div class="mt-8 grid gap-8 lg:grid-cols-[1fr_340px]">
                <section>
                    <h2 class="text-lg font-semibold text-slate-900">Versions</h2>
                    <p class="mt-1 text-sm text-slate-600">Publish with a GitHub Release tagged <code class="rounded bg-slate-100 px-1.5 py-0.5 font-mono text-xs text-slate-700">${escapeHtml(details.package.name)}@vX.Y.Z</code>.</p>
                    <div class="mt-5 space-y-4">
                        ${versions.length === 0 ? `<div class="rounded-2xl border border-dashed border-slate-300 bg-white/60 p-10 text-center"><p class="font-medium text-slate-700">No versions published yet</p><p class="mt-1 text-sm text-slate-500">Create a GitHub Release for a trusted publisher to publish the first version.</p></div>` : versions.map(versionCard).join('')}
                    </div>
                </section>
                <aside class="space-y-5">
                    <section class="rounded-2xl border border-slate-200 bg-white p-5 shadow-sm">
                        <div class="flex items-center gap-2 text-slate-900">${shieldIcon()}<h2 class="font-semibold">Trusted publishers</h2></div>
                        <p class="mt-2 text-sm leading-6 text-slate-600">Only these GitHub repositories, workflows, and environments can publish to this package.</p>
                        <ul class="mt-4 space-y-3">${publishers.length === 0 ? `<li class="rounded-xl border border-dashed border-slate-300 p-4 text-center text-sm text-slate-500">No trusted publishers configured.</li>` : publishers.map((p) => publisherRow(p, canManage)).join('')}</ul>
                        ${
                            canManage
                                ? `<form id="add-publisher-form" class="mt-5 space-y-3 border-t border-slate-100 pt-5">
                                    <p class="text-sm font-semibold text-slate-800">Add trusted publisher</p>
                                    <label class="block"><span class="mb-1 block text-xs font-semibold uppercase tracking-wide text-slate-500">Repository</span><input name="repository" required placeholder="owner/repo" autocomplete="off" class="w-full rounded-xl border border-slate-200 bg-white px-3 py-2 text-sm shadow-sm outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-100" /></label>
                                    <label class="block"><span class="mb-1 block text-xs font-semibold uppercase tracking-wide text-slate-500">Workflow path</span><input name="workflow_path" required value=".github/workflows/publish-package.yml" autocomplete="off" class="w-full rounded-xl border border-slate-200 bg-white px-3 py-2 font-mono text-xs shadow-sm outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-100" /></label>
                                    <label class="block"><span class="mb-1 block text-xs font-semibold uppercase tracking-wide text-slate-500">Environment <span class="font-normal normal-case text-slate-400">(optional)</span></span><input name="environment" placeholder="production" autocomplete="off" class="w-full rounded-xl border border-slate-200 bg-white px-3 py-2 text-sm shadow-sm outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-100" /></label>
                                    <div id="publisher-error"></div>
                                    <button type="submit" class="w-full rounded-xl bg-indigo-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm shadow-indigo-200 transition hover:bg-indigo-500 disabled:opacity-60">Add publisher</button>
                                </form>`
                                : `<p class="mt-5 border-t border-slate-100 pt-4 text-xs text-slate-500">${details.viewer.login === null ? `<a href="/auth/github?redirect_to=${encodeURIComponent(`/packages/${details.package.name}`)}" class="font-semibold text-indigo-600 hover:underline">Sign in as the owner</a> to manage publishers.` : 'Only the package owner can manage publishers.'}</p>`
                        }
                    </section>
                </aside>
            </div>`);
        bindPackageActions(details.package.name);
    } catch (error) {
        mount(
            `<div class="mx-auto max-w-xl space-y-4"><a href="/" class="inline-flex items-center gap-1 text-sm font-medium text-slate-500 hover:text-indigo-600">← Back to packages</a>${alertHtml(error instanceof Error ? error.message : 'Could not load package')}</div>`,
        );
    }
}

async function boot(): Promise<void> {
    try {
        session = await api<SessionInfo>('/api/session');
    } catch (error) {
        mount(
            `<div class="mx-auto max-w-xl">${alertHtml(error instanceof Error ? error.message : 'Could not load session')}</div>`,
        );
        return;
    }
    const path = window.location.pathname;
    const packageMatch = /^\/packages\/([^/]+)\/?$/.exec(path);
    if (packageMatch !== null) {
        let pkg = packageMatch[1] ?? '';
        try {
            pkg = decodeURIComponent(pkg);
        } catch {
            // keep raw path segment
        }
        await renderPackage(pkg);
        return;
    }
    if (path === '/' || path === '') {
        await renderDashboard();
        return;
    }
    mount(
        `<div class="mx-auto max-w-xl text-center"><p class="text-sm font-semibold uppercase tracking-wider text-indigo-600">404</p><h1 class="mt-2 text-3xl font-bold tracking-tight text-slate-900">Page not found</h1><p class="mt-3 text-slate-600">The page you requested does not exist in this registry.</p><a href="/" class="mt-6 inline-flex rounded-xl bg-indigo-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm hover:bg-indigo-500">Go to the dashboard</a></div>`,
    );
}

void boot();
