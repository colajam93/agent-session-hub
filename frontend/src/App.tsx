import { useEffect, useMemo, useRef, useState } from "react";
import type { Filter, SortDir } from "./logic";
import {
  flattenSorted,
  forkBadge,
  forkCounts,
  markCounts,
  markHide,
  searchHide,
  sessionIndex,
} from "./logic";
import type { Marks } from "./marks";
import {
  dismiss,
  loadFilter,
  loadLocalMarks,
  loadServerMarks,
  loadSortDir,
  persistMarks,
  restore,
  saveFilter,
  saveSortDir,
  toggleLater,
} from "./marks";
import { sessionKey, resumeRequest } from "./agents";
import { UsagePanel } from "./UsagePanel";
import { LaunchPanel } from "./LaunchPanel";
import { SessionRow } from "./SessionRow";
import type { Agent, Host, Session, AwsProfilesOut, LaunchMode, Payload, ReposOut } from "./types";

export const POLL_MS = 4000;
export const REPOS_POLL_MS = 60000;

export default function App() {
  const [data, setData] = useState<Payload | null>(null);
  const [now, setNow] = useState(Date.now);
  const [online, setOnline] = useState<boolean | null>(null);
  const [marks, setMarks] = useState<Marks>(() => loadLocalMarks());
  const [filter, setFilter] = useState<Filter>(() => loadFilter());
  const [sortDir, setSortDir] = useState<SortDir>(() => loadSortDir());
  const [query, setQuery] = useState("");
  const [agentFilter, setAgentFilter] = useState<Agent | "">("");
  const [expanded, setExpanded] = useState<ReadonlySet<string>>(new Set());
  const rowEls = useRef(new Map<string, HTMLDivElement>());
  const [repos, setRepos] = useState<ReposOut | null>(null);
  const [awsProfiles, setAwsProfiles] = useState<string[]>([]);
  const [awsProfile, setAwsProfile] = useState("");
  const [toast, setToast] = useState("");
  const lastSig = useRef("");
  const lastRepoSig = useRef("");
  const toastTimer = useRef<ReturnType<typeof setTimeout>>(undefined);

  function showToast(msg: string) {
    setToast(msg);
    clearTimeout(toastTimer.current);
    toastTimer.current = setTimeout(() => setToast(""), 1600);
  }

  async function refresh() {
    setNow(Date.now());
    try {
      const r = await fetch("/api/sessions", { cache: "no-store" });
      const d: Payload = await r.json();
      const sig = JSON.stringify([d.projects, d.agent, d.can_terminal, d.claude_usage, d.codex_usage]);
      if (sig !== lastSig.current) {
        lastSig.current = sig;
        setData(d);
      }
      setOnline(true);
    } catch {
      setOnline(false);
    }
  }

  useEffect(() => {
    let timer: ReturnType<typeof setInterval> | undefined;
    let alive = true;
    (async () => {
      const server = await loadServerMarks();
      if (alive && server) setMarks(server);
      await refresh();
      if (alive) timer = setInterval(refresh, POLL_MS);
    })();
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, []);

  const canTerminal = !!data?.can_terminal;
  useEffect(() => {
    if (!canTerminal) return;
    let alive = true;
    const load = async () => {
      try {
        const r = await fetch("/api/repos", { cache: "no-store" });
        const d: ReposOut = await r.json();
        const sig = JSON.stringify(d);
        if (alive && sig !== lastRepoSig.current) {
          lastRepoSig.current = sig;
          setRepos(d);
        }
      } catch {
        if (alive) setRepos({ can_launch: false, repos: [] });
      }
      try {
        const r = await fetch("/api/aws-profiles", { cache: "no-store" });
        const d: AwsProfilesOut = await r.json();
        if (alive) setAwsProfiles(d.profiles ?? []);
      } catch {
        if (alive) setAwsProfiles([]);
      }
    };
    load();
    const timer = setInterval(load, REPOS_POLL_MS);
    return () => {
      alive = false;
      clearInterval(timer);
    };
  }, [canTerminal]);

  const applyMarks = (next: Marks) => {
    setMarks(next);
    persistMarks(next);
  };

  const applyFilter = (target: Filter) => {
    setFilter(target);
    saveFilter(target);
  };

  const rows = useMemo(
    () => (data ? flattenSorted(data.projects, sortDir) : []),
    [data, sortDir],
  );
  const forkIndex = useMemo(() => sessionIndex(data?.projects ?? []), [data]);
  const forkChildren = useMemo(() => forkCounts(data?.projects ?? []), [data]);
  const term = query.trim().toLowerCase();
  const visible = rows.filter(
    ({ s, path }) =>
      !markHide({
        isDismissed: marks.dismissed.has(sessionKey(s)),
        isLater: marks.later.has(sessionKey(s)),
        isLive: !!s.live,
        filter,
      }) && (!!data?.agent || !agentFilter || (s.agent ?? "claude") === agentFilter) && !searchHide(s, path, term),
  );
  const { dn, ln, vn } = data
    ? markCounts(data, marks.dismissed, marks.later)
    : { dn: 0, ln: 0, vn: 0 };

  const withProfile = <T extends object>(body: T) =>
    awsProfile ? { ...body, profile: awsProfile } : body;

  const launched = (msg: string) => {
    showToast(awsProfile ? `${msg}（🔑 ${awsProfile}）` : msg);
    setAwsProfile("");
  };

  const onOpenTerminal = (session: Session) => {
    fetch("/api/open-terminal", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(withProfile(resumeRequest(session))),
    })
      .then((r) => {
        if (r.ok) launched("▶ ターミナルを開きました");
        else r.text().then((t) => showToast("失敗: " + t));
      })
      .catch(() => showToast("起動に失敗しました"));
  };

  const onLaunch = (cwd: string, mode: LaunchMode, host?: Host) => {
    fetch("/api/launch", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(withProfile(host === "windows" ? { cwd, mode, host } : { cwd, mode })),
    })
      .then((r) => {
        if (r.ok) launched(mode === "shell" ? "▶ シェルを開きました" : `▶ ${mode} を起動しました`);
        else r.text().then((t) => showToast("失敗: " + t));
      })
      .catch(() => showToast("起動に失敗しました"));
  };

  const onCopyResume = (cmd: string) => {
    navigator.clipboard.writeText(cmd).then(() => showToast("コピー: " + cmd));
  };

  const onToggleExpand = (id: string) => {
    setExpanded((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  const onJumpToFork = (id: string) => {
    setExpanded((prev) => new Set(prev).add(id));
    rowEls.current.get(id)?.scrollIntoView?.({ behavior: "smooth", block: "center" });
  };

  const showLauncher = canTerminal && (repos == null || repos.can_launch);

  return (
    <>
      <header className="topbar">
        <div>
          <h1>
            🗂️ Agent Session Hub{" "}
            <span id="live" className={online === false ? "off" : ""}>
              {online == null ? "" : online ? "● LIVE" : "○ offline"}
            </span>
          </h1>
          <div className="stats">
            {data ? `${data.total} sessions · updated ${data.generated}` : "loading…"}
          </div>
        </div>
        {canTerminal && awsProfiles.length > 0 && (
          <label className={`aws-pick${awsProfile ? " on" : ""}`}>
            🔑
            <select
              id="awsprof"
              title="次の 1 回の起動を aws-vault exec で包む（起動すると「なし」に戻ります）"
              value={awsProfile}
              onChange={(e) => setAwsProfile(e.target.value)}
            >
              <option value="">なし</option>
              {awsProfiles.map((p) => (
                <option key={p} value={p}>
                  {p}
                </option>
              ))}
            </select>
          </label>
        )}
      </header>
      {data?.claude_usage && <UsagePanel name="Claude" usage={data.claude_usage} now={now} />}
      {data?.codex_usage && <UsagePanel name="Codex" usage={data.codex_usage} now={now} />}
      <div className="cols">
        {showLauncher && (
          <LaunchPanel
            agent={data?.agent}
            repos={repos ? repos.repos : null}
            projects={data ? data.projects : []}
            onLaunch={onLaunch}
          />
        )}
        <div className="col-main">
          <div className="toolbar">
            <div className="controls">
              {!data?.agent && (
                <select aria-label="エージェント" value={agentFilter} onChange={(e) => setAgentFilter(e.target.value as Agent | "")}>
                  <option value="">すべてのエージェント</option>
                  <option value="claude">Claude Code</option>
                  <option value="codex">Codex CLI</option>
                </select>
              )}
              <button
                onClick={() => {
                  const next: SortDir = sortDir === "asc" ? "desc" : "asc";
                  setSortDir(next);
                  saveSortDir(next);
                }}
              >
                {sortDir === "asc" ? "🔼 古い順" : "🔽 新しい順"}
              </button>
              <button
                className={filter === "live" ? "active" : ""}
                onClick={() => applyFilter(filter === "live" ? null : "live")}
              >
                {(filter === "live" ? "↩︎ 実行中解除" : "🟢 実行中のみ") + (vn ? ` (${vn})` : "")}
              </button>
              <button
                className={filter === "later" ? "active" : ""}
                onClick={() => applyFilter(filter === "later" ? null : "later")}
              >
                {(filter === "later" ? "↩︎ 後で解除" : "🕒 後でのみ") + (ln ? ` (${ln})` : "")}
              </button>
              <button
                className={filter === "hidden" ? "active" : ""}
                onClick={() => applyFilter(filter === "hidden" ? null : "hidden")}
              >
                {(filter === "hidden" ? "↩︎ アーカイブ解除" : "🗃 アーカイブのみ") +
                  (dn ? ` (${dn})` : "")}
              </button>
            </div>
            <input
              id="q"
              placeholder="検索（パス / セッション名 / branch / id）…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          <main id="list" className={filter === "hidden" ? "only-hidden" : ""}>
            <div className="flat">
              {visible.map(({ s, path, key }) => (
                <SessionRow
                  key={key}
                  s={s}
                  path={path}
                  isDismissed={marks.dismissed.has(sessionKey(s))}
                  isLater={marks.later.has(sessionKey(s))}
                  isOpen={expanded.has(sessionKey(s))}
                  canTerminal={canTerminal}
                  fork={forkBadge(s, forkIndex, marks.dismissed)}
                  forkChildren={forkChildren.get(sessionKey(s)) ?? 0}
                  onJumpToFork={onJumpToFork}
                  rowRef={(el) => {
                    if (el) rowEls.current.set(sessionKey(s), el);
                    else rowEls.current.delete(sessionKey(s));
                  }}
                  onToggleLater={(id) => applyMarks(toggleLater(marks, id))}
                  onDismiss={(id) => applyMarks(dismiss(marks, id))}
                  onRestore={(id) => applyMarks(restore(marks, id))}
                  onToggleExpand={onToggleExpand}
                  onCopyResume={onCopyResume}
                  onOpenTerminal={onOpenTerminal}
                />
              ))}
            </div>
          </main>
        </div>
      </div>
      <div className={`toast${toast ? " show" : ""}`}>{toast}</div>
    </>
  );
}
