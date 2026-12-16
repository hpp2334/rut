import { type DrizzleD1Database, drizzle } from 'drizzle-orm/d1';
import { integer, primaryKey, sqliteTable, text } from 'drizzle-orm/sqlite-core';

export const users = sqliteTable('users', {
    github_id: text('github_id').primaryKey(),
    login: text('login').notNull(),
    avatar_url: text('avatar_url'),
    created_at: integer('created_at'),
});

export const sessions = sqliteTable('sessions', {
    token_sha256: text('token_sha256').primaryKey(),
    user_id: text('user_id').notNull(),
    csrf_token: text('csrf_token').notNull(),
    created_at: integer('created_at'),
    expires_at: integer('expires_at'),
});

export const oauthStates = sqliteTable('oauth_states', {
    state_sha256: text('state_sha256').primaryKey(),
    redirect_to: text('redirect_to').notNull(),
    expires_at: integer('expires_at'),
});

export const packages = sqliteTable('packages', {
    name: text('name').primaryKey(),
    owner_github_id: text('owner_github_id').notNull(),
    created_at: integer('created_at').notNull(),
});

export const trustedPublishers = sqliteTable('trusted_publishers', {
    id: text('id').primaryKey(),
    package: text('package').notNull(),
    repository: text('repository').notNull(),
    workflow_path: text('workflow_path').notNull(),
    environment: text('environment').notNull().default(''),
    repository_id: text('repository_id'),
    repository_owner_id: text('repository_owner_id'),
    created_at: integer('created_at').notNull(),
});

export const versions = sqliteTable(
    'versions',
    {
        package: text('package').notNull(),
        version: text('version').notNull(),
        major: integer('major').notNull(),
        minor: integer('minor').notNull(),
        patch: integer('patch').notNull(),
        sha256: text('sha256').notNull(),
        size: integer('size').notNull(),
        published_at: integer('published_at').notNull(),
        publisher_repository_id: text('publisher_repository_id').notNull(),
        publisher_repository_owner_id: text('publisher_repository_owner_id').notNull(),
        publisher_workflow_path: text('publisher_workflow_path').notNull(),
        publisher_run_id: text('publisher_run_id'),
    },
    (table) => [primaryKey({ columns: [table.package, table.version] })],
);

export const usage = sqliteTable(
    'usage',
    {
        action: text('action').notNull(),
        hour_bucket: integer('hour_bucket').notNull(),
        count: integer('count').notNull(),
    },
    (table) => [primaryKey({ columns: [table.action, table.hour_bucket] })],
);

export const schema = {
    users,
    sessions,
    oauthStates,
    packages,
    trustedPublishers,
    versions,
    usage,
};

export type RegistryDb = DrizzleD1Database<typeof schema>;

export function createDatabase(d1: D1Database): RegistryDb {
    return drizzle(d1, { schema });
}
