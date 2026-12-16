import type { MiddlewareHandler } from 'hono';
import { cxMiddleware } from '../cx';
import type { AppEnv } from '../env';
import { applyCors, errorResponse } from '../logics/security';
import type { BudgetAction } from '../storages';

export interface RateLimitOptions {
    action: BudgetAction;
    cors?: boolean;
}

export function createRateLimit(
    actionOrOptions: BudgetAction | RateLimitOptions,
): MiddlewareHandler<AppEnv> {
    const options: RateLimitOptions =
        typeof actionOrOptions === 'string' ? { action: actionOrOptions } : actionOrOptions;
    const cors = options.cors ?? false;

    return cxMiddleware(async (cx, _c, next) => {
        const admission = await cx.storage.budget.admitBudget(
            options.action,
            cx.logics.budget.hourlyLimit(),
            cx.logics.clock,
        );
        if (!admission.allowed) {
            const response = errorResponse(
                429,
                'rate_limited',
                `Hourly ${options.action} limit exceeded.`,
                { 'Retry-After': String(admission.retryAfter) },
            );
            return cors ? applyCors(response) : response;
        }
        await next();
    });
}
