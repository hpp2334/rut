import { describe, expect, it } from 'vitest';
import { formatBytes, formatDate } from '../src/lib/format';

describe('formatBytes', () => {
    it('formats bytes, KiB and MiB', () => {
        expect(formatBytes(512)).toBe('512 B');
        expect(formatBytes(1023)).toBe('1023 B');
        expect(formatBytes(1024)).toBe('1.0 KiB');
        expect(formatBytes(2048)).toBe('2.0 KiB');
        expect(formatBytes(1024 * 1024)).toBe('1.0 MiB');
        expect(formatBytes(3 * 1024 * 1024)).toBe('3.0 MiB');
    });
});

describe('formatDate', () => {
    it('formats an ISO date as a short date', () => {
        expect(formatDate('2024-01-15T00:00:00Z')).toBe(
            new Date('2024-01-15T00:00:00Z').toLocaleDateString(undefined, {
                year: 'numeric',
                month: 'short',
                day: 'numeric',
            }),
        );
    });

    it('returns the input when it is not a date', () => {
        expect(formatDate('not-a-date')).toBe('not-a-date');
    });
});
