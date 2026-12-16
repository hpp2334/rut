import { lt, sql } from 'drizzle-orm';
import { z } from 'zod';
import { hourBucketFor, retryAfterFor } from '../logics/budget';
import type { Clock } from '../logics/clock';
import { type RegistryDb, usage } from './db';

export type BudgetAction = 'download' | 'publish' | 'manage';

export interface BudgetAdmission {
    allowed: boolean;
    hourBucket: number;
    retryAfter: number;
}

export interface BudgetStorage {
    admitBudget(action: BudgetAction, limit: number, clock: Clock): Promise<BudgetAdmission>;
}

export function createBudgetStorage(db: RegistryDb): BudgetStorage {
    return {
        async admitBudget(action, limit, clock) {
            const timestamp = clock.now();
            const hourBucket = hourBucketFor(timestamp);
            const retryAfter = retryAfterFor(timestamp, hourBucket);
            if (limit <= 0) {
                return { allowed: false, hourBucket, retryAfter };
            }

            const rows = z.array(z.object({ count: z.number().int() })).parse(
                await db
                    .insert(usage)
                    .values({ action, hour_bucket: hourBucket, count: 1 })
                    .onConflictDoUpdate({
                        target: [usage.action, usage.hour_bucket],
                        set: { count: sql`${usage.count} + 1` },
                        setWhere: lt(usage.count, limit),
                    })
                    .returning({ count: usage.count }),
            );

            return { allowed: rows.length > 0, hourBucket, retryAfter };
        },
    };
}
