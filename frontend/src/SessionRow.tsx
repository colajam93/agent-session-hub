import { expireClass, fmtNum, type ForkBadgeInfo } from "./logic";
import { SessionDetail } from "./SessionDetail";
import type { Session } from "./types";
import { agentLabel, isWindows, sessionKey } from "./agents";

const LIVE_BADGES = {
  waiting: { cls: "attn", text: "🔔 応答待ち", tip: "ダイアログを開いてあなたの返事を待っています" },
  busy: { cls: "busy", text: "⚙️ 作業中", tip: "今 Claude Code が実行中です" },
  idle: { cls: "live", text: "🟢 実行中", tip: "今 Claude Code で開いています" },
  unknown: { cls: "live", text: "🟢 実行中", tip: "今 Claude Code で開いています" },
} as const;

function LiveBadge({ s }: { s: Session }) {
  if (!s.live) return null;
  const b = LIVE_BADGES[s.status ?? "unknown"];
  return (
    <span className={`badge ${b.cls}`} title={b.tip}>
      {b.text}
      {s.live_count > 1 ? ` ×${s.live_count}` : ""}
    </span>
  );
}

interface Props {
  s: Session;
  path: string;
  isDismissed: boolean;
  isLater: boolean;
  isOpen: boolean;
  canTerminal: boolean;
  fork: ForkBadgeInfo | null;
  forkChildren: number;
  onToggleLater: (id: string) => void;
  onDismiss: (id: string) => void;
  onRestore: (id: string) => void;
  onToggleExpand: (id: string) => void;
  onCopyResume: (cmd: string) => void;
  onOpenTerminal: (session: Session) => void;
  onJumpToFork: (id: string) => void;
  rowRef?: (el: HTMLDivElement | null) => void;
}

function ExpireBadge({ s }: { s: Session }) {
  if (!s.expires || s.expire_days == null) return null;
  const d = s.expire_days;
  const tail = d >= 0 ? `（あと${d}日）` : "";
  return (
    <span
      className={`badge ${expireClass(d)}`}
      title="この日時を過ぎると Claude のクリーンアップで自動削除されます"
    >
      ⏳ 期限 {s.expires}
      {tail}
    </span>
  );
}

function TokenBadge({ s }: { s: Session }) {
  const t = s.tokens;
  if (!t || !(t.input || t.output || t.cache_read || t.cache_creation)) return null;
  const title =
    `入力 ${t.input.toLocaleString()} / 出力 ${t.output.toLocaleString()}` +
    ` / キャッシュ読 ${t.cache_read.toLocaleString()}` +
    ` / キャッシュ作成 ${t.cache_creation.toLocaleString()}`;
  return (
    <span className="badge tok" title={title}>
      🔢 in {fmtNum(t.input)} · out {fmtNum(t.output)}
    </span>
  );
}

function ForkBadge({ s, fork, onJumpToFork }: Pick<Props, "s" | "fork" | "onJumpToFork">) {
  const from = s.forked_from;
  if (!fork || !from) return null;
  const tip =
    (fork.branchPoint ? `${fork.branchPoint} に分岐` : "分岐") +
    `（${fork.inherited} 件を継承。分岐元 ${from.id}）`;
  if (fork.name === null) {
    return (
      <span className="badge fork" title={tip}>
        ⑂ 分岐元 {fork.short} は削除済み
      </span>
    );
  }
  const name = `${fork.name} (${fork.short})`;
  return (
    <span className="badge fork" title={tip}>
      ⑂{" "}
      {fork.linkable ? (
        <button className="fork-link" onClick={() => onJumpToFork(sessionKey({ ...s, id: from.id }))}>
          {name}
        </button>
      ) : (
        name
      )}{" "}
      から分岐 · {fork.inherited} 件継承
    </span>
  );
}

export function SessionRow(props: Props) {
  const { s, path, isDismissed, isLater, isOpen, canTerminal, fork, forkChildren } = props;
  const key = sessionKey(s);
  const cls = `session${isDismissed ? " dismissed" : ""}${isLater ? " later" : ""}${s.live ? " live" : ""}`;
  return (
    <div className={cls} ref={props.rowRef}>
      <div className="actions">
        <button
          className={`later-btn${isLater ? " on" : ""}`}
          title="「後で」マークを付け外し"
          onClick={() => props.onToggleLater(key)}
        >
          {isLater ? "🕒 後で ✓" : "🕒 後で"}
        </button>
        {isDismissed ? (
          <button
            className="restore"
            title="アーカイブから戻す"
            onClick={() => props.onRestore(key)}
          >
            ↩︎ 戻す
          </button>
        ) : (
          <button
            className="dismiss"
            title="この一覧からアーカイブする"
            onClick={() => props.onDismiss(key)}
          >
            🗃 アーカイブ
          </button>
        )}
      </div>
      {path && <div className="s-path">📁 {path}</div>}
      <div className="s-title">
        <LiveBadge s={s} />
        {isLater && <span className="badge later-badge">🕒 後で</span>}
        {s.title}
      </div>
      <div className="s-meta">
        <span className="badge">{agentLabel(s.agent)}</span>
        {isWindows(s) && (
          <span
            className="badge"
            title={
              s.live === null
                ? "Windows で動く Claude Code のセッション。実行中かどうかを確認できませんでした"
                : "Windows で動く Claude Code のセッション"
            }
          >
            {s.live === null ? "🪟 Windows（実行中か不明）" : "🪟 Windows"}
          </span>
        )}
        <span className="badge">🕒 更新 {s.time}</span>
        <ExpireBadge s={s} />
        <span className="badge">{s.messages} msgs</span>
        <span className="badge">{s.size}</span>
        {s.branch && <span className="badge branch">⎇ {s.branch}</span>}
        {s.model && <span className="badge model">🤖 {s.model}</span>}
        <TokenBadge s={s} />
        <ForkBadge s={s} fork={fork} onJumpToFork={props.onJumpToFork} />
        {forkChildren > 0 && (
          <span className="badge fork" title="このセッションから /branch で分かれた本数">
            ⑂ 分岐 {forkChildren} 本
          </span>
        )}
      </div>
      <div className="run-row">
        <code className="resume" title="クリックでコピー" onClick={() => props.onCopyResume(s.resume)}>
          $ {s.resume}
        </code>
        {canTerminal && (
          <button
            className="term-btn"
            title="設定されたターミナルでこのセッションを再開"
            onClick={() => props.onOpenTerminal(s)}
          >
            ▶ ターミナルで開く
          </button>
        )}
      </div>
      <button className="s-toggle" onClick={() => props.onToggleExpand(key)}>
        {isOpen ? "▴ 閉じる" : "▾ 最初と最後のやり取り"}
      </button>
      {isOpen && <SessionDetail id={s.id} agent={s.agent} host={s.host} cacheKey={`${key}:${s.messages}`} />}
    </div>
  );
}
