// The one contract between the worker (`src/`) and the web (`web/`).
// Types only — both sides import with `import type`, so nothing here exists at runtime.

export type SessionInfo =
    { user: null; csrfToken: null } | { user: { login: string }; csrfToken: string };

export interface PackageSummary {
    name: string;
    owner_github_id: string;
    created_at: number;
}

export interface PackageListResponse {
    packages: PackageSummary[];
}

export interface CreatePackageRequest {
    name: string;
}

export interface CreatePackageResponse {
    package: { name: string };
}

export interface VersionItem {
    package: string;
    version: string;
    sha256: string;
    size: number;
    url: string;
    published_at: string;
}

export interface PublisherItem {
    id: string;
    repository: string;
    workflow_path: string;
    environment: string;
    created_at: number;
}

export interface PackageDetails {
    package: { name: string; owner_login: string; created_at: number };
    versions: VersionItem[];
    publishers: PublisherItem[];
    viewer: { login: string | null; can_manage: boolean };
}

export interface CreatePublisherRequest {
    repository: string;
    workflow_path: string;
    environment: string;
}

export interface OkResponse {
    ok: true;
}

export interface ErrorBody {
    error: { code: string; message: string };
}

export type OAuthErrorCode =
    'oauth_unavailable' | 'invalid_state' | 'missing_code' | 'github_unavailable';
