import type { Connection } from "./queries.ts";

const minute = 60_000;
const hour = 60 * minute;
const day = 24 * hour;

const clock = new Intl.DateTimeFormat("en-GB", { hour: "2-digit", minute: "2-digit" });
const shortDay = new Intl.DateTimeFormat("en-GB", { day: "numeric", month: "short" });
const weekDay = new Intl.DateTimeFormat("en-GB", {
  weekday: "short",
  day: "numeric",
  month: "short",
});
const fullDay = new Intl.DateTimeFormat("en-GB", {
  day: "numeric",
  month: "short",
  year: "numeric",
});
const exactFormat = new Intl.DateTimeFormat("en-GB", {
  day: "numeric",
  month: "short",
  year: "numeric",
  hour: "2-digit",
  minute: "2-digit",
  second: "2-digit",
});

const sameDay = (a: number, b: number) => new Date(a).toDateString() === new Date(b).toDateString();

export const isToday = (ms: number) => sameDay(ms, Date.now());

export const relative = (ms: number) => {
  const now = Date.now();
  const gap = now - ms;
  if (gap < minute) return "just now";
  if (gap < hour) return `${Math.floor(gap / minute)} min ago`;
  if (sameDay(ms, now)) return `${Math.floor(gap / hour)} h ago`;
  if (sameDay(ms, now - day)) return `Yesterday ${clock.format(ms)}`;
  return shortDay.format(ms);
};

export const dayLabel = (ms: number) => {
  const now = Date.now();
  if (sameDay(ms, now)) return "Today";
  if (sameDay(ms, now - day)) return "Yesterday";
  return weekDay.format(ms);
};

export const exact = (ms: number) => exactFormat.format(ms);
export const calendarDay = (ms: number) => fullDay.format(ms);
export const timeOfDay = (ms: number) => clock.format(ms);

const statusPart = (connection: Connection) => {
  switch (connection.status) {
    case "active":
      return "Active";
    case "expired":
      return `Expired ${calendarDay(connection.expiresAt)}`;
    case "revoked":
      return "Revoked";
  }
};

export const statusLine = (connection: Connection) => {
  const use =
    connection.lastUsedAt === null
      ? "never used"
      : `used ${relative(connection.lastUsedAt).replace("Yesterday", "yesterday")}`;
  return `${statusPart(connection)} · ${use}`;
};

const reasonWords: Record<string, string> = {
  not_granted: "Not allowed",
  denied_by_grant: "Denied by its permission",
  approval_unavailable: "Approval unavailable",
  connection_revoked: "Connection revoked",
  connection_expired: "Connection expired",
  NoDevice: "No device has notifications on",
  PushNotConfirmed: "Push acceptance unconfirmed",
};

const reasonSentences: Record<string, string> = {
  not_granted: "This connection does not have that permission.",
  denied_by_grant: "The connection's permission denies it.",
  approval_unavailable: "It needed your approval and OS could not ask for it.",
  connection_revoked: "The connection is revoked. OS refused it before reading the request.",
  connection_expired: "The connection has expired. OS refused it before reading the request.",
  NoDevice: "No device has notifications on, so nothing was delivered.",
  PushNotConfirmed: "OS could not confirm that the push service accepted the notification.",
  InvalidInput: "The agent sent a request OS could not accept.",
  defect: "Something broke inside OS.",
};

export const reasonShort = (reason: string | null) =>
  reason === null ? null : (reasonWords[reason] ?? reason);

export const reasonSentence = (reason: string | null) =>
  reason === null ? null : (reasonSentences[reason] ?? null);

export const outcomeLabel = {
  succeeded: "Succeeded",
  denied: "Denied",
  failed: "Failed",
  unfinished: "Unfinished",
} as const;

export type Outcome = keyof typeof outcomeLabel;

const graphemes = new Intl.Segmenter(undefined, { granularity: "grapheme" });

export const countGraphemes = (text: string) => Array.from(graphemes.segment(text)).length;
