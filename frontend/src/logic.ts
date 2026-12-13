import { sessionKey } from "./agents";
import type { Payload, Project, Repo, Session } from "./types";

export type SortDir = "desc" | "asc";
export type Filter = null | "hidden" | "later" | "live";

export function timeCmp(a: string, b: string, dir: SortDir): number {
  const r = a < b ? 1 : a > b ? -1 : 0;
  return dir === "asc" ? -r : r;
}

export interface Row {
  s: Session;
  path: string;
  key: string;
}

export function flattenSorted(projects: Project[], dir: SortDir): Row[] {
  const all: Row[] = [];
  projects.forEach((p, pi) => {
    for (const s of p.sessions) all.push({ s, path: p.path, key: `${pi}:${sessionKey(s)}` });
  });
  all.sort((a, b) => Number(b.s.live) - Number(a.s.live) || timeCmp(a.s.time, b.s.time, dir));
  return all;
}

export function markHide(opts: {
  isDismissed: boolean;
  isLater: boolean;
  isLive: boolean;
  filter: Filter;
}): boolean {
  const { isDismissed: d, isLater: l, isLive: v, filter } = opts;
  if (filter === "hidden") return !d;
  if (filter === "later") return d || !l;
  if (filter === "live") return d || !v;
  return d;
}

export function sessionIndex(projects: Project[]): Map<string, Session> {
  const m = new Map<string, Session>();
  for (const p of projects) for (const s of p.sessions) if (!m.has(sessionKey(s))) m.set(sessionKey(s), s);
  return m;
}

export function forkCounts(projects: Project[]): Map<string, number> {
  const m = new Map<string, number>();
  for (const p of projects)
    for (const s of p.sessions) {
      const id = s.forked_from ? sessionKey({ ...s, id: s.forked_from.id }) : undefined;
      if (id) m.set(id, (m.get(id) ?? 0) + 1);
    }
  return m;
}

export interface ForkBadgeInfo {
  name: string | null;
  short: string;
  inherited: number;
  branchPoint: string;
  linkable: boolean;
}

export function forkBadge(
  s: Session,
  index: ReadonlyMap<string, Session>,
  dismissed: ReadonlySet<string>,
): ForkBadgeInfo | null {
  const f = s.forked_from;
  if (!f) return null;
  const parentKey = sessionKey({ ...s, id: f.id });
  const parent = index.get(parentKey);
  return {
    name: parent ? parent.title : null,
    short: f.id.slice(0, 8),
    inherited: f.inherited,
    branchPoint: f.branch_point,
    linkable: !!parent && !dismissed.has(parentKey),
  };
}

export function searchHide(s: Session, path: string, term: string): boolean {
  if (!term) return false;
  return !(s.search + " " + (s.agent ?? "claude") + " " + path).toLowerCase().includes(term);
}

export interface RepoRow {
  path: string;
  label: string;
  last: string;
  host?: Repo["host"];
}

export function rankRepos(repos: Repo[], projects: Project[]): RepoRow[] {
  const seen = new Map<string, Project>();
  for (const p of projects) {
    const prev = seen.get(p.path);
    if (!prev || p.last_ts > prev.last_ts) seen.set(p.path, p);
  }
  const rows = repos.map(({ path, label, host }) => ({
    path,
    label,
    host,
    key: label.toLowerCase(),
    last: seen.get(path)?.last ?? "",
  }));
  const cmp = (x: string, y: string) => (x < y ? -1 : x > y ? 1 : 0);
  rows.sort((a, b) => cmp(a.key, b.key) || cmp(a.label, b.label) || cmp(a.host ?? "", b.host ?? ""));
  return rows.map(({ path, label, last, host }) => (host ? { path, label, last, host } : { path, label, last }));
}

const BOUNDARY = "/-._";

function charScore(text: string, at: number, consecutive: boolean): number {
  return 1 + (consecutive ? 5 : 0) + (at === 0 || BOUNDARY.includes(text[at - 1]) ? 8 : 0);
}

