import type { Clock } from './logics/clock';
import type { OidcIdentity, OidcVerifier } from './logics/oidc';
import type { SessionRow, Storage, UserRow } from './storages';

export interface Env {
    DB: D1Database;
    PKGS: R2Bucket;
    PUBLIC_ORIGIN: string;
    MAX_PACKAGE_BYTES?: string | number;
    HOURLY_LIMIT?: string | number;
    GITHUB_CLIENT_ID?: string;
    GITHUB_CLIENT_SECRET?: string;
}

export interface Viewer {
    session: SessionRow;
    user: UserRow;
}

export interface Cx {
    env: Env;
    logics: {
        clock: Clock;
        oidc: OidcVerifier;
        budget: {
            hourlyLimit(): number;
            maxPackageBytes(): number;
        };
    };
    storage: Storage;
    viewer: Viewer | null;
    oidcIdentity: OidcIdentity | null;
}

export interface AppEnv {
    Bindings: Env;
    Variables: {
        cx: Cx;
    };
}
