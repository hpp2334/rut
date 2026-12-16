import type { Context, MiddlewareHandler } from 'hono';
import { Hono } from 'hono';
import { cxHandler } from '../cx';
import type { AppEnv, Cx } from '../env';
import { errorResponse, jsonResponse, sha256Hex } from '../logics/security';
import { createRateLimit } from '../middleware/rateLimit';
import { isValidPackageName, parseVersion, type VersionRow, versionMetadata } from '../storages';

async function accessHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const identity = cx.oidcIdentity;
    if (identity === null) {
        return errorResponse(401, 'unauthorized', 'Valid GitHub OIDC token required.');
    }
    const pkg = c.req.param('pkg') ?? '';
    if (!isValidPackageName(pkg)) {
        return errorResponse(400, 'invalid_package', 'Invalid package name.');
    }
    const pkgRow = await cx.storage.package.getPackage(pkg);
    if (pkgRow === null) {
        return jsonResponse({ exists: false, can_publish: false }, 200, {
            'Cache-Control': 'no-store',
        });
    }
    const publisher = await cx.storage.publisher.findMatchingPublisher(pkg, identity);
    return jsonResponse({ exists: true, can_publish: publisher !== null }, 200, {
        'Cache-Control': 'no-store',
    });
}

interface CappedBody {
    bytes: Uint8Array;
    sha256: string;
}

async function readCappedBody(
    request: Request,
    maxBytes: number,
): Promise<CappedBody | 'too_large'> {
    const contentLength = request.headers.get('content-length');
    if (contentLength !== null) {
        const parsed = Number(contentLength);
        if (Number.isFinite(parsed) && parsed > maxBytes) {
            await request.body?.cancel();
            return 'too_large';
        }
    }
    if (request.body === null) {
        const bytes = new Uint8Array(0);
        return { bytes, sha256: await sha256Hex(bytes) };
    }
    const reader = request.body.getReader();
    const chunks: Uint8Array[] = [];
    let total = 0;
    while (true) {
        const { done, value } = await reader.read();
        if (done) {
            break;
        }
        if (value !== undefined) {
            total += value.byteLength;
            if (total > maxBytes) {
                await reader.cancel();
                return 'too_large';
            }
            chunks.push(value);
        }
    }
    const bytes = new Uint8Array(total);
    let offset = 0;
    for (const chunk of chunks) {
        bytes.set(chunk, offset);
        offset += chunk.byteLength;
    }
    return { bytes, sha256: await sha256Hex(bytes) };
}

function publishJson(body: unknown, status: number): Response {
    return jsonResponse(body, status, { 'Cache-Control': 'no-store' });
}

async function publishHandler(cx: Cx, c: Context<AppEnv>): Promise<Response> {
    const identity = cx.oidcIdentity;
    if (identity === null) {
        return errorResponse(401, 'unauthorized', 'Valid GitHub OIDC token required.');
    }
    const pkg = c.req.param('pkg') ?? '';
    const version = c.req.param('version') ?? '';
    if (!isValidPackageName(pkg)) {
        return errorResponse(400, 'invalid_package', 'Invalid package name.');
    }
    const parsedVersion = parseVersion(version);
    if (parsedVersion === null) {
        return errorResponse(400, 'invalid_version', 'Invalid version.');
    }
    const pkgRow = await cx.storage.package.getPackage(pkg);
    if (pkgRow === null) {
        return errorResponse(404, 'package_not_found', 'Package not found.');
    }
    const publisher = await cx.storage.publisher.findMatchingPublisher(pkg, identity);
    if (publisher === null) {
        return errorResponse(403, 'no_trusted_publisher', 'No matching trusted publisher.');
    }
    const contentType = (c.req.header('content-type') ?? '').split(';')[0].trim().toLowerCase();
    if (contentType !== 'application/zip') {
        return errorResponse(
            415,
            'unsupported_media_type',
            'Content-Type must be application/zip.',
        );
    }
    const capped = await readCappedBody(c.req.raw, cx.logics.budget.maxPackageBytes());
    if (capped === 'too_large') {
        return errorResponse(413, 'payload_too_large', 'Package exceeds the size limit.');
    }
    const digest = capped.sha256;
    const existing = await cx.storage.version.getVersion(pkg, version);
    if (existing !== null) {
        return existing.sha256 === digest
            ? publishJson({ status: 'unchanged' }, 200)
            : errorResponse(409, 'version_exists', 'Version already exists with different bytes.');
    }
    await cx.env.PKGS.put(`sha256/${digest}`, capped.bytes, {
        httpMetadata: { contentType: 'application/zip' },
    });
    const publishedAt = Math.floor(cx.logics.clock.now() / 1000);
    const row: VersionRow = {
        package: pkg,
        version,
        major: parsedVersion.major,
        minor: parsedVersion.minor,
        patch: parsedVersion.patch,
        sha256: digest,
        size: capped.bytes.byteLength,
        published_at: publishedAt,
        publisher_repository_id: identity.repositoryId,
        publisher_repository_owner_id: identity.repositoryOwnerId,
        publisher_workflow_path: publisher.workflow_path,
        publisher_run_id: identity.runId,
    };
    try {
        await cx.storage.publisher.insertVersionAndPinPublisher(row, publisher.id, identity);
    } catch (error) {
        const raced = await cx.storage.version.getVersion(pkg, version);
        if (raced === null) {
            throw error;
        }
        return raced.sha256 === digest
            ? publishJson({ status: 'unchanged' }, 200)
            : errorResponse(409, 'version_exists', 'Version already exists with different bytes.');
    }
    return publishJson(versionMetadata(row, cx.env.PUBLIC_ORIGIN), 201);
}

export function createOidcApi(oidcAuth: MiddlewareHandler<AppEnv>): Hono<AppEnv> {
    const oidcApi = new Hono<AppEnv>();
    const publishRateLimit = createRateLimit('publish');
    oidcApi.use('*', oidcAuth);
    oidcApi.get('/packages/:pkg/access', publishRateLimit, cxHandler(accessHandler));
    oidcApi.put('/packages/:pkg/versions/:version', publishRateLimit, cxHandler(publishHandler));
    return oidcApi;
}
