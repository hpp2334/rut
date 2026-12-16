import type { Env as RegistryEnv } from '../src/env';

declare global {
    namespace Cloudflare {
        interface Env extends RegistryEnv {
            TEST_MIGRATIONS: { name: string; queries: string[] }[];
        }
    }
}
