import type {
    CreatePackageRequest,
    CreatePackageResponse,
    CreatePublisherRequest,
    OkResponse,
    PackageDetails,
    PackageListResponse,
    SessionInfo,
} from '../../../contract';
import { ENDPOINTS, type Endpoint, href } from './endpoints';

export class ApiError extends Error {
    constructor(
        readonly status: number,
        readonly code: string | null,
        message: string,
    ) {
        super(message);
        this.name = 'ApiError';
    }
}

export interface RequestOptions {
    params?: Record<string, string>;
    body?: unknown;
    csrfToken?: string | null;
}

interface ErrorBodyShape {
    error?: { code?: string; message?: string };
}

export async function request<T>(endpoint: Endpoint, options: RequestOptions = {}): Promise<T> {
    const headers = new Headers();
    if (options.body !== undefined) {
        headers.set('Content-Type', 'application/json');
    }
    if (options.csrfToken != null) {
        headers.set('X-CSRF-Token', options.csrfToken);
    }
    const response = await fetch(href(endpoint, options.params), {
        method: endpoint.method,
        headers,
        body: options.body === undefined ? undefined : JSON.stringify(options.body),
    });
    if (response.status === 204) {
        return undefined as T;
    }
    const text = await response.text();
    let body: unknown = null;
    if (text.length > 0) {
        try {
            body = JSON.parse(text);
        } catch {
            body = null;
        }
    }
    if (!response.ok) {
        const errorBody = body as ErrorBodyShape | null;
        throw new ApiError(
            response.status,
            errorBody?.error?.code ?? null,
            errorBody?.error?.message ?? `Request failed (${response.status})`,
        );
    }
    return body as T;
}

export const api = {
    session: (): Promise<SessionInfo> => request<SessionInfo>(ENDPOINTS.session),
    logout: (csrfToken: string): Promise<void> => request<void>(ENDPOINTS.logout, { csrfToken }),
    listPackages: (): Promise<PackageListResponse> =>
        request<PackageListResponse>(ENDPOINTS.listPackages),
    createPackage: (
        body: CreatePackageRequest,
        csrfToken: string,
    ): Promise<CreatePackageResponse> =>
        request<CreatePackageResponse>(ENDPOINTS.createPackage, { body, csrfToken }),
    packageDetails: (name: string): Promise<PackageDetails> =>
        request<PackageDetails>(ENDPOINTS.packageDetails, { params: { pkg: name } }),
    addPublisher: (
        name: string,
        body: CreatePublisherRequest,
        csrfToken: string,
    ): Promise<OkResponse> =>
        request<OkResponse>(ENDPOINTS.addPublisher, { params: { pkg: name }, body, csrfToken }),
    removePublisher: (name: string, id: string, csrfToken: string): Promise<void> =>
        request<void>(ENDPOINTS.removePublisher, { params: { pkg: name, id }, csrfToken }),
};

export function signInHref(redirectTo?: string): string {
    return href(ENDPOINTS.signIn, {}, redirectTo === undefined ? {} : { redirect_to: redirectTo });
}
