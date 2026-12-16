(()=>{let e=document.getElementById("app");if(null===e)throw Error("missing #app root");let t={user:null,csrfToken:null};function s(e){return String(e).replaceAll("&","&amp;").replaceAll("<","&lt;").replaceAll(">","&gt;").replaceAll('"',"&quot;").replaceAll("'","&#39;")}async function a(e,s={}){let o=new Headers(s.headers??void 0);void 0!==s.body&&o.set("Content-Type","application/json"),null!==t.csrfToken&&o.set("X-CSRF-Token",t.csrfToken);let r=await fetch(e,{...s,headers:o});if(204===r.status)return;let i=await r.text(),n=null;if(i.length>0)try{n=JSON.parse(i)}catch{n=null}if(!r.ok){let e=n;throw Error(e?.error?.message??`Request failed (${r.status})`)}return n}function o(e){let t=new Date(e);return Number.isNaN(t.valueOf())?e:t.toLocaleDateString(void 0,{year:"numeric",month:"short",day:"numeric"})}function r(){return'<svg class="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="M12 3 5 6v6c0 4.4 2.9 7.7 7 9 4.1-1.3 7-4.6 7-9V6l-7-3Z"/><path stroke-linecap="round" stroke-linejoin="round" d="m9 12 2 2 4-4"/></svg>'}function i(){return'<svg class="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="m12 3 8 4.5v9L12 21l-8-4.5v-9L12 3Z"/><path stroke-linecap="round" stroke-linejoin="round" d="m4.3 7.6 7.7 4.3 7.7-4.3M12 12v9"/></svg>'}function n(e){return`<div class="rounded-xl border border-rose-200 bg-rose-50 px-4 py-3 text-sm text-rose-800" role="alert">${s(e)}</div>`}function l(o){let r;e.innerHTML=`<div class="flex min-h-screen flex-col">${r=t.user,`<header class="sticky top-0 z-20 border-b border-slate-200/80 bg-white/80 backdrop-blur">
        <div class="mx-auto flex h-16 max-w-6xl items-center justify-between px-4 sm:px-6">
            <a href="/" class="group flex items-center gap-2.5">
                <span class="flex h-9 w-9 items-center justify-center rounded-xl bg-indigo-600 text-white shadow-sm shadow-indigo-200 transition group-hover:bg-indigo-500">${i()}</span>
                <span class="text-lg font-bold tracking-tight text-slate-900">rut <span class="font-medium text-slate-500">registry</span></span>
            </a>
            <div class="flex items-center gap-3">
                ${null===r?`<a href="/auth/github" class="inline-flex items-center gap-2 rounded-lg bg-slate-900 px-4 py-2 text-sm font-semibold text-white shadow-sm transition hover:bg-slate-700">
                            <svg class="h-4 w-4" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M12 .5C5.7.5.6 5.6.6 11.9c0 5 3.2 9.3 7.7 10.8.6.1.8-.2.8-.6v-2.2c-3.1.7-3.8-1.3-3.8-1.3-.5-1.3-1.2-1.6-1.2-1.6-1-.7.1-.7.1-.7 1.1.1 1.7 1.1 1.7 1.1 1 1.7 2.6 1.2 3.2.9.1-.7.4-1.2.7-1.5-2.5-.3-5.1-1.2-5.1-5.5 0-1.2.4-2.2 1.1-3-.1-.3-.5-1.4.1-2.9 0 0 .9-.3 3.1 1.2a10 10 0 0 1 5.6 0c2.2-1.5 3.1-1.2 3.1-1.2.6 1.5.2 2.6.1 2.9.7.8 1.1 1.8 1.1 3 0 4.3-2.6 5.2-5.1 5.5.4.3.8 1 .8 2.1v3.1c0 .3.2.7.8.6a11.4 11.4 0 0 0 7.7-10.8C23.4 5.6 18.3.5 12 .5Z"/></svg>
                            Sign in with GitHub
                        </a>`:`<span class="hidden items-center gap-2 text-sm text-slate-600 sm:flex">
                            <span class="flex h-7 w-7 items-center justify-center rounded-full bg-indigo-100 text-xs font-bold text-indigo-700">${s(r.login.slice(0,1).toUpperCase())}</span>
                            ${s(r.login)}
                        </span>
                        <button id="logout-button" type="button" class="rounded-lg border border-slate-200 bg-white px-3 py-1.5 text-sm font-medium text-slate-700 shadow-sm transition hover:border-slate-300 hover:bg-slate-50">Sign out</button>`}
            </div>
        </div>
    </header>`}<main class="mx-auto w-full max-w-6xl flex-1 px-4 py-10 sm:px-6">${o}</main><footer class="mt-16 border-t border-slate-200 py-8 text-center text-xs text-slate-400">
        Immutable source packages \xb7 GitHub OIDC publishing \xb7 D1 + R2
    </footer></div>`;let n=document.getElementById("logout-button");n?.addEventListener("click",async()=>{n.setAttribute("disabled","true");try{await a("/api/auth/logout",{method:"POST"}),window.location.href="/"}catch(e){window.alert(e instanceof Error?e.message:"Sign out failed"),n.removeAttribute("disabled")}})}function d(e){return`<a href="/packages/${encodeURIComponent(e.name)}" class="group flex items-center justify-between rounded-2xl border border-slate-200 bg-white p-5 shadow-sm transition hover:-translate-y-0.5 hover:border-indigo-200 hover:shadow-md">
        <div class="flex items-center gap-4">
            <span class="flex h-10 w-10 items-center justify-center rounded-xl bg-slate-100 text-slate-600 transition group-hover:bg-indigo-50 group-hover:text-indigo-600">${i()}</span>
            <div><p class="font-semibold text-slate-900">${s(e.name)}</p><p class="text-xs text-slate-500">Created ${o(new Date(1e3*e.created_at).toISOString())}</p></div>
        </div>
        <svg class="h-5 w-5 text-slate-300 transition group-hover:translate-x-0.5 group-hover:text-indigo-500" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="m9 5 7 7-7 7"/></svg>
    </a>`}function c(e){var t;return`<article class="flex flex-col gap-4 rounded-2xl border border-slate-200 bg-white p-5 shadow-sm sm:flex-row sm:items-center sm:justify-between">
        <div class="min-w-0">
            <div class="flex flex-wrap items-center gap-2"><h3 class="text-lg font-bold tracking-tight text-slate-900">${s(e.package)}@${s(e.version)}</h3><span class="rounded-full bg-emerald-50 px-2.5 py-0.5 text-xs font-semibold text-emerald-700">immutable</span></div>
            <div class="mt-2 flex flex-wrap items-center gap-x-4 gap-y-1 text-xs text-slate-500">
                <span>${(t=e.size)<1024?`${t} B`:t<1048576?`${(t/1024).toFixed(1)} KiB`:`${(t/1048576).toFixed(1)} MiB`}</span>
                <span>Published ${o(e.published_at)}</span>
                <span class="font-mono text-slate-400" title="${s(e.sha256)}">sha256:${s(e.sha256.slice(0,16))}…</span>
            </div>
        </div>
        <a href="${s(e.url)}" class="inline-flex shrink-0 items-center justify-center gap-2 rounded-xl border border-slate-200 bg-white px-4 py-2 text-sm font-semibold text-slate-700 shadow-sm transition hover:border-indigo-200 hover:bg-indigo-50 hover:text-indigo-700">
            <svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="M12 3v12m0 0 4-4m-4 4-4-4M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/></svg>
            Download zip
        </a>
    </article>`}!async function(){try{t=await a("/api/session")}catch(e){l(`<div class="mx-auto max-w-xl">${n(e instanceof Error?e.message:"Could not load session")}</div>`);return}let o=window.location.pathname,p=/^\/packages\/([^/]+)\/?$/.exec(o);if(null!==p){let t=p[1]??"";try{t=decodeURIComponent(t)}catch{}await async function t(o){try{let p=await a(`/api/packages/${encodeURIComponent(o)}`),u=p.versions,m=p.publishers,g=p.package.owner_login,x=p.viewer.can_manage;l(`<div class="mb-6"><a href="/" class="inline-flex items-center gap-1 text-sm font-medium text-slate-500 transition hover:text-indigo-600"><svg class="h-4 w-4" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="m15 19-7-7 7-7"/></svg>All packages</a></div>
            <header class="flex flex-col gap-4 rounded-2xl border border-slate-200 bg-white p-6 shadow-sm sm:flex-row sm:items-center sm:justify-between">
                <div class="flex items-center gap-4">
                    <span class="flex h-14 w-14 items-center justify-center rounded-2xl bg-indigo-600 text-white shadow-sm shadow-indigo-200">${i()}</span>
                    <div><h1 class="text-3xl font-bold tracking-tight text-slate-900">${s(p.package.name)}</h1><p class="mt-1 text-sm text-slate-500">Owned by <span class="font-semibold text-slate-700">${s(g)}</span></p></div>
                </div>
                <div class="flex flex-wrap gap-2"><span class="rounded-full border border-slate-200 bg-slate-50 px-3 py-1 text-xs font-semibold text-slate-600">${u.length} version${1===u.length?"":"s"}</span><span class="rounded-full border border-slate-200 bg-slate-50 px-3 py-1 text-xs font-semibold text-slate-600">${m.length} trusted publisher${1===m.length?"":"s"}</span></div>
            </header>
            <div class="mt-8 grid gap-8 lg:grid-cols-[1fr_340px]">
                <section>
                    <h2 class="text-lg font-semibold text-slate-900">Versions</h2>
                    <p class="mt-1 text-sm text-slate-600">Publish with a GitHub Release tagged <code class="rounded bg-slate-100 px-1.5 py-0.5 font-mono text-xs text-slate-700">${s(p.package.name)}@vX.Y.Z</code>.</p>
                    <div class="mt-5 space-y-4">
                        ${0===u.length?'<div class="rounded-2xl border border-dashed border-slate-300 bg-white/60 p-10 text-center"><p class="font-medium text-slate-700">No versions published yet</p><p class="mt-1 text-sm text-slate-500">Create a GitHub Release for a trusted publisher to publish the first version.</p></div>':u.map(c).join("")}
                    </div>
                </section>
                <aside class="space-y-5">
                    <section class="rounded-2xl border border-slate-200 bg-white p-5 shadow-sm">
                        <div class="flex items-center gap-2 text-slate-900">${r()}<h2 class="font-semibold">Trusted publishers</h2></div>
                        <p class="mt-2 text-sm leading-6 text-slate-600">Only these GitHub repositories, workflows, and environments can publish to this package.</p>
                        <ul class="mt-4 space-y-3">${0===m.length?'<li class="rounded-xl border border-dashed border-slate-300 p-4 text-center text-sm text-slate-500">No trusted publishers configured.</li>':m.map(e=>`<li class="rounded-xl border border-slate-200 bg-slate-50/70 p-3">
        <div class="flex items-start justify-between gap-3">
            <div class="min-w-0">
                <p class="truncate text-sm font-semibold text-slate-800">${s(e.repository)}</p>
                <p class="mt-0.5 break-all font-mono text-xs text-slate-500">${s(e.workflow_path)}</p>
                <p class="mt-1 text-xs text-slate-500">${""===e.environment?"Any environment":`Environment: ${s(e.environment)}`}</p>
            </div>
            ${x?`<button type="button" data-remove-publisher="${s(e.id)}" class="shrink-0 rounded-lg border border-slate-200 bg-white px-2.5 py-1 text-xs font-semibold text-slate-600 transition hover:border-rose-200 hover:text-rose-700">Revoke</button>`:""}
        </div>
    </li>`).join("")}</ul>
                        ${x?`<form id="add-publisher-form" class="mt-5 space-y-3 border-t border-slate-100 pt-5">
                                    <p class="text-sm font-semibold text-slate-800">Add trusted publisher</p>
                                    <label class="block"><span class="mb-1 block text-xs font-semibold uppercase tracking-wide text-slate-500">Repository</span><input name="repository" required placeholder="owner/repo" autocomplete="off" class="w-full rounded-xl border border-slate-200 bg-white px-3 py-2 text-sm shadow-sm outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-100" /></label>
                                    <label class="block"><span class="mb-1 block text-xs font-semibold uppercase tracking-wide text-slate-500">Workflow path</span><input name="workflow_path" required value=".github/workflows/publish-package.yml" autocomplete="off" class="w-full rounded-xl border border-slate-200 bg-white px-3 py-2 font-mono text-xs shadow-sm outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-100" /></label>
                                    <label class="block"><span class="mb-1 block text-xs font-semibold uppercase tracking-wide text-slate-500">Environment <span class="font-normal normal-case text-slate-400">(optional)</span></span><input name="environment" placeholder="production" autocomplete="off" class="w-full rounded-xl border border-slate-200 bg-white px-3 py-2 text-sm shadow-sm outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-100" /></label>
                                    <div id="publisher-error"></div>
                                    <button type="submit" class="w-full rounded-xl bg-indigo-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm shadow-indigo-200 transition hover:bg-indigo-500 disabled:opacity-60">Add publisher</button>
                                </form>`:`<p class="mt-5 border-t border-slate-100 pt-4 text-xs text-slate-500">${null===p.viewer.login?`<a href="/auth/github?redirect_to=${encodeURIComponent(`/packages/${p.package.name}`)}" class="font-semibold text-indigo-600 hover:underline">Sign in as the owner</a> to manage publishers.`:"Only the package owner can manage publishers."}</p>`}
                    </section>
                </aside>
            </div>`);var d=p.package.name;let b=document.getElementById("add-publisher-form"),h=document.getElementById("publisher-error");for(let s of(b?.addEventListener("submit",async e=>{e.preventDefault(),h&&(h.innerHTML="");let s=new FormData(b),o={repository:String(s.get("repository")??""),workflow_path:String(s.get("workflow_path")??""),environment:String(s.get("environment")??"")},r=b.querySelector('button[type="submit"]');r&&(r.disabled=!0);try{await a(`/api/packages/${encodeURIComponent(d)}/publishers`,{method:"POST",body:JSON.stringify(o)}),await t(d)}catch(e){h&&(h.innerHTML=n(e instanceof Error?e.message:"Could not add publisher")),r&&(r.disabled=!1)}}),e.querySelectorAll("[data-remove-publisher]")))s.addEventListener("click",async()=>{let e=s.dataset.removePublisher??"";s.disabled=!0;try{await a(`/api/packages/${encodeURIComponent(d)}/publishers/${encodeURIComponent(e)}/remove`,{method:"POST"}),await t(d)}catch(e){s.disabled=!1,h&&(h.innerHTML=n(e instanceof Error?e.message:"Could not revoke publisher"))}})}catch(e){l(`<div class="mx-auto max-w-xl space-y-4"><a href="/" class="inline-flex items-center gap-1 text-sm font-medium text-slate-500 hover:text-indigo-600">← Back to packages</a>${n(e instanceof Error?e.message:"Could not load package")}</div>`)}}(t);return}"/"===o||""===o?await async function(){if(null===t.user){let e;return void(e=(e,t,s)=>`<div class="rounded-2xl border border-slate-200 bg-white p-6 shadow-sm">
            <div class="mb-4 flex h-10 w-10 items-center justify-center rounded-xl bg-indigo-50 text-indigo-600">${s}</div>
            <h3 class="text-base font-semibold text-slate-900">${e}</h3>
            <p class="mt-2 text-sm leading-6 text-slate-600">${t}</p>
        </div>`,l(`<section class="relative overflow-hidden rounded-3xl border border-slate-200 bg-white px-6 py-14 shadow-sm sm:px-12">
            <div class="pointer-events-none absolute -right-24 -top-24 h-72 w-72 rounded-full bg-indigo-100 blur-3xl"></div>
            <div class="pointer-events-none absolute -bottom-32 left-1/3 h-64 w-64 rounded-full bg-sky-100 blur-3xl"></div>
            <div class="relative max-w-2xl">
                <span class="inline-flex items-center gap-1.5 rounded-full border border-indigo-200 bg-indigo-50 px-3 py-1 text-xs font-semibold text-indigo-700">${r()} Trusted publishing from GitHub Releases</span>
                <h1 class="mt-5 text-4xl font-extrabold tracking-tight text-slate-900 sm:text-5xl">Packages that stay exactly what you published.</h1>
                <p class="mt-4 text-lg leading-8 text-slate-600">Publish immutable source packages with a GitHub Release, pin every dependency to an exact digest, and download publicly from the edge.</p>
                <div class="mt-8 flex flex-wrap gap-3">
                    <a href="/auth/github" class="inline-flex items-center justify-center rounded-xl bg-indigo-600 px-5 py-3 text-sm font-semibold text-white shadow-sm shadow-indigo-200 transition hover:bg-indigo-500">Sign in to create a package</a>
                    <a href="#features" class="inline-flex items-center justify-center rounded-xl border border-slate-200 bg-white px-5 py-3 text-sm font-semibold text-slate-700 transition hover:bg-slate-50">How it works</a>
                </div>
            </div>
        </section>
        <section id="features" class="mt-10 grid gap-5 md:grid-cols-3">
            ${e("Per-package releases","Each package owns its version. Publishing the same version again is a no-op or a conflict — never an overwrite.",i())}
            ${e("Trusted publishers","A package names the repository, workflow, and optional environment allowed to publish through GitHub OIDC.",r())}
            ${e("Exact pins for consumers","Resolve x, x.y, or latest once. The lockfile keeps the exact version, URL, and SHA-256 for offline runs.",'<svg class="h-5 w-5" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><path stroke-linecap="round" stroke-linejoin="round" d="M9 12.8 11.2 15 15 11.2M7.5 7.5 6 6a4.2 4.2 0 0 0-5.9 5.9l3 3A4.2 4.2 0 0 0 9 14.6m7.5-7.5L18 6a4.2 4.2 0 0 1 5.9 5.9l-3 3a4.2 4.2 0 0 1-5.9.3"/></svg>')}
        </section>`))}try{let e,t,s=(await a("/api/packages")).packages;l(`<div class="grid gap-8 lg:grid-cols-[1fr_320px]">
            <section>
                <div class="flex items-end justify-between">
                    <div><p class="text-sm font-semibold uppercase tracking-wider text-indigo-600">Workspace</p><h1 class="mt-1 text-3xl font-bold tracking-tight text-slate-900">Your packages</h1><p class="mt-2 text-sm text-slate-600">Create a package here before publishing it from a GitHub Release.</p></div>
                </div>
                <div class="mt-6 grid gap-4 sm:grid-cols-2">
                    ${0===s.length?`<div class="col-span-full rounded-2xl border border-dashed border-slate-300 bg-white/60 p-10 text-center"><div class="mx-auto flex h-12 w-12 items-center justify-center rounded-2xl bg-slate-100 text-slate-500">${i()}</div><p class="mt-4 font-medium text-slate-700">No packages yet</p><p class="mt-1 text-sm text-slate-500">Create your first package to reserve its name and configure trusted publishers.</p></div>`:s.map(d).join("")}
                </div>
            </section>
            <aside class="h-fit rounded-2xl border border-slate-200 bg-white p-6 shadow-sm">
                <div class="flex items-center gap-2 text-slate-900">${i()}<h2 class="font-semibold">Create package</h2></div>
                <p class="mt-2 text-sm text-slate-600">Package names are globally unique, lowercase letters, digits, and underscores.</p>
                <form id="create-package-form" class="mt-5 space-y-4">
                    <label class="block"><span class="mb-1.5 block text-xs font-semibold uppercase tracking-wide text-slate-500">Package name</span><input name="name" required pattern="[a-z][a-z0-9_]{0,63}" placeholder="my_package" autocomplete="off" class="w-full rounded-xl border border-slate-200 bg-white px-3.5 py-2.5 text-sm shadow-sm outline-none transition focus:border-indigo-400 focus:ring-2 focus:ring-indigo-100" /></label>
                    <div id="create-package-error"></div>
                    <button type="submit" class="w-full rounded-xl bg-indigo-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm shadow-indigo-200 transition hover:bg-indigo-500 disabled:opacity-60">Create package</button>
                </form>
            </aside>
        </div>`),e=document.getElementById("create-package-form"),t=document.getElementById("create-package-error"),e?.addEventListener("submit",async s=>{s.preventDefault(),t&&(t.innerHTML="");let o=String(new FormData(e).get("name")??""),r=e.querySelector('button[type="submit"]');r&&(r.disabled=!0);try{let e=await a("/api/packages",{method:"POST",body:JSON.stringify({name:o})});window.location.href=`/packages/${encodeURIComponent(e.package.name)}`}catch(e){t&&(t.innerHTML=n(e instanceof Error?e.message:"Could not create package")),r&&(r.disabled=!1)}})}catch(e){l(`<div class="mx-auto max-w-xl">${n(e instanceof Error?e.message:"Could not load dashboard")}</div>`)}}():l('<div class="mx-auto max-w-xl text-center"><p class="text-sm font-semibold uppercase tracking-wider text-indigo-600">404</p><h1 class="mt-2 text-3xl font-bold tracking-tight text-slate-900">Page not found</h1><p class="mt-3 text-slate-600">The page you requested does not exist in this registry.</p><a href="/" class="mt-6 inline-flex rounded-xl bg-indigo-600 px-4 py-2.5 text-sm font-semibold text-white shadow-sm hover:bg-indigo-500">Go to the dashboard</a></div>')}()})();