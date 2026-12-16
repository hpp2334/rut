import {
    PACKAGE_NAME_RE,
    PackageNameSchema,
    REPOSITORY_RE,
    type Semver,
    type VersionRef,
    VersionRefSchema,
    VersionSchema,
    WORKFLOW_PATH_RE,
} from './schemas';

export type { Semver, VersionRef };
export { PACKAGE_NAME_RE, REPOSITORY_RE, WORKFLOW_PATH_RE };

export function isValidPackageName(name: string): boolean {
    return PackageNameSchema.safeParse(name).success;
}

export function isValidRepository(repository: string): boolean {
    return REPOSITORY_RE.test(repository);
}

export function isValidWorkflowPath(path: string): boolean {
    return WORKFLOW_PATH_RE.test(path);
}

export function parseVersion(value: string): Semver | null {
    const parsed = VersionSchema.safeParse(value);
    return parsed.success ? parsed.data : null;
}

export function formatVersion(version: Semver): string {
    return `${version.major}.${version.minor}.${version.patch}`;
}

export function parseVersionRef(value: string): VersionRef | null {
    const parsed = VersionRefSchema.safeParse(value);
    return parsed.success ? parsed.data : null;
}

export function isExactVersionRef(ref: VersionRef): boolean {
    return ref.kind === 'exact';
}
