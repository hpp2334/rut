import { and, desc, eq } from 'drizzle-orm';
import { z } from 'zod';
import { formatVersion, type VersionRef } from '../logics/packages';
import { type RegistryDb, versions } from './db';

const versionRowSchema = z.object({
    package: z.string(),
    version: z.string(),
    major: z.number().int(),
    minor: z.number().int(),
    patch: z.number().int(),
    sha256: z.string(),
    size: z.number().int(),
    published_at: z.number().int(),
    publisher_repository_id: z.string(),
    publisher_repository_owner_id: z.string(),
    publisher_workflow_path: z.string(),
    publisher_run_id: z.string().nullable(),
});

export type VersionRow = z.infer<typeof versionRowSchema>;

const versionMetadataSchema = z.object({
    package: z.string(),
    version: z.string(),
    sha256: z.string(),
    size: z.number().int(),
    url: z.string(),
    published_at: z.string(),
});

export type VersionMetadata = z.infer<typeof versionMetadataSchema>;

export interface VersionsStorage {
    listVersions(pkg: string): Promise<VersionRow[]>;
    getVersion(pkg: string, version: string): Promise<VersionRow | null>;
    resolveVersion(pkg: string, ref: VersionRef): Promise<VersionRow | null>;
}

export function versionMetadata(row: VersionRow, publicOrigin: string): VersionMetadata {
    return versionMetadataSchema.parse({
        package: row.package,
        version: row.version,
        sha256: row.sha256,
        size: row.size,
        url: `${publicOrigin}/api/v1/packages/${row.package}/versions/${row.version}/pkg.zip`,
        published_at: new Date(row.published_at * 1000).toISOString(),
    });
}

export function createVersionsStorage(db: RegistryDb): VersionsStorage {
    async function getVersion(pkg: string, version: string): Promise<VersionRow | null> {
        const [row] = await db
            .select()
            .from(versions)
            .where(and(eq(versions.package, pkg), eq(versions.version, version)))
            .limit(1);
        return row === undefined ? null : versionRowSchema.parse(row);
    }

    return {
        async listVersions(pkg) {
            const rows = await db
                .select()
                .from(versions)
                .where(eq(versions.package, pkg))
                .orderBy(desc(versions.major), desc(versions.minor), desc(versions.patch));
            return rows.map((row) => versionRowSchema.parse(row));
        },

        getVersion,

        async resolveVersion(pkg, ref) {
            if (ref.kind === 'exact') {
                return getVersion(pkg, formatVersion(ref));
            }
            if (ref.kind === 'latest') {
                const [row] = await db
                    .select()
                    .from(versions)
                    .where(eq(versions.package, pkg))
                    .orderBy(desc(versions.major), desc(versions.minor), desc(versions.patch))
                    .limit(1);
                return row === undefined ? null : versionRowSchema.parse(row);
            }
            if (ref.kind === 'major') {
                const [row] = await db
                    .select()
                    .from(versions)
                    .where(and(eq(versions.package, pkg), eq(versions.major, ref.major)))
                    .orderBy(desc(versions.major), desc(versions.minor), desc(versions.patch))
                    .limit(1);
                return row === undefined ? null : versionRowSchema.parse(row);
            }
            const [row] = await db
                .select()
                .from(versions)
                .where(
                    and(
                        eq(versions.package, pkg),
                        eq(versions.major, ref.major),
                        eq(versions.minor, ref.minor),
                    ),
                )
                .orderBy(desc(versions.major), desc(versions.minor), desc(versions.patch))
                .limit(1);
            return row === undefined ? null : versionRowSchema.parse(row);
        },
    };
}
