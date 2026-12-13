import type React from "react";
import { useState } from "react";
import { filterRepos, rankRepos } from "./logic";
import type { Agent, Host, LaunchMode, Project, Repo } from "./types";

function Highlight({ text, hit }: { text: string; hit: number[] }) {
  if (!hit.length) return <>{text}</>;
  const on = new Set(hit);
  const parts: React.ReactNode[] = [];
  for (let i = 0; i < text.length; ) {
    const start = i;
    const lit = on.has(i);
    while (i < text.length && on.has(i) === lit) i++;
    const chunk = text.slice(start, i);
    parts.push(lit ? <mark key={start}>{chunk}</mark> : chunk);
  }
  return <>{parts}</>;
}

interface Props {
  agent?: Agent;
  repos: Repo[] | null;
  projects: Project[];
  onLaunch: (cwd: string, mode: LaunchMode, host?: Host) => void;
}

export function LaunchPanel({ repos, projects, onLaunch, agent }: Props) {
  const [term, setTerm] = useState("");

  const rows = repos ? rankRepos(repos, projects) : [];
  const shown = filterRepos(rows, term);

  return (
    <aside className="launch-side">
      <div className="lp-head">
        <div className="lp-title">
          <strong>起動するレポジトリ</strong>
          <span className="lp-count">
            {term.trim() ? `${rows.length} 件中 ${shown.length}` : `${rows.length} 件`}
          </span>
        </div>
        <input
          className="lp-q"
          placeholder="レポジトリを絞り込む…"
          value={term}
          onChange={(e) => setTerm(e.target.value)}
        />
      </div>
      {repos == null && <div className="lp-empty">読み込み中…</div>}
      {repos != null && shown.length === 0 && (
        <div className="lp-empty">一致する候補がありません。</div>
      )}
      <div className="lp-list">
        {shown.map((r) => {
          const windows = r.host === "windows";
          const launch = (mode: LaunchMode) => onLaunch(r.path, mode, r.host);
          return (
          <div className="lp-row" key={r.path}>
            <div className="lp-label">
              <Highlight text={r.label} hit={r.hit} />
            </div>
            <div className="lp-sub">
              <span className="badge">{r.last || "未使用"}</span>
              {windows && (
                <span className="badge" title="Windows の ghq のレポジトリ。PowerShell で起動します">
                  🪟 Windows
                </span>
              )}
              <div className="lp-actions">
                {agent !== "codex" && (
                  <button
                    className="term-btn"
                    title="このディレクトリで claude を起動"
                    onClick={() => launch("claude")}
                  >
                    ▶ claude
                  </button>
                )}
                {agent !== "claude" && !windows && (
                  <button
                    className="term-btn"
                    title="このディレクトリで codex を起動"
                    onClick={() => launch("codex")}
                  >
                    ▶ codex
                  </button>
                )}
                <button
                  className="term-btn shell"
                  title={windows ? "このディレクトリで PowerShell を開く" : "このディレクトリで素のシェルを開く"}
                  onClick={() => launch("shell")}
                >
                  {windows ? "▶ PowerShell" : "▶ シェル"}
                </button>
              </div>
            </div>
          </div>
          );
        })}
      </div>
    </aside>
  );
}
