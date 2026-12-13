import type { CodexUsage, RateWindow } from "./types";

function duration(minutes: number) {
  const days = Math.floor(minutes / 1440);
  const hours = Math.floor((minutes % 1440) / 60);
  const mins = minutes % 60;
  return [days && `${days}日`, hours && `${hours}時間`, mins && `${mins}分`]
    .filter(Boolean).join("") || "0分";
}

function Window({ value, now }: { value: RateWindow; now: number }) {
  const expired = now >= value.resets_at * 1000;
  const remaining = Math.round((100 - value.used_percent) * 10) / 10;
  const label = value.window_minutes === 10080 ? "週間枠" : `${duration(value.window_minutes)}枠`;
  return (
    <span className="usage-window" title={`リセット予定：${new Date(value.resets_at * 1000).toLocaleString("ja-JP")}`}>
      <strong>{label}</strong>
      {expired ? <span>リセット時刻経過・更新待ち</span> : <>
        <span>残り {remaining}%</span>
        <meter min={0} max={100} value={remaining} aria-label={`${label}の残量`} />
        <span>リセットまで {duration(Math.ceil((value.resets_at * 1000 - now) / 60000))}</span>
      </>}
    </span>
  );
}

export function CodexUsagePanel({ usage, now }: { usage: CodexUsage; now: number }) {
  return (
    <section className="codex-usage" aria-label="Codex の利用量">
      <strong>Codex</strong>
      {usage.primary && <Window value={usage.primary} now={now} />}
      {usage.secondary && <Window value={usage.secondary} now={now} />}
      <small>ログ記録時点：{new Date(usage.recorded_at).toLocaleString("ja-JP")}</small>
    </section>
  );
}
