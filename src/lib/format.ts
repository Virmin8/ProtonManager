// Sizes, dates and durations, written the same way on every screen.

/** A size: "3.2 GB", "840 MB". */
export function bytes(n: number): string {
  return n >= 1 << 30 ? `${(n / (1 << 30)).toFixed(1)} GB` : `${Math.max(1, Math.round(n / (1 << 20)))} MB`;
}

/** Unix seconds or an ISO time as a date: "23 Dec 2026" ("" when missing or unreadable). */
export function date(t: number | string | null | undefined): string {
  if (!t) return "";
  const d = new Date(typeof t === "number" ? t * 1000 : t);
  return isNaN(d.getTime()) ? "" : d.toLocaleDateString(undefined, { day: "numeric", month: "short", year: "numeric" });
}

/** Unix seconds as a date and time: "23 Dec 2026, 17:40". */
export function dateTime(t: number): string {
  return new Date(t * 1000).toLocaleString(undefined, { dateStyle: "medium", timeStyle: "short" });
}

/** Time played: "45 min", "2 h", "12 h 5 min" ("" for none). */
export function playtime(secs: number): string {
  if (!secs) return "";
  const mins = Math.max(1, Math.round(secs / 60));
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return !h ? `${m} min` : m ? `${h} h ${m} min` : `${h} h`;
}

/** How long ago: "just now", "25 min ago", "3 h ago", "yesterday", "4 days ago", then the date. */
export function ago(t: number): string {
  const s = Math.max(0, Date.now() / 1000 - t);
  if (s < 90) return "just now";
  if (s < 90 * 60) return `${Math.round(s / 60)} min ago`;
  if (s < 24 * 3600) return `${Math.round(s / 3600)} h ago`;
  const days = Math.round(s / 86400);
  if (days <= 1) return "yesterday";
  return days < 30 ? `${days} days ago` : date(t);
}
