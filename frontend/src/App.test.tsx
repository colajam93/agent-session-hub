import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import App, { REPOS_POLL_MS } from "./App";
import type { Payload, Preview, ReposOut, Session } from "./types";

function sess(id: string, title: string, time: string, live = false): Session {
  return {
    id,
    title,
    live,
    live_count: live ? 1 : 0,
    time,
    expires: "2026-01-01 00:00",
    expire_days: 100,
    messages: 4,
    size: "1.0KB",
    branch: "main",
    model: "opus-4-8",
    tokens: { input: 100, output: 50, cache_read: 0, cache_creation: 0 },
    resume: `cd /p && claude --resume ${id}`,
    search: `${title} ${id} main`,
  };
}

function payload(): Payload {
  return {
    generated: "2025-06-01 00:00:00",
    total: 3,
    cleanup_days: 365,
    can_terminal: false,
    projects: [
      {
        path: "/p/alpha",
        count: 2,
        last: "",
        last_ts: 2,
        search: "",
        sessions: [
          sess("aaaaaaaa-0000-4000-8000-000000000001", "セッションA", "2025-05-02 00:00", true),
          sess("bbbbbbbb-0000-4000-8000-000000000002", "セッションB", "2025-05-01 00:00"),
        ],
      },
    ],
  };
}

const PREVIEW: Preview = {
  first: [{ role: "user", text: "最初の質問" }],
  last: [],
  count: 2,
};

function mockFetch(p: Payload = payload()) {
  return vi.fn(async (url: string | URL | Request, init?: RequestInit) => {
    const u = String(url);
    if (u.startsWith("/api/state") && init?.method === "POST") {
      return { ok: true, json: async () => JSON.parse(String(init.body)) } as Response;
    }
    if (u.startsWith("/api/state")) {
      return { ok: true, json: async () => ({ dismissed: [], later: [] }) } as Response;
    }
    if (u.startsWith("/api/sessions")) {
      return { ok: true, json: async () => JSON.parse(JSON.stringify(p)) } as Response;
    }
    if (u.startsWith("/api/session/")) {
      return { ok: true, json: async () => PREVIEW } as Response;
    }
    throw new Error("unexpected " + u);
  });
}

let fetchMock: ReturnType<typeof mockFetch>;

beforeEach(() => {
  localStorage.clear();
  vi.useFakeTimers();
  fetchMock = mockFetch();
  vi.stubGlobal("fetch", fetchMock);
});

afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.restoreAllMocks();
});

async function renderApp() {
  render(<App />);
  await act(async () => {
    await vi.advanceTimersByTimeAsync(0);
  });
}

it("updates Codex quota without session changes and waits for a new record after reset", async () => {
  vi.setSystemTime(new Date("2026-11-08T00:00:00Z"));
  const p = payload();
  p.codex_usage = {
    recorded_at: Date.now(),
    primary: { used_percent: 20, window_minutes: 300, resets_at: Date.now() / 1000 + 64 },
    secondary: null,
  };
  vi.stubGlobal("fetch", mockFetch(p));
  await renderApp();
  expect(screen.getByText("残り 80%")).toBeTruthy();
  expect(screen.getByText("リセットまで 2分")).toBeTruthy();
  p.codex_usage.primary!.used_percent = 30;
  await act(async () => { await vi.advanceTimersByTimeAsync(4000); });
  expect(screen.getByText("残り 70%")).toBeTruthy();
  expect(screen.getByText("リセットまで 1分")).toBeTruthy();
  await act(async () => { await vi.advanceTimersByTimeAsync(60000); });
  expect(screen.getByText("リセット時刻経過・更新待ち")).toBeTruthy();
  expect(screen.queryByText("残り 70%")).toBeNull();
  delete p.codex_usage;
  await act(async () => { await vi.advanceTimersByTimeAsync(4000); });
  expect(screen.queryByRole("region", { name: "Codex の利用量" })).toBeNull();
});

