import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from "react";
import {
  TOOLS, TOOL_COLORS, Theme, DayMap, Status,
  at, addDays, startOfDay, dayKey, short, fmt, mix, sumRange,
  loadDays, loadStatus, syncNow, fitWindow, quitApp,
} from "./lib";
import { Icon } from "./icons";

type View = "week" | "year";
const VIEW_WIDTH: Record<View, number> = { week: 420, year: 840 };
const MINI_WIDTH = 276;
type Range = "4M" | "6M" | "1Y";
const RANGES: Range[] = ["4M", "6M", "1Y"];
const RANGE_WEEKS: Record<Range, number> = { "4M": 17, "6M": 26, "1Y": 53 };
const REFRESH_MS = 30_000;
/** Width the grid may use (window width minus paddings and weekday labels). */
const GRID_WIDTH: Record<View, number> = { week: 316, year: 736 };
const MAX_PITCH: Record<View, number> = { week: 19, year: 20 };

interface Cell { show: boolean; bg?: string; text?: string }

function Logo() {
  return (
    <svg width="30" height="30" viewBox="0 0 1024 1024" aria-label="Vibe" role="img" style={{ flexShrink: 0 }}>
      <rect width="1024" height="1024" rx="225" fill="#111113" />
      <path d="M600 110 282 590h210l-72 330 322-496H532z" fill="#FACC15" />
    </svg>
  );
}

