import { and, asc, eq, isNull } from 'drizzle-orm';
import { z } from 'zod';
import { type RegistryDb, trustedPublishers, versions } from './db';
import type { VersionRow } from './versions';

const trustedPublisherSchema = z.object({
    id: z.string(),
    package: z.string(),
    repository: z.string(),
    workflow_path: z.string(),
    environment: z.string(),
    repository_id: z.string().nullable(),
    repository_owner_id: z.string().nullable(),
    created_at: z.number().int(),
});

export type TrustedPublisherRow = z.infer<typeof trustedPublisherSchema>;

export interface PublisherIdentity {
    repository: string;
    repositoryId: string;
    repositoryOwnerId: string;
    workflowRef: string;
    environment: string;
}

export interface NewTrustedPublisher {
    id: string;
    package: string;
    repository: string;
    workflow_path: string;
    environment: string;
    created_at: number;
}

export interface PublishersStorage {
    createTrustedPublisher(publisher: NewTrustedPublisher): Promise<boolean>;
    deleteTrustedPublisher(pkg: string, id: string): Promise<boolean>;
    getTrustedPublishers(pkg: string): Promise<TrustedPublisherRow[]>;
    findMatchingPublisher(
        pkg: string,
        identity: PublisherIdentity,
    ): Promise<TrustedPublisherRow | null>;
    insertVersionAndPinPublisher(
        row: VersionRow,
        publisherId: string,
        identity: PublisherIdentity,
    ): Promise<void>;
}

function isUniqueViolation(error: unknown): boolean {
    let current: unknown = error;
    for (let depth = 0; depth < 5 && current !== undefined && current !== null; depth += 1) {
        if (
            current instanceof Error &&
            /unique constraint failed|SQLITE_CONSTRAINT_UNIQUE/i.test(current.message)
        ) {
            return true;
        }
        if (typeof current === 'object' && 'cause' in current) {
            current = (current as { cause?: unknown }).cause;
        } else {
            break;
        }
    }
    return false;
}

function workflowRefMatches(
    tokenRepository: string,
    workflowRef: string,
    workflowPath: string,
): boolean {
    const prefix = `${tokenRepository}/`;
    if (workflowRef.length <= prefix.length) {
        return false;
    }
    if (workflowRef.slice(0, prefix.length).toLowerCase() !== prefix.toLowerCase()) {
        return false;
    }
    const rest = workflowRef.slice(prefix.length);
    const at = rest.indexOf('@');
    if (at <= 0 || at === rest.length - 1) {
        return false;
    }
    return rest.slice(0, at) === workflowPath;
}

function publisherMatches(publisher: TrustedPublisherRow, identity: PublisherIdentity): boolean {
    if (!workflowRefMatches(identity.repository, identity.workflowRef, publisher.workflow_path)) {
        return false;
    }
    if (publisher.environment !== '') {
        if (publisher.environment !== identity.environment) {
            return false;
        }
    }
    if (publisher.repository_id !== null && publisher.repository_owner_id !== null) {
        return (
            publisher.repository_id === identity.repositoryId &&
            publisher.repository_owner_id === identity.repositoryOwnerId
        );
    }
    if (publisher.repository_id === null && publisher.repository_owner_id === null) {
        return publisher.repository.toLowerCase() === identity.repository.toLowerCase();
    }
    return false;
}

export function createPublishersStorage(db: RegistryDb): PublishersStorage {
    async function getTrustedPublishers(pkg: string): Promise<TrustedPublisherRow[]> {
        const rows = await db
            .select()
            .from(trustedPublishers)
            .where(eq(trustedPublishers.package, pkg))
            .orderBy(asc(trustedPublishers.created_at), asc(trustedPublishers.id));
        return rows.map((row) => trustedPublisherSchema.parse(row));
    }

    return {
        async createTrustedPublisher(publisher) {
            try {
                await db.insert(trustedPublishers).values({
                    id: publisher.id,
                    package: publisher.package,
                    repository: publisher.repository,
                    workflow_path: publisher.workflow_path,
                    environment: publisher.environment,
                    repository_id: null,
                    repository_owner_id: null,
                    created_at: publisher.created_at,
                });
                return true;
            } catch (error) {
                if (isUniqueViolation(error)) {
                    return false;
                }
                throw error;
            }
        },

        async deleteTrustedPublisher(pkg, id) {
            const rows = await db
                .delete(trustedPublishers)
                .where(and(eq(trustedPublishers.id, id), eq(trustedPublishers.package, pkg)))
                .returning({ id: trustedPublishers.id });
            return z.array(z.object({ id: z.string() })).parse(rows).length > 0;
        },

        getTrustedPublishers,

        async findMatchingPublisher(pkg, identity) {
            const publishers = await getTrustedPublishers(pkg);
            const matches = publishers.filter((publisher) => publisherMatches(publisher, identity));
            if (matches.length === 0) {
                return null;
            }
            if (identity.environment !== '') {
                const exact = matches.find(
                    (publisher) => publisher.environment === identity.environment,
                );
                if (exact) {
                    return exact;
                }
            }
            return matches[0];
        },

        async insertVersionAndPinPublisher(row, publisherId, identity) {
            const insert = db.insert(versions).values(row);
            const pin = db
                .update(trustedPublishers)
                .set({
                    repository_id: identity.repositoryId,
                    repository_owner_id: identity.repositoryOwnerId,
                })
                .where(
                    and(
                        eq(trustedPublishers.id, publisherId),
                        isNull(trustedPublishers.repository_id),
                        isNull(trustedPublishers.repository_owner_id),
                    ),
                );
            await db.batch([insert, pin]);
        },
    };
}
