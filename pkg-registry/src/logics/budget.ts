import { z } from 'zod';
import type { Env } from '../env';

export const DEFAULT_HOURLY_LIMIT = 1000;
export const DEFAULT_MAX_PACKAGE_BYTES = 10485760;

const IntegerConfigSchema = z.union([
    z.number().int().nonnegative().refine(Number.isSafeInteger),
    z
        .string()
        .trim()
        .regex(/^[0-9]+$/)
        .transform(Number)
        .refine(Number.isSafeInteger),
]);

function integerFromEnv(value: string | number | undefined, fallback: number): number {
    const parsed = IntegerConfigSchema.safeParse(value);
    return parsed.success ? parsed.data : fallback;
}

export function getHourlyLimit(env: Env): number {
    return integerFromEnv(env.HOURLY_LIMIT, DEFAULT_HOURLY_LIMIT);
}

export function getMaxPackageBytes(env: Env): number {
    return integerFromEnv(env.MAX_PACKAGE_BYTES, DEFAULT_MAX_PACKAGE_BYTES);
}

export function hourBucketFor(timestamp: number): number {
    return Math.floor(Math.floor(timestamp / 1000) / 3600);
}

export function retryAfterFor(timestamp: number, hourBucket: number): number {
    const nowSeconds = Math.floor(timestamp / 1000);
    return Math.max(0, (hourBucket + 1) * 3600 - nowSeconds);
}
