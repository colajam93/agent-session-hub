import type { Agent, Session } from "./types";

type SessionRef = Pick<Session, "id" | "agent" | "host">;

export const agentLabel = (agent: Agent = "claude") => agent === "codex" ? "Codex CLI" : "Claude Code";

export const isWindows = (s: Pick<Session, "host">) => s.host === "windows";

export function sessionKey(s: SessionRef): string {
  if (s.agent === "codex") return `codex:${s.id}`;
  return isWindows(s) ? `win:${s.id}` : s.id;
}

export function previewUrl(s: SessionRef): string {
  const params = new URLSearchParams();
  if (s.agent === "codex") params.set("agent", "codex");
  if (isWindows(s)) params.set("host", "windows");
  const query = params.toString();
  const url = `/api/session/${encodeURIComponent(s.id)}`;
  return query ? `${url}?${query}` : url;
}

export function resumeRequest(s: SessionRef) {
  return {
    id: s.id,
    ...(s.agent === "codex" ? { agent: s.agent } : {}),
    ...(isWindows(s) ? { host: "windows" as const } : {}),
  };
}
