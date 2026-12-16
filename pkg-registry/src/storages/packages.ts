import { asc, eq } from 'drizzle-orm';
import { z } from 'zod';
import { packages, type RegistryDb } from './db';

const packageSchema = z.object({
    name: z.string(),
    owner_github_id: z.string(),
    created_at: z.number().int(),
});

export type PackageRow = z.infer<typeof packageSchema>;

export interface PackagesStorage {
    getPackage(name: string): Promise<PackageRow | null>;
    createPackage(name: string, ownerGithubId: string, createdAt: number): Promise<boolean>;
    listPackagesByOwner(ownerGithubId: string): Promise<PackageRow[]>;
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

export function createPackagesStorage(db: RegistryDb): PackagesStorage {
    return {
        async getPackage(name) {
            const [row] = await db.select().from(packages).where(eq(packages.name, name)).limit(1);
            return row === undefined ? null : packageSchema.parse(row);
        },

        async createPackage(name, ownerGithubId, createdAt) {
            try {
                await db.insert(packages).values({
                    name,
                    owner_github_id: ownerGithubId,
                    created_at: createdAt,
                });
                return true;
            } catch (error) {
                if (isUniqueViolation(error)) {
                    return false;
                }
                throw error;
            }
        },

        async listPackagesByOwner(ownerGithubId) {
            const rows = await db
                .select()
                .from(packages)
                .where(eq(packages.owner_github_id, ownerGithubId))
                .orderBy(asc(packages.name));
            return rows.map((row) => packageSchema.parse(row));
        },
    };
}