const [GAP_START, GAP_EXTEND] = [3, 1];

export interface FuzzyHit {
  score: number;
  hit: number[];
}

export function fuzzyMatch(text: string, query: string): FuzzyHit | null {
  const terms = query.trim().toLowerCase().split(/\s+/).filter(Boolean);
  if (!terms.length) return { score: 0, hit: [] };
  let score = 0;
  const hit = new Set<number>();
  for (const term of terms) {
    const m = matchTerm(text, term);
    if (!m) return null;
    score += m.score;
    for (const i of m.hit) hit.add(i);
  }
  return { score, hit: [...hit].sort((a, b) => a - b) };
}

function matchTerm(text: string, q: string): FuzzyHit | null {
  const t = text.toLowerCase();
  const [n, m] = [q.length, t.length];
  if (n > m) return null;

  const best = Array.from({ length: n }, () => new Array<number>(m).fill(-Infinity));
  const from = Array.from({ length: n }, () => new Array<number>(m).fill(-1));
  for (let j = 0; j < m; j++) {
    if (t[j] === q[0]) best[0][j] = charScore(t, j, false);
  }
  for (let i = 1; i < n; i++) {
    let gapBest = -Infinity;
    let gapFrom = -1;
    for (let j = 1; j < m; j++) {
      if (j >= 2) {
        gapBest -= GAP_EXTEND;
        if (best[i - 1][j - 2] - GAP_START > gapBest) {
          gapBest = best[i - 1][j - 2] - GAP_START;
          gapFrom = j - 2;
        }
      }
      if (t[j] !== q[i]) continue;
      const consec = best[i - 1][j - 1] + charScore(t, j, true);
      const apart = gapBest + charScore(t, j, false);
      if (consec >= apart) {
        best[i][j] = consec;
        from[i][j] = j - 1;
      } else {
        best[i][j] = apart;
        from[i][j] = gapFrom;
      }
    }
  }

  let end = -1;
  let top = -Infinity;
  for (let j = 0; j < m; j++) {
    if (best[n - 1][j] > top) {
      top = best[n - 1][j];
      end = j;
    }
  }
  if (end < 0) return null;

  const hit: number[] = [];
  for (let i = n - 1, j = end; i >= 0; j = from[i][j], i--) hit.unshift(j);
  return { score: top, hit };
}

export type MatchedRepo = RepoRow & { hit: number[] };

export function filterRepos(rows: RepoRow[], term: string): MatchedRepo[] {
  const scored: { row: MatchedRepo; score: number; at: number }[] = [];
  rows.forEach((row, at) => {
    const m = fuzzyMatch(row.label, term);
    if (m) scored.push({ row: { ...row, hit: m.hit }, score: m.score, at });
  });
  const start = (r: MatchedRepo) => (r.hit.length ? r.hit[0] : 0);
  scored.sort((a, b) => b.score - a.score || start(a.row) - start(b.row) || a.at - b.at);
  return scored.map((s) => s.row);
}

export function fmtNum(n: number): string {
  n = n || 0;
  if (n >= 1e6) return (n / 1e6).toFixed(1) + "M";
  if (n >= 1e4) return Math.round(n / 1e3) + "k";
  if (n >= 1e3) return (n / 1e3).toFixed(1) + "k";
  return String(n);
}

export function expireClass(days: number): string {
  return days <= 7 ? "exp urgent" : days <= 30 ? "exp soon" : "exp";
}

export function markCounts(
  data: Payload,
  dismissed: ReadonlySet<string>,
  later: ReadonlySet<string>,
): { dn: number; ln: number; vn: number } {
  let dn = 0,
    ln = 0,
    vn = 0;
  for (const p of data.projects)
    for (const s of p.sessions) {
      if (dismissed.has(sessionKey(s))) dn++;
      if (later.has(sessionKey(s))) ln++;
      if (s.live) vn++;
    }
  return { dn, ln, vn };
}