it("shows Claude and Codex quotas separately", async () => {
  const p = payload();
  const window = (used_percent: number, window_minutes: number) =>
    ({ used_percent, window_minutes, resets_at: Date.now() / 1000 + 3600 });
  p.claude_usage = { recorded_at: Date.now(), primary: window(25, 300), secondary: window(40, 10080) };
  p.codex_usage = { recorded_at: Date.now(), primary: window(10, 300), secondary: null };
  vi.stubGlobal("fetch", mockFetch(p));
  await renderApp();
  const claude = screen.getByRole("region", { name: "Claude の利用量" });
  expect(claude.textContent).toContain("残り 75%");
  expect(claude.textContent).toContain("週間枠残り 60%");
  expect(screen.getByRole("region", { name: "Codex の利用量" }).textContent).toContain("残り 90%");
});

function titles(): string[] {
  return [...document.querySelectorAll(".s-title")].map((el) =>
    [...el.childNodes]
      .filter((n) => n.nodeType === Node.TEXT_NODE)
      .map((n) => n.textContent)
      .join(""),
  );
}

describe("Claude と Codex の混在", () => {
  const id = "cccccccc-0000-4000-8000-000000000099";
  const windows: Session = { ...sess(id, "Windows側", "2026-09-01 00:00"), host: "windows", live: false,
    resume: `cd 'C:\\p'; claude --resume ${id}` };
  async function mixed(existingDismissed = false, sessions?: Session[]) {
    const p = payload();
    p.can_terminal = true;
    p.projects[0].sessions = sessions ?? [
      sess(id, "Claude側", "2026-09-01 00:00"),
      { ...sess(id, "Codex側", "2026-09-01 00:00"), agent: "codex", live: null,
        expires: null, expire_days: null, tokens: null, resume: `codex resume ${id}` },
    ];
    const base = mockFetch(p);
    fetchMock = vi.fn(async (url: string | URL | Request, init?: RequestInit) => {
      const u = String(url);
      if (u === "/api/repos") return { ok: true, json: async () => ({ can_launch: false, repos: [] }) } as Response;
      if (u === "/api/aws-profiles") return { ok: true, json: async () => ({ profiles: [] }) } as Response;
      if (u === "/api/open-terminal") return { ok: true, json: async () => ({ ok: true }) } as Response;
      if (u === "/api/state" && !init?.method && existingDismissed) {
        return { ok: true, json: async () => ({ dismissed: [id], later: [] }) } as Response;
      }
      if (u.startsWith("/api/session/")) {
        const text = u.includes("agent=codex") ? "Codexの会話" : u.includes("host=windows") ? "Windowsの会話" : "Claudeの会話";
        return { ok: true, json: async () => ({ first: [{ role: "user", text }], last: [], count: 1 }) } as Response;
      }
      return base(url, init);
    });
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  }

  it("既存の Claude マークは同じIDの Codex に影響しない", async () => {
    await mixed(true);
    expect(titles()).toEqual(["Codex側"]);
    fireEvent.click(screen.getByText("🕒 後で"));
    expect(JSON.parse(localStorage.getItem("ccs.later")!)).toEqual([`codex:${id}`]);
    expect(JSON.parse(localStorage.getItem("ccs.dismissed")!)).toEqual([id]);
    fireEvent.change(screen.getByLabelText("エージェント"), { target: { value: "claude" } });
    expect(titles()).toEqual([]);
    fireEvent.click(screen.getByText(/🗃 アーカイブのみ/));
    expect(titles()).toEqual(["Claude側"]);
  });

  it("同じIDでもプレビューと再開先を区別する", async () => {
    await mixed();
    const rows = [...document.querySelectorAll<HTMLElement>(".session")];
    for (const row of rows) {
      fireEvent.click(within(row).getByText("▾ 最初と最後のやり取り"));
      fireEvent.click(within(row).getByText("▶ ターミナルで開く"));
    }
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(screen.getByText("Claudeの会話")).toBeTruthy();
    expect(screen.getByText("Codexの会話")).toBeTruthy();
    const bodies = fetchMock.mock.calls.filter(([u]) => u === "/api/open-terminal")
      .map(([, init]) => JSON.parse(String(init?.body)));
    expect(bodies).toEqual([{ id }, { id, agent: "codex" }]);
    expect(fetchMock.mock.calls.filter(([u]) => String(u).startsWith("/api/session/"))
      .map(([u]) => u)).toEqual([`/api/session/${id}`, `/api/session/${id}?agent=codex`]);
    expect(rows[1].querySelector(".badge.live")).toBeNull();
    expect(within(rows[1]).queryByText(/⏳ 期限/)).toBeNull();
  });

  it("Windows のセッションはマーク・プレビュー・再開先を WSL と区別する", async () => {
    await mixed(true, [sess(id, "Claude側", "2026-09-01 00:00"), windows]);
    expect(titles()).toEqual(["Windows側"]);
    const row = document.querySelector<HTMLElement>(".session")!;
    expect(within(row).getByText("🪟 Windows")).toBeTruthy();
    fireEvent.click(within(row).getByText("▾ 最初と最後のやり取り"));
    fireEvent.click(within(row).getByText("▶ ターミナルで開く"));
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(screen.getByText("Windowsの会話")).toBeTruthy();
    expect(fetchMock.mock.calls.filter(([u]) => u === "/api/open-terminal")
      .map(([, init]) => JSON.parse(String(init?.body)))).toEqual([{ id, host: "windows" }]);
    fireEvent.click(within(row).getByText("🕒 後で"));
    expect(JSON.parse(localStorage.getItem("ccs.later")!)).toEqual([`win:${id}`]);
    fireEvent.click(screen.getByText(/🗃 アーカイブのみ/));
    expect(titles()).toEqual(["Claude側"]);
  });

  it("Windows の実行状態を確認できないときだけ不明と出す", async () => {
    await mixed(false, [
      windows,
      { ...windows, id: "cccccccc-0000-4000-8000-000000000098", live: null },
      { ...sess("cccccccc-0000-4000-8000-000000000097", "Codex側", "2026-09-01 00:00"), agent: "codex", live: null },
    ]);
    expect(screen.getAllByText("🪟 Windows")).toHaveLength(1);
    expect(screen.getAllByText("🪟 Windows（実行中か不明）")).toHaveLength(1);
  });
});

