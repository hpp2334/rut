import { applyD1Migrations, env } from 'cloudflare:test';
import { beforeAll, beforeEach } from 'vitest';
import { installGithubOAuthFetchMock, resetGithubOAuthFetchMock } from './fixtures/github-oauth';
import { installOidcFetchMock } from './fixtures/oidc';
import { clearTables } from './helpers';

installOidcFetchMock();
installGithubOAuthFetchMock();

async function clearBucket(): Promise<void> {
    let cursor: string | undefined;
    while (true) {
        const listed = await env.PKGS.list(cursor === undefined ? undefined : { cursor });
        if (listed.objects.length > 0) {
            await env.PKGS.delete(listed.objects.map((object) => object.key));
        }
        if (!listed.truncated) {
            return;
        }
        cursor = listed.cursor;
    }
}

beforeAll(async () => {
    await applyD1Migrations(env.DB, env.TEST_MIGRATIONS);
});

beforeEach(async () => {
    resetGithubOAuthFetchMock();
    await clearTables();
    await clearBucket();
});
