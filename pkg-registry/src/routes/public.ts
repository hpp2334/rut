import type { Context } from 'hono';
import { Hono } from 'hono';
import { cxHandler } from '../cx';
import type { AppEnv, Cx } from '../env';
import { errorResponse, jsonResponse } from '../logics/security';
import { createPublicBoundary, preflight } from '../middleware/publicBoundary';
import { createRateLimit } from '../middleware/rateLimit';
import {
    isExactVersionRef,
    isValidPackageName,
    parseVersionRef,
    type VersionRef,
    type VersionRow,
    versionMetadata,
} from '../storages';

async function loadPackageAndVersion(
    cx: Cx,
    c: Context<AppEnv>,
): Promise<
    | { ok: true; package: string; ref: VersionRef; row: VersionRow }
    | { ok: false; response: Response }
> {
    const pkg = c.req.param('pkg') ?? '';
    const rawRef = c.req.param('ref') ?? '';
    if (!isValidPackageName(pkg)) {
        return {
            ok: false,
            response: errorResponse(400, 'invalid_package', 'Invalid package name.'),
        };
    }
    const ref = parseVersionRef(rawRef);
    if (ref === null) {
        return {
            ok: false,
            response: errorResponse(400, 'invalid_version', 'Invalid version reference.'),
        };
    }
    const pkgRow = await cx.storage.package.getPackage(pkg);
    if (pkgRow === null) {
        return {
            ok: false,
            response: errorResponse(404, 'package_not_found', 'Package not found.'),
        };
    }
    const row = await cx.storage.version.resolveVersion(pkg, ref);
    if (row === null) {
        return {
            ok: false,
            response: errorResponse(404, 'version_not_found', 'Version not found.'),
        };
    }
    return { ok: true, package: pkg, ref, row };
}

async function getPackageHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const pkg = c.req.param('pkg') ?? '';
    if (!isValidPackageName(pkg)) {
        return errorResponse(400, 'invalid_package', 'Invalid package name.');
    }
    const pkgRow = await cx.storage.package.getPackage(pkg);
    if (pkgRow === null) {
        return errorResponse(404, 'package_not_found', 'Package not found.');
    }
    const versions = await cx.storage.version.listVersions(pkg);
    return jsonResponse(
        {
            package: pkg,
            versions: versions.map((row) => versionMetadata(row, cx.env.PUBLIC_ORIGIN)),
        },
        200,
        { 'Cache-Control': 'no-store' },
    );
}

async function getVersionMetadataHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const loaded = await loadPackageAndVersion(cx, c);
    if (!loaded.ok) {
        return loaded.response;
    }
    const body = versionMetadata(loaded.row, cx.env.PUBLIC_ORIGIN);
    const headers: Record<string, string> = {
        'Content-Type': 'application/json; charset=UTF-8',
    };
    if (isExactVersionRef(loaded.ref)) {
        headers['Cache-Control'] = 'public, max-age=31536000, immutable';
        headers.ETag = `"${loaded.row.sha256}"`;
    } else {
        headers['Cache-Control'] = 'no-store';
    }
    return jsonResponse(body, 200, headers);
}

function zipHeaders(pkg: string, ref: VersionRef, row: VersionRow, size: number): Headers {
    const headers = new Headers();
    headers.set('Content-Type', 'application/zip');
    headers.set('Content-Length', String(size));
    headers.set('Content-Disposition', `attachment; filename="${pkg}-${row.version}.zip"`);
    headers.set('Cross-Origin-Resource-Policy', 'cross-origin');
    if (isExactVersionRef(ref)) {
        headers.set('Cache-Control', 'public, max-age=31536000, immutable');
        headers.set('ETag', `"${row.sha256}"`);
    } else {
        headers.set('Cache-Control', 'no-store');
    }
    return headers;
}

async function getZipHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const loaded = await loadPackageAndVersion(cx, c);
    if (!loaded.ok) {
        return loaded.response;
    }
    const object = await cx.env.PKGS.get(`sha256/${loaded.row.sha256}`);
    if (object === null) {
        return errorResponse(500, 'storage_error', 'Package bytes are unavailable.');
    }
    const headers = zipHeaders(loaded.package, loaded.ref, loaded.row, object.size);
    return new Response(object.body, { status: 200, headers });
}

async function headZipHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const loaded = await loadPackageAndVersion(cx, c);
    if (!loaded.ok) {
        return loaded.response;
    }
    const object = await cx.env.PKGS.head(`sha256/${loaded.row.sha256}`);
    if (object === null) {
        return errorResponse(500, 'storage_error', 'Package bytes are unavailable.');
    }
    const headers = zipHeaders(loaded.package, loaded.ref, loaded.row, object.size);
    return new Response(null, { status: 200, headers });
}

export function createPublicApi(): Hono<AppEnv> {
    const publicApi = new Hono<AppEnv>();
    const publicBoundary = createPublicBoundary();
    const downloadRateLimit = createRateLimit('download');

    publicApi.options('/packages/:pkg', () => preflight());
    publicApi.get(
        '/packages/:pkg',
        publicBoundary,
        downloadRateLimit,
        cxHandler(getPackageHandler),
    );

    publicApi.options('/packages/:pkg/versions/:ref', () => preflight());
    publicApi.get(
        '/packages/:pkg/versions/:ref',
        publicBoundary,
        downloadRateLimit,
        cxHandler(getVersionMetadataHandler),
    );

    publicApi.options('/packages/:pkg/versions/:ref/pkg.zip', () => preflight());
    publicApi.get(
        '/packages/:pkg/versions/:ref/pkg.zip',
        publicBoundary,
        downloadRateLimit,
        cxHandler(getZipHandler),
    );
    publicApi.on(
        'HEAD',
        '/packages/:pkg/versions/:ref/pkg.zip',
        publicBoundary,
        downloadRateLimit,
        cxHandler(headZipHandler),
    );

    return publicApi;
}