describe("分岐（/branch）のバッジ", () => {
  const PARENT = "abcd0001-0000-4000-8000-000000000001";
  const CHILD = "abcd0002-0000-4000-8000-000000000002";

  function forkPayload(withParent = true): Payload {
    const child: Session = {
      ...sess(CHILD, "分岐先セッション", "2025-05-02 00:00"),
      forked_from: { id: PARENT, inherited: 12, branch_point: "2026-01-01 09:00" },
    };
    const sessions = withParent
      ? [child, sess(PARENT, "分岐元セッション", "2025-05-01 00:00")]
      : [child];
    return {
      generated: "2025-06-01 00:00:00",
      total: sessions.length,
      cleanup_days: 365,
      can_terminal: false,
      projects: [
        { path: "/p/alpha", count: sessions.length, last: "", last_ts: 2, search: "", sessions },
      ],
    };
  }

  function forkBadges(): string[] {
    return [...document.querySelectorAll(".badge.fork")].map((e) =>
      (e.textContent ?? "").replace(/\s+/g, " ").trim(),
    );
  }

  async function renderFork(withParent = true) {
    fetchMock = mockFetch(forkPayload(withParent));
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();
  }

  it("分岐先は分岐元の名前・短縮 id・継承数を出し、分岐元は本数を出す", async () => {
    await renderFork();
    expect(forkBadges()).toEqual([
      "⑂ 分岐元セッション (abcd0001) から分岐 · 12 件継承",
      "⑂ 分岐 1 本",
    ]);
  });

  it("分岐元が一覧に無ければ削除済みと出し、リンクにしない", async () => {
    await renderFork(false);
    expect(forkBadges()).toEqual(["⑂ 分岐元 abcd0001 は削除済み"]);
    expect(document.querySelector(".fork-link")).toBeNull();
  });

  it("分岐元のリンクを押すと分岐元のプレビューが開く", async () => {
    await renderFork();
    await act(async () => {
      fireEvent.click(document.querySelector(".fork-link")!);
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(fetchMock.mock.calls.some(([u]) => String(u) === `/api/session/${PARENT}`)).toBe(true);
  });

  it("分岐元がアーカイブ済みならリンクにしない（バッジ自体は残す）", async () => {
    await renderFork();
    fireEvent.click(screen.getAllByText("🗃 アーカイブ")[1]);
    expect(document.querySelector(".fork-link")).toBeNull();
    expect(forkBadges()).toEqual(["⑂ 分岐元セッション (abcd0001) から分岐 · 12 件継承"]);
  });
});

describe("App", () => {
  it("描画: セッションが新しい順に並び stats・LIVE・実行中バッジが出る", async () => {
    await renderApp();
    expect(titles()).toEqual(["セッションA", "セッションB"]);
    expect(screen.getByText("3 sessions · updated 2025-06-01 00:00:00")).toBeTruthy();
    expect(screen.getByText("● LIVE")).toBeTruthy();
    expect(document.querySelector(".badge.live")).toBeTruthy();
  });

  it("並び順トグルで昇順に切り替わり localStorage に保存される（実行中は先頭のまま）", async () => {
    const p = payload();
    p.projects[0].sessions.push(
      sess("cccccccc-0000-4000-8000-000000000003", "セッションC", "2025-04-30 00:00"),
    );
    p.projects[0].count = 3;
    fetchMock = mockFetch(p);
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();
    expect(titles()).toEqual(["セッションA", "セッションB", "セッションC"]);
    fireEvent.click(screen.getByText("🔽 新しい順"));
    expect(titles()).toEqual(["セッションA", "セッションC", "セッションB"]);
    expect(localStorage.getItem("ccs.sortdir")).toBe("asc");
  });

  it("アーカイブ → 一覧から消え、サーバへ POST される", async () => {
    await renderApp();
    fireEvent.click(screen.getAllByText("🗃 アーカイブ")[0]);
    expect(titles()).toEqual(["セッションB"]);
    const post = fetchMock.mock.calls.find(
      ([u, init]) => String(u).startsWith("/api/state") && init?.method === "POST",
    );
    expect(post).toBeTruthy();
    expect(JSON.parse(String(post![1]!.body)).dismissed).toEqual([
      "aaaaaaaa-0000-4000-8000-000000000001",
    ]);
  });

  it("「アーカイブのみ」フィルタで dismiss 済みだけが出る + フィルタは排他", async () => {
    await renderApp();
    fireEvent.click(screen.getAllByText("🗃 アーカイブ")[0]);
    fireEvent.click(screen.getByText(/🗃 アーカイブのみ/));
    expect(titles()).toEqual(["セッションA"]);
    expect(localStorage.getItem("ccs.showhidden")).toBe("1");
    fireEvent.click(screen.getByText(/🟢 実行中のみ/));
    expect(localStorage.getItem("ccs.showhidden")).toBe("0");
    expect(localStorage.getItem("ccs.liveonly")).toBe("1");
    expect(screen.getByText(/↩︎ 実行中解除/)).toBeTruthy();
  });

  it("「後で」はバッジが付き、アーカイブと排他", async () => {
    await renderApp();
    fireEvent.click(screen.getAllByText("🗃 アーカイブ")[0]);
    fireEvent.click(screen.getByText(/🗃 アーカイブのみ/));
    fireEvent.click(screen.getAllByText("🕒 後で")[0]);
    fireEvent.click(screen.getByText(/↩︎ アーカイブ解除/));
    expect(titles()).toEqual(["セッションA", "セッションB"]);
    expect(screen.getByText("🕒 後で ✓")).toBeTruthy();
  });

  it("検索でタイトル・パスを絞り込める", async () => {
    await renderApp();
    const q = screen.getByPlaceholderText(/検索/);
    fireEvent.change(q, { target: { value: "セッションb" } });
    expect(titles()).toEqual(["セッションB"]);
    fireEvent.change(q, { target: { value: "alpha" } });
    expect(titles()).toEqual(["セッションA", "セッションB"]);
  });

  it("プレビューは展開時に 1 回だけ取得され、再展開はキャッシュから出る", async () => {
    await renderApp();
    const countPreviewCalls = () =>
      fetchMock.mock.calls.filter(([u]) => String(u).startsWith("/api/session/")).length;
    fireEvent.click(screen.getAllByText("▾ 最初と最後のやり取り")[0]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByText("最初の質問")).toBeTruthy();
    expect(screen.getByText("全 2 メッセージ")).toBeTruthy();
    expect(countPreviewCalls()).toBe(1);
    fireEvent.click(screen.getByText("▴ 閉じる"));
    fireEvent.click(screen.getAllByText("▾ 最初と最後のやり取り")[0]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByText("最初の質問")).toBeTruthy();
    expect(countPreviewCalls()).toBe(1);
  });

  it("同一 UUID が複数プロジェクトにあってもフィルタ往復で行が増殖しない（key 衝突回帰）", async () => {
    const p = payload();
    const dup = { ...p.projects[0].sessions[1], live: false };
    p.projects.push({
      path: p.projects[0].path,
      count: 1,
      last: "",
      last_ts: 1,
      search: "",
      sessions: [dup],
    });
    p.total = 4;
    fetchMock.mockImplementation(async (url: string | URL | Request) => {
      const u = String(url);
      if (u.startsWith("/api/state")) {
        return { ok: true, json: async () => ({ dismissed: [], later: [] }) } as Response;
      }
      if (u.startsWith("/api/sessions")) {
        return { ok: true, json: async () => p } as Response;
      }
      throw new Error("unexpected " + u);
    });
    await renderApp();
    expect(titles().length).toBe(3);
    fireEvent.click(screen.getAllByText("🗃 アーカイブ")[0]);
    for (let i = 0; i < 3; i++) {
      fireEvent.click(screen.getByText(/🗃 アーカイブのみ/));
      expect(titles().length).toBe(1);
      fireEvent.click(screen.getByText(/↩︎ アーカイブ解除/));
      expect(titles().length).toBe(2);
      expect(screen.queryByText("↩︎ 戻す")).toBeNull();
    }
  });

  const REPOS: ReposOut = {
    can_launch: true,
    repos: [
      { path: "/r/gitlab.com/e/alpha", label: "gitlab.com/e/alpha" },
      { path: "/r/gitlab.com/e/zeta", label: "gitlab.com/e/zeta" },
      { path: "/r/github.com/e/beta", label: "github.com/e/beta" },
    ],
  };

  function mockFetchWithRepos(repos: ReposOut = REPOS, p: Payload = payload()) {
    p.can_terminal = true;
    if (p.projects.length) {
      p.projects[0].path = "/r/gitlab.com/e/alpha";
      p.projects[0].last = "2025-05-02 00:00";
      p.projects[0].last_ts = 1746111600;
    }
    return vi.fn(async (url: string | URL | Request, init?: RequestInit) => {
      const u = String(url);
      if (u.startsWith("/api/state")) {
        return { ok: true, json: async () => ({ dismissed: [], later: [] }) } as Response;
      }
      if (u.startsWith("/api/sessions")) return { ok: true, json: async () => JSON.parse(JSON.stringify(p)) } as Response;
      if (u.startsWith("/api/repos")) return { ok: true, json: async () => repos } as Response;
      if (u.startsWith("/api/launch") && init?.method === "POST") {
        return { ok: true, json: async () => ({ ok: true }) } as Response;
      }
      throw new Error("unexpected " + u);
    });
  }

  const repoCalls = () =>
    fetchMock.mock.calls.filter(([u]) => String(u).startsWith("/api/repos")).length;
  const labels = () => [...document.querySelectorAll(".lp-label")].map((el) => el.textContent);

  async function renderWithRepos(repos?: ReposOut) {
    fetchMock = mockFetchWithRepos(repos);
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  }

  it("can_terminal が true なら開閉ボタン無しで最初からランチャーが出る", async () => {
    await renderWithRepos();
    expect(screen.queryByText("＋ 新規起動")).toBeNull();
    expect(document.querySelector(".launch-side")).toBeTruthy();
    expect(repoCalls()).toBe(1);
  });

  it.each(["claude", "codex"] as const)("%s のみの設定はログがなくても起動ボタンに反映する", async (agent) => {
    const p: Payload = { ...payload(), agent, projects: [], total: 0 };
    fetchMock = mockFetchWithRepos(REPOS, p);
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();
    expect(screen.queryByRole("combobox", { name: "エージェント" })).toBeNull();
    expect(screen.getAllByText(`▶ ${agent}`)).toHaveLength(3);
    expect(screen.queryByText(`▶ ${agent === "claude" ? "codex" : "claude"}`)).toBeNull();
    expect(screen.getAllByText("▶ シェル")).toHaveLength(3);
    fireEvent.click(screen.getAllByText(`▶ ${agent}`)[0]);
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    const call = fetchMock.mock.calls.find(([url]) => url === "/api/launch");
    expect(JSON.parse(String(call?.[1]?.body)).mode).toBe(agent);
  });

  it("空の一覧のままサーバの表示対象が変わっても設定を更新する", async () => {
    const p: Payload = { ...payload(), agent: "claude", projects: [], total: 0 };
    fetchMock = mockFetchWithRepos(REPOS, p);
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();
    p.agent = "codex";
    await act(async () => { await vi.advanceTimersByTimeAsync(4000); });
    expect(screen.queryByText("▶ claude")).toBeNull();
    expect(screen.getAllByText("▶ codex")).toHaveLength(3);
  });

  it("ランチャーと一覧が別カラムに並ぶ", async () => {
    await renderWithRepos();
    expect(document.querySelector(".cols > .launch-side")).toBeTruthy();
    expect(document.querySelector(".cols > .col-main #list")).toBeTruthy();
  });

  it("can_terminal が false ならランチャーを出さず候補も取りに行かない", async () => {
    await renderApp();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(document.querySelector(".launch-side")).toBeNull();
    expect(repoCalls()).toBe(0);
  });

  it("ghq が無ければ左カラム自体を出さない（1 カラムに戻る）", async () => {
    await renderWithRepos({ can_launch: false, repos: [] });
    expect(document.querySelector(".launch-side")).toBeNull();
    expect(labels()).toEqual([]);
    expect(titles()).toEqual(["セッションA", "セッションB"]);
  });

  it("候補は常にラベル昇順で並ぶ（使用歴は並びに効かない）", async () => {
    await renderWithRepos();
    expect(labels()).toEqual([
      "github.com/e/beta",
      "gitlab.com/e/alpha",
      "gitlab.com/e/zeta",
    ]);
    expect(screen.getByText("2025-05-02 00:00")).toBeTruthy();
    expect(screen.getAllByText("未使用").length).toBe(2);
  });

  it("Windows のレポジトリは WSL の同名の次に並び、claude と PowerShell だけを host 付きで起動する", async () => {
    const win = String.raw`C:\r\gitlab.com\e\alpha`;
    await renderWithRepos({
      can_launch: true,
      repos: [...REPOS.repos, { path: win, label: "gitlab.com/e/alpha", host: "windows" }],
    });
    expect(labels()).toEqual(["github.com/e/beta", "gitlab.com/e/alpha", "gitlab.com/e/alpha", "gitlab.com/e/zeta"]);
    const row = [...document.querySelectorAll<HTMLElement>(".lp-row")][2];
    expect(within(row).getByText("🪟 Windows")).toBeTruthy();
    expect(within(row).queryByText("▶ codex")).toBeNull();
    expect(within(row).queryByText("▶ シェル")).toBeNull();
    fireEvent.click(within(row).getByText("▶ PowerShell"));
    fireEvent.click(within(row).getByText("▶ claude"));
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    const bodies = fetchMock.mock.calls.filter(([u]) => u === "/api/launch")
      .map(([, init]) => JSON.parse(String(init?.body)));
    expect(bodies).toEqual([
      { cwd: win, mode: "shell", host: "windows" },
      { cwd: win, mode: "claude", host: "windows" },
    ]);
    const wslRow = [...document.querySelectorAll<HTMLElement>(".lp-row")][1];
    fireEvent.click(within(wslRow).getByText("▶ claude"));
    await act(async () => { await vi.advanceTimersByTimeAsync(0); });
    expect(JSON.parse(String(fetchMock.mock.calls.filter(([u]) => u === "/api/launch").at(-1)?.[1]?.body)))
      .toEqual({ cwd: "/r/gitlab.com/e/alpha", mode: "claude" });
  });

  it("絞り込みで候補が減り、件数が出る", async () => {
    await renderWithRepos();
    expect(screen.getByText("3 件")).toBeTruthy();
    fireEvent.change(screen.getByPlaceholderText(/レポジトリ/), { target: { value: "GITHUB" } });
    expect(labels()).toEqual(["github.com/e/beta"]);
    expect(screen.getByText("3 件中 1")).toBeTruthy();
  });

  it("飛ばし打ちで絞り込め、一致した文字がハイライトされる", async () => {
    await renderWithRepos();
    fireEvent.change(screen.getByPlaceholderText(/レポジトリ/), { target: { value: "ghbeta" } });
    expect(labels()).toEqual(["github.com/e/beta"]);
    const lit = [...document.querySelectorAll(".lp-label mark")].map((el) => el.textContent);
    expect(lit.join("")).toBe("ghbeta");
  });

  it("読み込み時に絞り込み欄を勝手にフォーカスしない（セッション検索を邪魔しない）", async () => {
    await renderWithRepos();
    expect(document.activeElement).toBe(document.body);
  });

  it("claude、codex、シェルで mode を変えて /api/launch へ POST する", async () => {
    await renderWithRepos();
    fireEvent.click(screen.getAllByText("▶ claude")[0]);
    fireEvent.click(screen.getAllByText("▶ シェル")[1]);
    fireEvent.click(screen.getAllByText("▶ codex")[0]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    const bodies = fetchMock.mock.calls
      .filter(([u]) => String(u).startsWith("/api/launch"))
      .map(([, init]) => JSON.parse(String(init!.body)));
    expect(bodies).toEqual([
      { cwd: "/r/github.com/e/beta", mode: "claude" },
      { cwd: "/r/gitlab.com/e/alpha", mode: "shell" },
      { cwd: "/r/github.com/e/beta", mode: "codex" },
    ]);
  });

  it("Esc では閉じない（固定したので閉じる導線を持たない）", async () => {
    await renderWithRepos();
    fireEvent.keyDown(window, { key: "Escape" });
    expect(document.querySelector(".launch-side")).toBeTruthy();
    expect(screen.queryByTitle(/閉じる/)).toBeNull();
  });

  it("候補は REPOS_POLL_MS ごとに取り直す（clone 直後の追加を拾う）", async () => {
    await renderWithRepos();
    expect(repoCalls()).toBe(1);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(REPOS_POLL_MS);
    });
    expect(repoCalls()).toBe(2);
  });

  const PROFILES = ["example-admin", "example-dev-admin"];

  function mockFetchWithAws(profiles: string[] = PROFILES) {
    const base = mockFetchWithRepos();
    return vi.fn(async (url: string | URL | Request, init?: RequestInit) => {
      const u = String(url);
      if (u.startsWith("/api/aws-profiles")) {
        return { ok: true, json: async () => ({ profiles }) } as Response;
      }
      if (u.startsWith("/api/open-terminal") && init?.method === "POST") {
        return { ok: true, json: async () => ({ ok: true }) } as Response;
      }
      return base(url, init);
    });
  }

  async function renderWithAws(profiles?: string[]) {
    fetchMock = mockFetchWithAws(profiles);
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
  }

  const awsSelect = () => document.querySelector("#awsprof") as HTMLSelectElement | null;
  const bodiesFor = (prefix: string) =>
    fetchMock.mock.calls
      .filter(([u]) => String(u).startsWith(prefix))
      .map(([, init]) => JSON.parse(String((init as RequestInit).body)));

  it("プロファイル候補がヘッダーの選択欄に並ぶ（既定は「なし」）", async () => {
    await renderWithAws();
    const sel = awsSelect()!;
    expect([...sel.options].map((o) => o.textContent)).toEqual(["なし", ...PROFILES]);
    expect(sel.value).toBe("");
  });

  it("~/.aws/config が無い（候補 0 件）なら選択欄を出さない", async () => {
    await renderWithAws([]);
    expect(awsSelect()).toBeNull();
  });

  it("can_terminal が false なら候補を取りに行かない", async () => {
    await renderApp();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(fetchMock.mock.calls.filter(([u]) => String(u).startsWith("/api/aws-profiles")).length)
      .toBe(0);
  });

  it("選んだプロファイルが新規起動に乗り、起動後は「なし」へ戻る", async () => {
    await renderWithAws();
    fireEvent.change(awsSelect()!, { target: { value: "example-dev-admin" } });
    fireEvent.click(screen.getAllByText("▶ claude")[0]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(bodiesFor("/api/launch")).toEqual([
      { cwd: "/r/github.com/e/beta", mode: "claude", profile: "example-dev-admin" },
    ]);
    expect(awsSelect()!.value).toBe("");
  });

  it("選んだプロファイルは resume（▶ ターミナルで開く）にも乗る", async () => {
    await renderWithAws();
    fireEvent.change(awsSelect()!, { target: { value: "example-admin" } });
    fireEvent.click(screen.getAllByText("▶ ターミナルで開く")[0]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(bodiesFor("/api/open-terminal")).toEqual([
      { id: "aaaaaaaa-0000-4000-8000-000000000001", profile: "example-admin" },
    ]);
    expect(awsSelect()!.value).toBe("");
  });

  it("未選択なら profile を送らない（従来の起動と同じ body）", async () => {
    await renderWithAws();
    fireEvent.click(screen.getAllByText("▶ ターミナルで開く")[0]);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(bodiesFor("/api/open-terminal")).toEqual([{ id: "aaaaaaaa-0000-4000-8000-000000000001" }]);
  });

  function statusPayload(): Payload {
    const p = payload();
    const s = p.projects[0].sessions;
    s[0].status = "waiting";
    Object.assign(s[1], { live: true, live_count: 1, status: "idle" });
    s.push(sess("cccccccc-0000-4000-8000-000000000003", "セッションC", "2025-04-30 00:00", true));
    s[2].status = "busy";
    s.push(sess("dddddddd-0000-4000-8000-000000000004", "セッションD", "2025-04-29 00:00", true));
    p.projects[0].count = 4;
    return p;
  }

  it("例外状態だけバッジを変える（idle は status 無しと同じ 🟢 実行中）", async () => {
    fetchMock = mockFetch(statusPayload());
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();

    expect(screen.getByText("🔔 応答待ち")).toBeTruthy();
    expect(screen.getByText("⚙️ 作業中")).toBeTruthy();
    expect(screen.getAllByText("🟢 実行中").length).toBe(2);
    expect(screen.queryByText(/入力待ち/)).toBeNull();
  });

  it("抽出フィルタは 3 種に戻る（「入力待ちのみ」は無い）", async () => {
    fetchMock = mockFetch(statusPayload());
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();

    expect(screen.queryByText(/入力待ちのみ/)).toBeNull();
    fireEvent.click(screen.getByText(/🟢 実行中のみ/));
    expect(titles()).toEqual(["セッションA", "セッションB", "セッションC", "セッションD"]);
    expect(localStorage.getItem("ccs.liveonly")).toBe("1");
  });

  it("ポーリングで status だけが変わってもバッジが更新される（署名を分けない）", async () => {
    const p = statusPayload();
    fetchMock = mockFetch(p);
    vi.stubGlobal("fetch", fetchMock);
    await renderApp();
    expect(screen.getByText("🔔 応答待ち")).toBeTruthy();

    p.projects[0].sessions[0].status = "busy";
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4000);
    });

    expect(screen.queryByText("🔔 応答待ち")).toBeNull();
    expect(screen.getAllByText("⚙️ 作業中").length).toBe(2);
  });

  it("ポーリング: projects が変わらなければ再描画されない（署名に generated を含めない）", async () => {
    await renderApp();
    const before = screen.getByText(/sessions · updated/).textContent;
    await act(async () => {
      await vi.advanceTimersByTimeAsync(4000);
    });
    expect(screen.getByText(/sessions · updated/).textContent).toBe(before);
  });
});
