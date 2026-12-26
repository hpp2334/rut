import type { ReactNode } from 'react';
import { signInHref } from '../api/client';
import { LinkIcon, PackageIcon, ShieldIcon } from '../components/icons';
import { buttonPrimary, buttonSecondary, cardClass } from '../components/ui';

const featureIconClass =
    'mb-4 flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-50 text-indigo-600';

function Feature({ title, text, icon }: { title: string; text: string; icon: ReactNode }) {
    return (
        <div className={cardClass}>
            <div className={featureIconClass}>{icon}</div>
            <h3 className="text-base font-semibold text-slate-900">{title}</h3>
            <p className="mt-2 text-sm leading-6 text-slate-600">{text}</p>
        </div>
    );
}

export function Landing() {
    return (
        <>
            <section className="relative overflow-hidden rounded-3xl border border-slate-200 bg-white px-6 py-14 shadow-sm sm:px-12">
                <div className="pointer-events-none absolute -right-24 -top-24 h-72 w-72 rounded-full bg-indigo-100 blur-3xl" />
                <div className="pointer-events-none absolute -bottom-32 left-1/3 h-64 w-64 rounded-full bg-sky-100 blur-3xl" />
                <div className="relative max-w-2xl">
                    <span className="inline-flex items-center gap-1.5 rounded-full border border-indigo-200 bg-indigo-50 px-3 py-1 text-xs font-semibold text-indigo-700">
                        <ShieldIcon /> Trusted publishing from GitHub Releases
                    </span>
                    <h1 className="mt-5 text-4xl font-extrabold tracking-tight text-slate-900 sm:text-5xl">
                        Packages that stay exactly what you published.
                    </h1>
                    <p className="mt-4 text-lg leading-8 text-slate-600">
                        Publish immutable source packages with a GitHub Release, pin every
                        dependency to an exact digest, and download publicly from the edge.
                    </p>
                    <div className="mt-8 flex flex-wrap gap-3">
                        <a href={signInHref()} className={buttonPrimary}>
                            Sign in to create a package
                        </a>
                        <a href="#features" className={buttonSecondary}>
                            How it works
                        </a>
                    </div>
                </div>
            </section>
            <section id="features" className="mt-10 grid gap-5 md:grid-cols-3">
                <Feature
                    title="Per-package releases"
                    text="Each package owns its version. Publishing the same version again is a no-op or a conflict — never an overwrite."
                    icon={<PackageIcon />}
                />
                <Feature
                    title="Trusted publishers"
                    text="A package names the repository, workflow, and optional environment allowed to publish through GitHub OIDC."
                    icon={<ShieldIcon />}
                />
                <Feature
                    title="Exact pins for consumers"
                    text="Resolve x, x.y, or latest once. The lockfile keeps the exact version, URL, and SHA-256 for offline runs."
                    icon={<LinkIcon />}
                />
            </section>
        </>
    );
}
