import { z } from 'zod';
import type { CreatePackageRequest, CreatePublisherRequest } from '../../contract';

export const GITHUB_OIDC_ISSUER = 'https://token.actions.githubusercontent.com';

export const PACKAGE_NAME_RE = /^[a-z][a-z0-9_]{0,63}$/;
export const REPOSITORY_RE = /^[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+$/;
export const WORKFLOW_PATH_RE = /^\.github\/workflows\/[A-Za-z0-9._/-]+\.(?:yml|yaml)$/;

const MAX_VERSION_COMPONENT = 4294967295;
const COMPONENT_RE = /^(0|[1-9][0-9]{0,9})$/;
const GITHUB_ID_RE = /^(0|[1-9][0-9]*)$/;

export function hasControlCharacter(value: string): boolean {
    for (let index = 0; index < value.length; index += 1) {
        const code = value.charCodeAt(index);
        if (code < 0x20 || code === 0x7f) {
            return true;
        }
    }
    return false;
}

export interface Semver {
    major: number;
    minor: number;
    patch: number;
}

export type VersionRef =
    | ({ kind: 'exact' } & Semver)
    | { kind: 'major'; major: number }
    | { kind: 'minor'; major: number; minor: number }
    | { kind: 'latest' };

export const PackageNameSchema = z.string().regex(PACKAGE_NAME_RE, 'invalid package name');

export const PackageNameInputSchema = z.string().trim().pipe(PackageNameSchema);

export const RepositorySchema = z
    .string()
    .trim()
    .toLowerCase()
    .regex(REPOSITORY_RE, 'repository must be owner/repo');

export const WorkflowPathSchema = z
    .string()
    .trim()
    .regex(WORKFLOW_PATH_RE, 'workflow path must be under .github/workflows/');

export const EnvironmentSchema = z
    .string()
    .trim()
    .max(255, 'environment is too long')
    .refine((value) => !hasControlCharacter(value), 'environment contains control characters');

export const CsrfTokenSchema = z.string().min(1);

export const CreatePackageRequestSchema = z.object({
    name: PackageNameInputSchema,
}) satisfies z.ZodType<CreatePackageRequest>;

export const CreatePublisherRequestSchema = z.object({
    repository: RepositorySchema,
    workflow_path: WorkflowPathSchema,
    environment: EnvironmentSchema.default(''),
}) satisfies z.ZodType<CreatePublisherRequest>;

export const OAuthStateSchema = z.string().min(1);

export const OAuthCodeSchema = z.string().min(1);

const VersionComponentSchema = z
    .string()
    .regex(COMPONENT_RE)
    .transform(Number)
    .refine((value) => value <= MAX_VERSION_COMPONENT, 'version component is too large');

function addInvalidVersion(ctx: z.RefinementCtx): void {
    ctx.addIssue({
        code: 'custom',
        message: 'invalid version',
    });
}

export const VersionSchema = z.string().transform((value, ctx): Semver => {
    const parts = value.split('.');
    if (parts.length !== 3) {
        addInvalidVersion(ctx);
        return z.NEVER;
    }
    const major = VersionComponentSchema.safeParse(parts[0]);
    const minor = VersionComponentSchema.safeParse(parts[1]);
    const patch = VersionComponentSchema.safeParse(parts[2]);
    if (!major.success || !minor.success || !patch.success) {
        addInvalidVersion(ctx);
        return z.NEVER;
    }
    return { major: major.data, minor: minor.data, patch: patch.data };
});

export const VersionRefSchema = z.string().transform((value, ctx): VersionRef => {
    if (value === 'latest') {
        return { kind: 'latest' };
    }
    const parts = value.split('.');
    if (parts.length < 1 || parts.length > 3) {
        addInvalidVersion(ctx);
        return z.NEVER;
    }
    const numbers: number[] = [];
    for (const part of parts) {
        const parsed = VersionComponentSchema.safeParse(part);
        if (!parsed.success) {
            addInvalidVersion(ctx);
            return z.NEVER;
        }
        numbers.push(parsed.data);
    }
    if (numbers.length === 3) {
        return {
            kind: 'exact',
            major: numbers[0],
            minor: numbers[1],
            patch: numbers[2],
        };
    }
    if (numbers.length === 2) {
        return { kind: 'minor', major: numbers[0], minor: numbers[1] };
    }
    return { kind: 'major', major: numbers[0] };
});

const GithubIdNumberSchema = z.number().int().nonnegative().max(Number.MAX_SAFE_INTEGER);

const GithubIdStringSchema = z.string().regex(GITHUB_ID_RE);

export const GithubIdSchema = z
    .union([GithubIdNumberSchema, GithubIdStringSchema])
    .transform((value) => String(value));

export const GithubTokenResponseSchema = z.object({
    access_token: z.string().min(1),
});

export const GithubProfileSchema = z.object({
    id: GithubIdSchema,
    login: z.string().min(1),
    avatar_url: z.string().nullable().optional(),
});

const OidcIdSchema = z
    .union([GithubIdNumberSchema, GithubIdStringSchema])
    .transform((value) => String(value));

export function createOidcClaimsSchema(publicOrigin: string) {
    return z
        .object({
            iss: z.literal(GITHUB_OIDC_ISSUER),
            aud: z.union([z.literal(publicOrigin), z.tuple([z.literal(publicOrigin)])]),
            exp: z.number(),
            nbf: z.number().optional(),
            repository: z.string().regex(REPOSITORY_RE),
            repository_id: OidcIdSchema,
            repository_owner_id: OidcIdSchema,
            workflow_ref: z.string().min(1),
            run_id: OidcIdSchema,
            environment: z.string().optional(),
        })
        .transform((claims) => ({
            repository: claims.repository,
            repositoryId: claims.repository_id,
            repositoryOwnerId: claims.repository_owner_id,
            workflowRef: claims.workflow_ref,
            runId: claims.run_id,
            environment: claims.environment ?? '',
        }));
}
