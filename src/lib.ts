import { invoke } from "@tauri-apps/api/core";

export const TOOLS = ["Claude", "Cursor", "Opencode"] as const;
export type Theme = "dark" | "light";
export const TOOL_COLORS: Record<Theme, string[]> = {
  dark: ["#E8742F", "#3B82F6", "#22C55E"],
  light: ["#D9601C", "#2563EB", "#16A34A"],
};

/** Minutes per tool (Claude, Cursor, Opencode) for one local date. */
export type Day = [number, number, number];
export type DayMap = Map<string, Day>;

export interface Status {
  live: boolean;
  current: string | null;
  lastSyncMs: number;
  firstDay: string | null;
}

const pad = (n: number) => String(n).padStart(2, "0");
export const at = (y: number, m: number, d: number) => new Date(y, m, d);
export const addDays = (d: Date, n: number) => at(d.getFullYear(), d.getMonth(), d.getDate() + n);
export const startOfDay = (d: Date) => at(d.getFullYear(), d.getMonth(), d.getDate());
export const dayKey = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
export const short = (d: Date) => d.toLocaleString("en-US", { month: "short", day: "numeric" });

export function fmt(mins: number): string {
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  return h ? `${h.toLocaleString("en-US")}h ${m}m` : `${m}m`;
}

export function mix(hex: string, w: number): string {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16));
  return `rgb(${c.map((v) => Math.round(v + (255 - v) * w)).join(",")})`;
}

export function sumRange(days: DayMap, ti: number, from: Date, to: Date): number {
  let s = 0;
  for (let d = from; d <= to; d = addDays(d, 1)) s += days.get(dayKey(d))?.[ti] ?? 0;
  return s;
}

/** Running inside the Tauri app (not a plain browser during UI work). */
export const inApp = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

export async function loadDays(from: Date, to: Date): Promise<DayMap> {
  if (!inApp) return sampleDays(from, to);
  const rows = await invoke<{ date: string; claude: number; cursor: number; opencode: number }[]>("get_days", {
    from: dayKey(from),
    to: dayKey(to),
  });
  return new Map(rows.map((r) => [r.date, [r.claude, r.cursor, r.opencode] as Day]));
}

export async function loadStatus(): Promise<Status> {
  if (!inApp) return { live: true, current: null, lastSyncMs: Date.now() - 60_000, firstDay: "2024-01-01" };
  return invoke<Status>("get_status");
}

export async function syncNow(): Promise<void> {
  if (inApp) await invoke("sync_now");
}

/** Sizes the window to its content (CSS px), growing away from the nearest screen edges. */
export async function fitWindow(width: number, height: number): Promise<void> {
  if (inApp) await invoke("fit_window", { width, height });
}

/** Quits Vibe entirely (tracking stops until it is started again). */
export async function quitApp(): Promise<void> {
  if (inApp) await invoke("quit_app");
}

/** Made-up data so the UI can be worked on in a browser with `npm run dev`. */
function sampleDays(from: Date, to: Date): DayMap {
  const rand = (s: number) => {
    const x = Math.sin(s * 12.9898 + 78.233) * 43758.5453;
    return x - Math.floor(x);
  };
  const out: DayMap = new Map();
  for (let d = from; d <= to; d = addDays(d, 1)) {
    const k = Math.round(d.getTime() / 86400000);
    const weekend = d.getDay() === 0 || d.getDay() === 6;
    const day = [0, 1, 2].map((ti) => {
      const use = [0.8, 0.6, 0.45][ti] * (weekend ? 0.45 : 1);
      if (rand(k * 3 + ti * 101) > use) return 0;
      return Math.round(rand(k * 7 + ti * 13 + 5) * [5, 4, 2.5][ti] * 12) * 5 + 15;
    }) as Day;
    out.set(dayKey(d), day);
  }
  return out;
}
