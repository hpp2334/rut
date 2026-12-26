import type { ErrorBody } from '../../contract';

export const CORS_ALLOW_ORIGIN = '*';
export const CORS_ALLOW_METHODS = 'GET, HEAD, OPTIONS';
export const CORS_EXPOSE_HEADERS = 'Content-Length, Content-Type, Content-Disposition, ETag';

export const SESSION_COOKIE_NAME = 'rut_session';
export const OAUTH_STATE_COOKIE_NAME = 'rut_oauth_state';
export const SESSION_TTL_SECONDS = 7 * 24 * 60 * 60;
export const OAUTH_STATE_TTL_SECONDS = 10 * 60;

const SECURITY_HEADERS: Record<string, string> = {
    'Content-Security-Policy':
        "default-src 'none'; base-uri 'none'; form-action 'self'; frame-ancestors 'none'",
    'X-Content-Type-Options': 'nosniff',
    'X-Frame-Options': 'DENY',
    'Referrer-Policy': 'no-referrer',
    'Permissions-Policy': 'camera=(), microphone=(), geolocation=()',
    'Strict-Transport-Security': 'max-age=31536000; includeSubDomains',
};

export function corsHeaders(): Headers {
    const headers = new Headers();
    headers.set('Access-Control-Allow-Origin', CORS_ALLOW_ORIGIN);
    headers.set('Access-Control-Allow-Methods', CORS_ALLOW_METHODS);
    headers.set('Access-Control-Expose-Headers', CORS_EXPOSE_HEADERS);
    return headers;
}

export function applyCors(response: Response): Response {
    response.headers.set('Access-Control-Allow-Origin', CORS_ALLOW_ORIGIN);
    response.headers.set('Access-Control-Allow-Methods', CORS_ALLOW_METHODS);
    response.headers.set('Access-Control-Expose-Headers', CORS_EXPOSE_HEADERS);
    return response;
}

export function applySecurityHeaders(response: Response): Response {
    for (const [name, value] of Object.entries(SECURITY_HEADERS)) {
        response.headers.set(name, value);
    }
    return response;
}

export function jsonResponse(
    body: unknown,
    status = 200,
    headers: Record<string, string> = {},
): Response {
    const result = new Headers(headers);
    if (!result.has('Content-Type')) {
        result.set('Content-Type', 'application/json; charset=UTF-8');
    }
    return new Response(JSON.stringify(body), { status, headers: result });
}

export function errorResponse(
    status: number,
    code: string,
    message: string,
    headers: Record<string, string> = {},
): Response {
    return jsonResponse({ error: { code, message } } satisfies ErrorBody, status, {
        'Cache-Control': 'no-store',
        ...headers,
    });
}

export function redirectResponse(location: string, status = 303): Response {
    return new Response(null, {
        status,
        headers: {
            Location: location,
            'Cache-Control': 'no-store',
        },
    });
}

export async function sha256Hex(bytes: Uint8Array): Promise<string> {
    const digest = await crypto.subtle.digest('SHA-256', bytes);
    let out = '';
    for (const byte of new Uint8Array(digest)) {
        out += byte.toString(16).padStart(2, '0');
    }
    return out;
}

export async function sha256Text(text: string): Promise<string> {
    return sha256Hex(new TextEncoder().encode(text));
}

export function randomToken(byteLength = 32): string {
    const bytes = new Uint8Array(byteLength);
    crypto.getRandomValues(bytes);
    let binary = '';
    for (const byte of bytes) {
        binary += String.fromCharCode(byte);
    }
    return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

export function timingSafeEqualString(left: string, right: string): boolean {
    if (left.length !== right.length) {
        return false;
    }
    let diff = 0;
    for (let index = 0; index < left.length; index += 1) {
        diff |= left.charCodeAt(index) ^ right.charCodeAt(index);
    }
    return diff === 0;
}

export interface CookieOptions {
    maxAge?: number;
    path?: string;
    httpOnly?: boolean;
    secure?: boolean;
    sameSite?: 'Lax' | 'Strict' | 'None';
}

export function serializeCookie(name: string, value: string, options: CookieOptions = {}): string {
    const parts = [`${name}=${encodeURIComponent(value)}`];
    parts.push(`Path=${options.path ?? '/'}`);
    if (options.maxAge !== undefined) {
        parts.push(`Max-Age=${Math.max(0, Math.floor(options.maxAge))}`);
    }
    if (options.httpOnly ?? true) {
        parts.push('HttpOnly');
    }
    if (options.secure ?? true) {
        parts.push('Secure');
    }
    parts.push(`SameSite=${options.sameSite ?? 'Lax'}`);
    return parts.join('; ');
}

export function clearCookie(name: string): string {
    return serializeCookie(name, '', { maxAge: 0 });
}

export function parseCookies(header: string | null): Map<string, string> {
    const cookies = new Map<string, string>();
    if (header === null) {
        return cookies;
    }
    for (const part of header.split(';')) {
        const trimmed = part.trim();
        if (trimmed.length === 0) {
            continue;
        }
        const equals = trimmed.indexOf('=');
        if (equals <= 0) {
            continue;
        }
        const name = trimmed.slice(0, equals).trim();
        const rawValue = trimmed.slice(equals + 1).trim();
        try {
            cookies.set(name, decodeURIComponent(rawValue));
        } catch {
            cookies.set(name, rawValue);
        }
    }
    return cookies;
}
