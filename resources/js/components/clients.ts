export type ClientKey = 'claude-ai' | 'claude-code' | 'codex' | 'cursor';

export interface ClientLook {
    monogram: string;
    tint: string;
}

export const clients: Record<ClientKey, ClientLook> = {
    'claude-ai': {
        monogram: 'Cl',
        tint: 'bg-[oklch(0.93_0.04_50)] text-[oklch(0.45_0.12_45)] dark:bg-[oklch(0.32_0.05_50)] dark:text-[oklch(0.85_0.08_50)]',
    },
    'claude-code': {
        monogram: 'CC',
        tint: 'bg-[oklch(0.93_0.03_280)] text-[oklch(0.42_0.1_280)] dark:bg-[oklch(0.32_0.05_280)] dark:text-[oklch(0.85_0.06_280)]',
    },
    codex: {
        monogram: 'Cx',
        tint: 'bg-[oklch(0.93_0.03_160)] text-[oklch(0.4_0.08_160)] dark:bg-[oklch(0.3_0.04_160)] dark:text-[oklch(0.85_0.06_160)]',
    },
    cursor: {
        monogram: 'Cu',
        tint: 'bg-[oklch(0.93_0.03_235)] text-[oklch(0.42_0.1_235)] dark:bg-[oklch(0.32_0.05_235)] dark:text-[oklch(0.85_0.06_235)]',
    },
};

export function codePoints(text: string) {
    return Array.from(text).length;
}

export function sameName(a: string, b: string) {
    return a.trim().toLowerCase() === b.trim().toLowerCase();
}
