import { useEffect, useState } from "react";
import type { Agent, Host, Preview, Turn } from "./types";
import { previewUrl } from "./agents";

const previewCache = new Map<string, Preview>();

function TurnView({ t }: { t: Turn }) {
  return (
    <div className={`turn ${t.role}`}>
      <div className="who">{t.role === "user" ? "🧑 user" : "🤖 assistant"}</div>
      <div className="txt">{t.text}</div>
    </div>
  );
}

export function SessionDetail({ id, agent, host, cacheKey }: { id: string; agent?: Agent; host?: Host; cacheKey: string }) {
  const [preview, setPreview] = useState<Preview | null>(previewCache.get(cacheKey) ?? null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const cached = previewCache.get(cacheKey);
    if (cached) {
      setPreview(cached);
      return;
    }
    let alive = true;
    setPreview(null);
    setFailed(false);
    fetch(previewUrl({ id, agent, host }), { cache: "no-store" })
      .then((r) => {
        if (!r.ok) throw new Error(`http ${r.status}`);
        return r.json();
      })
      .then((p: Preview) => {
        previewCache.set(cacheKey, p);
        if (alive) setPreview(p);
      })
      .catch(() => {
        if (alive) setFailed(true);
      });
    return () => {
      alive = false;
    };
  }, [id, agent, host, cacheKey]);

  let body;
  if (failed) {
    body = <span className="muted">読み込みに失敗しました</span>;
  } else if (!preview) {
    body = <span className="muted">読み込み中…</span>;
  } else if (!preview.first.length && !preview.last.length) {
    body = <span className="muted">（表示できるやり取りがありません）</span>;
  } else {
    body = (
      <>
        <div className="sec-label">最初</div>
        {preview.first.map((t, i) => (
          <TurnView key={i} t={t} />
        ))}
        {preview.last.length > 0 && (
          <>
            <div className="sec-gap">⋮</div>
            <div className="sec-label">最後</div>
            {preview.last.map((t, i) => (
              <TurnView key={i} t={t} />
            ))}
          </>
        )}
        {preview.count > 0 && <div className="muted">全 {preview.count} メッセージ</div>}
      </>
    );
  }
  return <div className="detail">{body}</div>;
}
