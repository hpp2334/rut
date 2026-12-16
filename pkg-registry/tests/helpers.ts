import { env, SELF } from 'cloudflare:test';
import { count } from 'drizzle-orm';
import type { Env } from '../src/env';
import app, { setupApp } from '../src/index';
import type { Clock } from '../src/logics/clock';
import { parseVersion, type Semver } from '../src/logics/packages';
import { sha256Hex } from '../src/logics/security';
import {
    createDatabase,
    oauthStates,
    packages,
    sessions,
    trustedPublishers,
    usage,
    users,
    versions,
} from '../src/storages/db';
import {
    DEFAULT_WORKFLOW_PATH,
    githubClaims,
    installOidcFetchMock,
    type SignTokenOptions,
    signGithubToken,
} from './fixtures/oidc';

const encoder = new TextEncoder();

export function testDb() {
    return createDatabase(env.DB);
}

export const testTables = {
    usage,
    versions,
    trusted_publishers: trustedPublishers,
    packages,
    oauth_states: oauthStates,
    sessions,
    users,
} as const;

export type TestTableName = keyof typeof testTables;

export async function countRows(tableName: TestTableName): Promise<number> {
    const [row] = await testDb().select({ n: count() }).from(testTables[tableName]);
    return row?.n ?? 0;
}

export async function allRows(tableName: TestTableName): Promise<unknown[]> {
    return (await testDb().select().from(testTables[tableName])) as unknown[];
}

export async function clearTables(): Promise<void> {
    const db = testDb();
    await db.delete(usage);
    await db.delete(versions);
    await db.delete(trustedPublishers);
    await db.delete(packages);
    await db.delete(oauthStates);
    await db.delete(sessions);
    await db.delete(users);
}

export function bytesOf(text: string): Uint8Array {
    return encoder.encode(text);
}

export async function mintToken(
    claims: Record<string, unknown> = {},
    options: Omit<SignTokenOptions, 'audience'> & { audience?: string | string[] | null } = {},
): Promise<string> {
    installOidcFetchMock();
    return signGithubToken(githubClaims(claims), {
        audience: env.PUBLIC_ORIGIN,
        ...options,
    });
}

export async function request(path: string, init?: RequestInit): Promise<Response> {
    return SELF.fetch(new Request(new URL(path, env.PUBLIC_ORIGIN), init));
}

export interface TestEnvOverrides {
    PUBLIC_ORIGIN?: string;
    MAX_PACKAGE_BYTES?: string | number;
    HOURLY_LIMIT?: string | number;
    GITHUB_CLIENT_ID?: string;
    GITHUB_CLIENT_SECRET?: string;
}

export function makeEnv(overrides: TestEnvOverrides = {}): Env {
    return {
        DB: env.DB,
        PKGS: env.PKGS,
        PUBLIC_ORIGIN: env.PUBLIC_ORIGIN,
        MAX_PACKAGE_BYTES: env.MAX_PACKAGE_BYTES,
        HOURLY_LIMIT: env.HOURLY_LIMIT,
        GITHUB_CLIENT_ID: env.GITHUB_CLIENT_ID,
        GITHUB_CLIENT_SECRET: env.GITHUB_CLIENT_SECRET,
        ...overrides,
    };
}

export async function requestWithEnv(
    path: string,
    init: RequestInit | undefined,
    overrides: TestEnvOverrides,
    clock?: Clock,
): Promise<Response> {
    const targetEnv = makeEnv(overrides);
    const targetApp = clock === undefined ? app : setupApp({ clock });
    const response = await targetApp.fetch(
        new Request(new URL(path, targetEnv.PUBLIC_ORIGIN), init),
        targetEnv,
    );
    return response;
}

export async function seedUser(githubId = '100', login = 'owner'): Promise<void> {
    await testDb()
        .insert(users)
        .values({ github_id: githubId, login, avatar_url: null, created_at: 1700000000 })
        .onConflictDoNothing();
}

export async function seedPackage(name = 'flow', ownerGithubId = '100'): Promise<void> {
    await seedUser(ownerGithubId);
    await testDb().insert(packages).values({
        name,
        owner_github_id: ownerGithubId,
        created_at: 1700000000,
    });
}

export interface SeedPublisherOptions {
    id?: string;
    package?: string;
    repository?: string;
    workflowPath?: string;
    environment?: string;
    repositoryId?: string | null;
    repositoryOwnerId?: string | null;
}

export async function seedPublisher(options: SeedPublisherOptions = {}): Promise<string> {
    const id = options.id ?? crypto.randomUUID();
    await testDb()
        .insert(trustedPublishers)
        .values({
            id,
            package: options.package ?? 'flow',
            repository: options.repository ?? 'octo/repo',
            workflow_path: options.workflowPath ?? DEFAULT_WORKFLOW_PATH,
            environment: options.environment ?? '',
            repository_id: options.repositoryId ?? null,
            repository_owner_id: options.repositoryOwnerId ?? null,
            created_at: 1700000000,
        });
    return id;
}

export async function seedVersion(
    pkg: string,
    version: string,
    bytes: Uint8Array,
    publishedAt = 1700000000,
): Promise<{ sha256: string; size: number; semver: Semver }> {
    const semver = parseVersion(version);
    if (semver === null) {
        throw new Error(`invalid seed version ${version}`);
    }
    const sha256 = await sha256Hex(bytes);
    await env.PKGS.put(`sha256/${sha256}`, bytes);
    await testDb().insert(versions).values({
        package: pkg,
        version,
        major: semver.major,
        minor: semver.minor,
        patch: semver.patch,
        sha256,
        size: bytes.byteLength,
        published_at: publishedAt,
        publisher_repository_id: '12345',
        publisher_repository_owner_id: '67890',
        publisher_workflow_path: DEFAULT_WORKFLOW_PATH,
        publisher_run_id: '999',
    });
    return { sha256, size: bytes.byteLength, semver };
}

export async function putPackage(
    pkg: string,
    version: string,
    token: string,
    body: Uint8Array,
    headers: Record<string, string> = {},
    pathVersion = version,
): Promise<Response> {
    return request(`/api/v1/packages/${pkg}/versions/${pathVersion}`, {
        method: 'PUT',
        headers: {
            Authorization: `Bearer ${token}`,
            'Content-Type': 'application/zip',
            ...headers,
        },
        body,
    });
}

export async function accessRequest(pkg: string, token: string): Promise<Response> {
    return request(`/api/v1/packages/${pkg}/access`, {
        headers: { Authorization: `Bearer ${token}` },
    });
}
