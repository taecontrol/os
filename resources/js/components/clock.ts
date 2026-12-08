import { useMemo } from 'react';
import { useHydrated } from './hydration';

export interface Now {
    at: Date;
    zone: string;
}

const serverZone = 'UTC';
const dayMs = 86_400_000;

const styles = {
    clock: ['en-GB', { hour: '2-digit', minute: '2-digit', hour12: false }],
    monthDay: ['en-US', { month: 'short', day: 'numeric' }],
    monthDayYear: ['en-US', { month: 'short', day: 'numeric', year: 'numeric' }],
    longDate: ['en', { month: 'long', day: 'numeric', year: 'numeric' }],
    calendar: ['en-US', { year: 'numeric', month: 'numeric', day: 'numeric' }],
} satisfies Record<string, [string, Intl.DateTimeFormatOptions]>;

type Style = keyof typeof styles;

const formats = new Map<string, Intl.DateTimeFormat>();

function format(style: Style, zone: string) {
    const key = `${style}|${zone}`;
    let found = formats.get(key);
    if (!found) {
        const [locale, options] = styles[style];
        found = new Intl.DateTimeFormat(locale, { ...options, timeZone: zone });
        formats.set(key, found);
    }
    return found;
}

function localZone() {
    return Intl.DateTimeFormat().resolvedOptions().timeZone;
}

export function useNow(checkedAt: string | number): Now {
    const zone = useHydrated() ? localZone() : serverZone;
    return useMemo(() => ({ at: new Date(checkedAt), zone }), [checkedAt, zone]);
}

function calendarDay(date: Date, zone: string) {
    const parts = format('calendar', zone).formatToParts(date);
    const part = (type: Intl.DateTimeFormatPartTypes) => Number(parts.find((found) => found.type === type)?.value);
    const year = part('year');
    return { year, day: Date.UTC(year, part('month') - 1, part('day')) / dayMs };
}

export function daysBetween(from: Date, to: Date, zone: string) {
    return calendarDay(to, zone).day - calendarDay(from, zone).day;
}

export function clockTime(date: Date, zone: string) {
    return format('clock', zone).format(date);
}

export function fullDate(date: Date, zone: string) {
    return format('monthDayYear', zone).format(date);
}

export function longDate(date: Date, zone: string) {
    return format('longDate', zone).format(date);
}

export function shortDate(date: Date, now: Now) {
    const sameYear = calendarDay(date, now.zone).year === calendarDay(now.at, now.zone).year;
    return format(sameYear ? 'monthDay' : 'monthDayYear', now.zone).format(date);
}
