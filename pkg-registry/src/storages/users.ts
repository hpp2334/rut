import { eq } from 'drizzle-orm';
import { z } from 'zod';
import { type RegistryDb, users } from './db';

const userSchema = z.object({
    github_id: z.string(),
    login: z.string(),
    avatar_url: z.string().nullable(),
    created_at: z.number().int().nullable(),
});

export type UserRow = z.infer<typeof userSchema>;

export interface UsersStorage {
    upsertUser(
        user: { githubId: string; login: string; avatarUrl: string | null },
        nowSeconds: number,
    ): Promise<UserRow>;
    getUser(githubId: string): Promise<UserRow | null>;
}

export function createUsersStorage(db: RegistryDb): UsersStorage {
    return {
        async upsertUser(user, nowSeconds) {
            await db
                .insert(users)
                .values({
                    github_id: user.githubId,
                    login: user.login,
                    avatar_url: user.avatarUrl,
                    created_at: nowSeconds,
                })
                .onConflictDoUpdate({
                    target: users.github_id,
                    set: {
                        login: user.login,
                        avatar_url: user.avatarUrl,
                    },
                });
            return userSchema.parse({
                github_id: user.githubId,
                login: user.login,
                avatar_url: user.avatarUrl,
                created_at: nowSeconds,
            });
        },

        async getUser(githubId) {
            const [row] = await db
                .select()
                .from(users)
                .where(eq(users.github_id, githubId))
                .limit(1);
            return row === undefined ? null : userSchema.parse(row);
        },
    };
}
