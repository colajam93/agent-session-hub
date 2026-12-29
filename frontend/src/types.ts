export interface Tokens {
  input: number;
  output: number;
  cache_read: number;
  cache_creation: number;
}

export interface ForkedFrom {
  id: string;
  inherited: number;
  branch_point: string;
}

export type SessionStatus = "idle" | "waiting" | "busy";
export type Agent = "claude" | "codex";
export type Host = "wsl" | "windows";

export interface Session {
  id: string;
  agent?: Agent;
  host?: Host;
  title: string;
  live: boolean | null;
  live_count: number;
  status?: SessionStatus;
  time: string;
  expires: string | null;
  expire_days: number | null;
  messages: number;
  size: string;
  branch: string;
  model: string;
  tokens: Tokens | null;
  resume: string;
  search: string;
  forked_from?: ForkedFrom;
}

export interface Project {
  path: string;
  count: number;
  last: string;
  last_ts: number;
  search: string;
  sessions: Session[];
}

export interface RateWindow {
  used_percent: number;
  window_minutes: number;
  resets_at: number;
}

export interface Usage {
  recorded_at: number;
  primary: RateWindow | null;
  secondary: RateWindow | null;
}

export interface Payload {
  claude_usage?: Usage;
  codex_usage?: Usage;
  agent?: Agent;
  generated: string;
  total: number;
  cleanup_days: number;
  can_terminal: boolean;
  projects: Project[];
}

export interface Repo {
  path: string;
  label: string;
  host?: Host;
}

export interface ReposOut {
  can_launch: boolean;
  repos: Repo[];
}

export type LaunchMode = Agent | "shell";

export interface AwsProfilesOut {
  profiles: string[];
}

export interface Turn {
  role: "user" | "assistant";
  text: string;
}

export interface Preview {
  first: Turn[];
  last: Turn[];
  count: number;
}
