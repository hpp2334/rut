import { eq } from 'drizzle-orm';
import { z } from 'zod';
import { type RegistryDb, sessions } from './db';

const sessionRowSchema = z.object({
    token_sha256: z.string(),
    user_id: z.string(),
    csrf_token: z.string(),
    created_at: z.number().int().nullable(),
    expires_at: z.number().int().nullable(),
});

const sessionSchema = sessionRowSchema.transform((row) => ({
    ...row,
    expires_at: row.expires_at ?? 0,
}));

export type SessionRow = z.infer<typeof sessionSchema>;

export interface SessionsStorage {
    createSession(session: SessionRow): Promise<void>;
    getSession(tokenSha256: string): Promise<SessionRow | null>;
    deleteSession(tokenSha256: string): Promise<void>;
}

export function createSessionsStorage(db: RegistryDb): SessionsStorage {
    return {
        async createSession(session) {
            await db.insert(sessions).values(session);
        },

        async getSession(tokenSha256) {
            const [row] = await db
                .select()
                .from(sessions)
                .where(eq(sessions.token_sha256, tokenSha256))
                .limit(1);
            return row === undefined ? null : sessionSchema.parse(row);
        },

        async deleteSession(tokenSha256) {
            await db.delete(sessions).where(eq(sessions.token_sha256, tokenSha256));
        },
    };
}