export default function App() {
  const [theme, setTheme] = useState<Theme>(() => (localStorage.getItem("vibe.theme") as Theme) || "dark");
  const [view, setView] = useState<View>("week");
  const [pinned, setPinned] = useState(() => Number(localStorage.getItem("vibe.tool") ?? 0));
  const [hoverTool, setHoverTool] = useState<number | null>(null);
  const [weekRange, setWeekRange] = useState<Range>("4M");
  const [yearRange, setYearRange] = useState<Range>("1Y");
  const [now, setNow] = useState(() => new Date());
  const [year, setYear] = useState(() => new Date().getFullYear());
  const [cellInfo, setCellInfo] = useState<string | null>(null);
  const [days, setDays] = useState<DayMap>(new Map());
  const [status, setStatus] = useState<Status | null>(null);

  const today = startOfDay(now);
  const thisYear = today.getFullYear();
  const firstYear = Math.min(thisYear, Number(status?.firstDay?.slice(0, 4) ?? thisYear));

  useEffect(() => localStorage.setItem("vibe.theme", theme), [theme]);
  useEffect(() => localStorage.setItem("vibe.tool", String(pinned)), [pinned]);

  const refresh = useCallback(async () => {
    const t = new Date();
    const from = new Date(Math.min(at(year - 1, 0, 1).getTime(), addDays(startOfDay(t), -400).getTime()));
    const [d, s] = await Promise.all([loadDays(from, startOfDay(t)), loadStatus()]);
    setNow(t);
    setDays(d);
    setStatus(s);
  }, [year]);

  useEffect(() => {
    refresh();
    const id = setInterval(refresh, REFRESH_MS);
    return () => clearInterval(id);
  }, [refresh]);

  const [mini, setMini] = useState(() => localStorage.getItem("vibe.mini") === "1");
  useEffect(() => localStorage.setItem("vibe.mini", mini ? "1" : "0"), [mini]);

  // The window always takes the exact size of what is shown, so there is
  // never empty space; it opens away from the screen edges it sits near.
  const boxRef = useRef<HTMLDivElement>(null);
  const width = mini ? MINI_WIDTH : VIEW_WIDTH[view];
  useLayoutEffect(() => {
    const el = boxRef.current;
    if (!el) return;
    const fit = () => fitWindow(width, Math.ceil(el.getBoundingClientRect().height));
    fit();
    const ro = new ResizeObserver(fit);
    ro.observe(el);
    return () => ro.disconnect();
  }, [width]);

  const switchView = (v: View) => {
    setCellInfo(null);
    setView(v);
  };

  const colors = TOOL_COLORS[theme];
  const active = hoverTool ?? pinned;
  const shades = [`var(--empty)`, mix(colors[active], 0.72), mix(colors[active], 0.38), colors[active]];
  const level = (m: number) => (!m ? 0 : m < 60 ? 1 : m < 180 ? 2 : 3);

  // Period being summarised and the one it is compared with.
  const period = useMemo(() => {
    if (view === "week") {
      const ws = addDays(today, -((today.getDay() + 6) % 7));
      return { from: ws, to: today, label: `${short(ws)} – ${short(addDays(ws, 6))}`, prevFrom: addDays(ws, -7), prevTo: addDays(today, -7) };
    }
    const to = year === thisYear ? today : at(year, 11, 31);
    return {
      from: at(year, 0, 1), to, label: `${short(at(year, 0, 1))} – ${short(to)}, ${year}`,
      prevFrom: at(year - 1, 0, 1), prevTo: at(year - 1, to.getMonth(), to.getDate()),
    };
  }, [view, year, today.getTime()]); // eslint-disable-line react-hooks/exhaustive-deps

  const totals = [0, 1, 2].map((i) => sumRange(days, i, period.from, period.to));
  const prevTotals = [0, 1, 2].map((i) => sumRange(days, i, period.prevFrom, period.prevTo));
  const total = totals.reduce((a, b) => a + b, 0);
  const prevTotal = prevTotals.reduce((a, b) => a + b, 0);
  const delta = prevTotal ? Math.round((total / prevTotal - 1) * 100) : null;

  // Activity grid.
  const range = view === "week" ? weekRange : yearRange;
  const grid = useMemo(() => {
    let start: Date, weeks: number, end: Date;
    if (view === "year" && range === "1Y") {
      start = at(year, 0, 1 - at(year, 0, 1).getDay());
      end = year === thisYear ? today : at(year, 11, 31);
      weeks = Math.floor(Math.round((at(year, 11, 31).getTime() - start.getTime()) / 86400000) / 7) + 1;
    } else {
      end = view === "year" && year !== thisYear ? at(year, 11, 31) : today;
      weeks = RANGE_WEEKS[range];
      start = addDays(end, -end.getDay() - (weeks - 1) * 7);
    }
    const pitch = Math.min(MAX_PITCH[view], Math.floor(GRID_WIDTH[view] / weeks));
    const gap = pitch >= 14 ? 4 : pitch >= 9 ? 3 : 2;
    const cell = pitch - gap;
    const cols: Cell[][] = [];
    const months: string[] = [];
    let lastLabel = -9;
    for (let w = 0; w < weeks; w++) {
      const col: Cell[] = [];
      let label = "";
      for (let i = 0; i < 7; i++) {
        const d = addDays(start, w * 7 + i);
        const outOfYear = view === "year" && range === "1Y" && d.getFullYear() !== year;
        if (d > end || outOfYear) {
          col.push({ show: false });
          continue;
        }
        if (d.getDate() === 1 && w - lastLabel >= 3) label = d.toLocaleString("en-US", { month: "short" });
        const m = days.get(dayKey(d))?.[active] ?? 0;
        const when = d.toLocaleString("en-US", { weekday: "short", month: "short", day: "numeric", ...(view === "year" ? { year: "numeric" } : {}) });
        col.push({ show: true, bg: shades[level(m)], text: `${TOOLS[active]} · ${when} · ${m ? fmt(m) : "not used"}` });
      }
      if (label) lastLabel = w;
      months.push(label);
      cols.push(col);
    }
    return { cols, months, cell, gap, radius: cell >= 10 ? 3 : cell >= 5 ? 2 : 1 };
  }, [view, range, year, days, active, theme, today.getTime()]); // eslint-disable-line react-hooks/exhaustive-deps

  const syncedAgo = (() => {
    if (!status?.lastSyncMs) return "Syncing…";
    const mins = Math.floor((now.getTime() - status.lastSyncMs) / 60_000);
    return mins < 1 ? "Synced just now" : `Synced ${mins}m ago`;
  })();
  const currentIdx = status?.current ? ["claude", "cursor", "opencode"].indexOf(status.current) : -1;

  if (mini) {
    const ws = addDays(today, -((today.getDay() + 6) % 7));
    const weekTotal = [0, 1, 2].reduce((s, i) => s + sumRange(days, i, ws, today), 0);
    return (
      <div ref={boxRef} className={`app mini ${theme}`} style={{ width }} data-tauri-drag-region>
        <Logo />
        <div className="mini-text" data-tauri-drag-region>
          <div className="muted" data-tauri-drag-region>This week</div>
          <div className="mono mini-total" data-tauri-drag-region>{fmt(weekTotal)}</div>
        </div>
        <span className="live-dot" title={currentIdx >= 0 ? `Tracking ${TOOLS[currentIdx]} now` : "No AI tool in front right now"}
          style={{ background: currentIdx >= 0 ? colors[currentIdx] : "var(--empty)" }} />
        <button className="icon-btn" aria-label="Expand Vibe" title="Expand" onClick={() => setMini(false)}>
          <Icon name="expand" size={15} />
        </button>
        <button className="icon-btn close-btn" aria-label="Quit Vibe" title="Quit Vibe" onClick={quitApp}>
          <Icon name="close" size={15} />
        </button>
      </div>
    );
  }

  return (
    <div ref={boxRef} className={`app ${theme}`} style={{ width }}>
      <div className="header" data-tauri-drag-region>
        <div data-tauri-drag-region>
          <div className="eyebrow" data-tauri-drag-region>
            {view === "week" ? "This week" : "Yearly consumption"}
            {view === "year" && (
              <span className="year-nav">
                <button className="icon-btn" aria-label="Previous year" disabled={year <= firstYear} onClick={() => setYear(year - 1)}>
                  <Icon name="chevron-left" size={12} />
                </button>
                <span style={{ fontWeight: 600 }}>{year}</span>
                <button className="icon-btn" aria-label="Next year" disabled={year >= thisYear} onClick={() => setYear(year + 1)}>
                  <Icon name="chevron-right" size={12} />
                </button>
              </span>
            )}
            <span className="mono" data-tauri-drag-region>{period.label}</span>
          </div>
          <div className="total-row" data-tauri-drag-region>
            <div className="total" data-tauri-drag-region>{fmt(total)}</div>
            {delta !== null && (
              <div className={`badge ${delta >= 0 ? "up" : "down"}`}>{delta >= 0 ? "+" : "−"}{Math.abs(delta)}%</div>
            )}
            {view === "year" && delta !== null && <div className="muted" style={{ fontSize: 12 }}>vs same period {year - 1}</div>}
          </div>
        </div>
        <div className="controls">
          <div className="pill" title={currentIdx >= 0 ? `Tracking ${TOOLS[currentIdx]} now` : "Tracking — no AI tool in front right now"}>
            {currentIdx >= 0 ? <span className="live-dot" style={{ background: colors[currentIdx] }} /> : <Icon name="clock" size={12} />}
            Live
          </div>
          <button className="icon-btn" aria-label={theme === "dark" ? "Switch to light theme" : "Switch to dark theme"} onClick={() => setTheme(theme === "dark" ? "light" : "dark")}>
            <Icon name={theme === "dark" ? "sun" : "moon"} size={16} />
          </button>
          <button className="icon-btn" aria-label="Settings" title="Settings — coming soon">
            <Icon name="sliders" size={16} />
          </button>
          <button className="icon-btn" aria-label="Minimize Vibe" title="Minimize" onClick={() => { setCellInfo(null); setMini(true); }}>
            <Icon name="minus" size={16} />
          </button>
          <button className="icon-btn close-btn" aria-label="Quit Vibe" title="Quit Vibe" onClick={quitApp}>
            <Icon name="close" size={16} />
          </button>
        </div>
      </div>

      <div className="share-bar">
        {TOOLS.map((_, i) => (
          <div key={i} style={{ flex: Math.max(1, totals[i]), background: colors[i], opacity: i === active ? 1 : 0.3 }} />
        ))}
      </div>

      <div className="cards">
        {TOOLS.map((name, i) => (
          <button
            key={name}
            className={`card${i === active ? " active" : ""}${i === pinned ? " pinned" : ""}`}
            aria-pressed={i === pinned}
            onMouseEnter={() => setHoverTool(i)}
            onMouseLeave={() => setHoverTool(null)}
            onFocus={() => setHoverTool(i)}
            onBlur={() => setHoverTool(null)}
            onClick={() => { setPinned(i); setHoverTool(i); }}
          >
            <div className="card-top">
              <span className="card-name"><span className="dot" style={{ background: colors[i], opacity: i === active ? 1 : 0.55 }} />{name}</span>
              <span className="mono" style={{ fontSize: 11 }}>{total ? Math.round((totals[i] / total) * 100) : 0}%</span>
            </div>
            <div className="card-time mono">{fmt(totals[i])}</div>
          </button>
        ))}
      </div>

      <div className="panel">
        <div className="panel-head">
          <div className="panel-title"><strong>Activity</strong><span className="chip">{TOOLS[active]}</span></div>
          <div className="ranges">
            {RANGES.map((r) => (
              <button key={r} className={`range${r === range ? " on" : ""}`} aria-pressed={r === range}
                onClick={() => (view === "week" ? setWeekRange(r) : setYearRange(r))}>{r}</button>
            ))}
          </div>
        </div>
        <div className="months" style={{ gap: grid.gap }}>
          {grid.months.map((m, i) => <div key={i} style={{ width: grid.cell }}>{m}</div>)}
        </div>
        <div className="grid" style={{ gap: grid.gap }} onMouseLeave={() => setCellInfo(null)}>
          <div className="weekdays" style={{ gap: grid.gap, width: 32 - grid.gap }}>
            {["", "Mon", "", "Wed", "", "Fri", ""].map((l, i) => (
              <div key={i} style={{ height: grid.cell, lineHeight: `${grid.cell}px` }}>{l}</div>
            ))}
          </div>
          {grid.cols.map((col, w) => (
            <div key={w} className="week" style={{ gap: grid.gap }}>
              {col.map((c, i) =>
                c.show ? (
                  <div key={i} className="cell" aria-label={c.text} onMouseEnter={() => setCellInfo(c.text!)}
                    style={{ width: grid.cell, height: grid.cell, borderRadius: grid.radius, background: c.bg }} />
                ) : (
                  <div key={i} style={{ width: grid.cell, height: grid.cell }} />
                ),
              )}
            </div>
          ))}
        </div>
        <div className="panel-foot">
          <div className="info" style={{ color: cellInfo ? "var(--text)" : "var(--muted)" }}>
            {cellInfo ?? "Hover a tool card to view its chart"}
          </div>
          <div className="legend">Less{shades.map((s, i) => <span key={i} style={{ background: s }} />)}More</div>
        </div>
      </div>

      <div className="footer" data-tauri-drag-region>
        <button className="synced" title="Sync now" onClick={async () => { await syncNow(); refresh(); }}>
          <Icon name="refresh" size={12} />{syncedAgo}
        </button>
        {view === "week" ? (
          <button className="yearly-btn" onClick={() => switchView("year")}><Icon name="calendar" size={13} />Yearly Consumption</button>
        ) : (
          <button className="back-btn" onClick={() => switchView("week")}><Icon name="calendar" size={13} />Back to Weekly</button>
        )}
      </div>
    </div>
  );
}
