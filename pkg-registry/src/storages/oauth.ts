import { eq } from 'drizzle-orm';
import { z } from 'zod';
import { oauthStates, type RegistryDb } from './db';

const oauthStateSchema = z.object({
    redirect_to: z.string(),
    expires_at: z.number().int().nullable(),
});

export type OAuthStateRow = z.infer<typeof oauthStateSchema>;

export interface OAuthStorage {
    createOAuthState(stateSha256: string, redirectTo: string, expiresAt: number): Promise<void>;
    consumeOAuthState(stateSha256: string): Promise<OAuthStateRow | null>;
}

export function createOAuthStorage(db: RegistryDb): OAuthStorage {
    return {
        async createOAuthState(stateSha256, redirectTo, expiresAt) {
            await db.insert(oauthStates).values({
                state_sha256: stateSha256,
                redirect_to: redirectTo,
                expires_at: expiresAt,
            });
        },

        async consumeOAuthState(stateSha256) {
            const [row] = await db
                .delete(oauthStates)
                .where(eq(oauthStates.state_sha256, stateSha256))
                .returning({
                    redirect_to: oauthStates.redirect_to,
                    expires_at: oauthStates.expires_at,
                });
            return row === undefined ? null : oauthStateSchema.parse(row);
        },
    };
}
