import type { D1Database } from '@cloudflare/workers-types';
import { type BudgetStorage, createBudgetStorage } from './budget';
import { createDatabase } from './db';
import { createOAuthStorage, type OAuthStorage } from './oauth';
import { createPackagesStorage, type PackagesStorage } from './packages';
import { createPublishersStorage, type PublishersStorage } from './publishers';
import { createSessionsStorage, type SessionsStorage } from './sessions';
import { createUsersStorage, type UsersStorage } from './users';
import { createVersionsStorage, type VersionsStorage, versionMetadata } from './versions';

export type { Semver, VersionRef } from '../logics/packages';
export {
    formatVersion,
    isExactVersionRef,
    isValidPackageName,
    isValidRepository,
    isValidWorkflowPath,
    parseVersion,
    parseVersionRef,
} from '../logics/packages';
export type { BudgetAction, BudgetAdmission } from './budget';
export type { PackageRow, PackagesStorage } from './packages';
export type { PublisherIdentity, TrustedPublisherRow } from './publishers';
export type { SessionRow } from './sessions';
export type { UserRow } from './users';
export type { VersionMetadata, VersionRow } from './versions';
export { versionMetadata };

export interface Storage {
    package: PackagesStorage;
    version: VersionsStorage;
    publisher: PublishersStorage;
    user: UsersStorage;
    session: SessionsStorage;
    oauth: OAuthStorage;
    budget: BudgetStorage;
}

export function createStorage(d1: D1Database): Storage {
    const db = createDatabase(d1);
    return {
        package: createPackagesStorage(db),
        version: createVersionsStorage(db),
        publisher: createPublishersStorage(db),
        user: createUsersStorage(db),
        session: createSessionsStorage(db),
        oauth: createOAuthStorage(db),
        budget: createBudgetStorage(db),
    };
}
