import { describe, expect, it } from "vitest";
import {
  expireClass,
  filterRepos,
  flattenSorted,
  forkBadge,
  forkCounts,
  sessionIndex,
  fuzzyMatch,
  fmtNum,
  markCounts,
  markHide,
  rankRepos,
  searchHide,
  timeCmp,
} from "./logic";
import type { Payload, Project, Repo, Session } from "./types";

function sess(over: Partial<Session>): Session {
  return {
    id: "x",
    title: "t",
    live: false,
    live_count: 0,
    time: "2025-01-01 00:00",
    expires: "2026-01-01 00:00",
    expire_days: 100,
    messages: 1,
    size: "1B",
    branch: "",
    model: "",
    tokens: { input: 0, output: 0, cache_read: 0, cache_creation: 0 },
    resume: "claude --resume x",
    search: "t x",
    ...over,
  };
}

describe("forkCounts / forkBadge", () => {
  const PARENT = "abcd0001-0000-4000-8000-000000000001";
  const parent = () => sess({ id: PARENT, title: "分岐元セッション" });
  const child = (id: string, title: string) =>
    sess({
      id,
      title,
      forked_from: { id: PARENT, inherited: 12, branch_point: "2026-01-01 09:00" },
    });
  const proj = (sessions: Session[]): Project[] => [
    { path: "/p", count: sessions.length, last: "", last_ts: 1, search: "", sessions },
  ];

  it("分岐元 id ごとに分岐先の本数を数える", () => {
    const projects = proj([parent(), child("c1", "分岐先セッション"), child("c2", "別のセッション")]);
    expect(forkCounts(projects).get(PARENT)).toBe(2);
    expect(forkCounts(projects).get("c1")).toBeUndefined();
  });

  it("分岐元が一覧にあれば名前と短縮 id を返し、飛べる", () => {
    const projects = proj([parent(), child("c1", "分岐先セッション")]);
    const b = forkBadge(child("c1", "分岐先セッション"), sessionIndex(projects), new Set());
    expect(b).toEqual({
      name: "分岐元セッション",
      short: "abcd0001",
      inherited: 12,
      branchPoint: "2026-01-01 09:00",
      linkable: true,
    });
  });

  it("分岐元が一覧に無ければ名前は null（削除済み）で飛べない", () => {
    const b = forkBadge(child("c1", "x"), sessionIndex(proj([child("c1", "x")])), new Set());
    expect(b?.name).toBeNull();
    expect(b?.short).toBe("abcd0001");
    expect(b?.linkable).toBe(false);
  });

  it("分岐元がアーカイブ済みなら飛べない（索引はフィルタ前の全件から作る）", () => {
    const projects = proj([parent(), child("c1", "x")]);
    const b = forkBadge(child("c1", "x"), sessionIndex(projects), new Set([PARENT]));
    expect(b?.name).toBe("分岐元セッション");
    expect(b?.linkable).toBe(false);
  });

  it("分岐していないセッションには何も出さない", () => {
    expect(forkBadge(parent(), sessionIndex(proj([parent()])), new Set())).toBeNull();
  });
});

describe("timeCmp", () => {
  it("desc = 新しい順（既定）", () => {
    const rows = ["2025-01-02 00:00", "2025-01-03 00:00", "2025-01-01 00:00"];
    rows.sort((a, b) => timeCmp(a, b, "desc"));
    expect(rows).toEqual(["2025-01-03 00:00", "2025-01-02 00:00", "2025-01-01 00:00"]);
  });
  it("asc = 古い順", () => {
    const rows = ["2025-01-02 00:00", "2025-01-01 00:00"];
    rows.sort((a, b) => timeCmp(a, b, "asc"));
    expect(rows).toEqual(["2025-01-01 00:00", "2025-01-02 00:00"]);
  });
});

describe("flattenSorted", () => {
  function proj(path: string, sessions: Session[]): Project {
    return { path, count: sessions.length, last: "", last_ts: 0, search: "", sessions };
  }

  it("プロジェクトを跨いで平坦化し時刻順に並べる（各行にパスが付く）", () => {
    const projects: Project[] = [
      proj("/a", [sess({ id: "s1", time: "2025-01-01 00:00" })]),
      proj("/b", [sess({ id: "s2", time: "2025-06-01 00:00" })]),
    ];
    const rows = flattenSorted(projects, "desc");
    expect(rows.map((r) => r.s.id)).toEqual(["s2", "s1"]);
    expect(rows.map((r) => r.path)).toEqual(["/b", "/a"]);
  });

  it("実行中は時刻より優先して先頭（新しい非実行中を押し下げる）", () => {
    const projects = [
      proj("/a", [sess({ id: "new", time: "2025-06-01 00:00" })]),
      proj("/b", [sess({ id: "old-live", time: "2025-01-01 00:00", live: true })]),
    ];
    expect(flattenSorted(projects, "desc").map((r) => r.s.id)).toEqual(["old-live", "new"]);
  });

  it("古い順でも実行中は先頭（群の中はそれぞれ時刻順）", () => {
    const projects = [
      proj("/a", [
        sess({ id: "live-new", time: "2025-06-02 00:00", live: true }),
        sess({ id: "live-old", time: "2025-06-01 00:00", live: true }),
      ]),
      proj("/b", [
        sess({ id: "dead-new", time: "2025-05-02 00:00" }),
        sess({ id: "dead-old", time: "2025-05-01 00:00" }),
      ]),
    ];
    expect(flattenSorted(projects, "desc").map((r) => r.s.id)).toEqual([
      "live-new",
      "live-old",
      "dead-new",
      "dead-old",
    ]);
    expect(flattenSorted(projects, "asc").map((r) => r.s.id)).toEqual([
      "live-old",
      "live-new",
      "dead-old",
      "dead-new",
    ]);
  });
});

describe("markHide（3 フィルタは排他・アーカイブは各抽出からも除外）", () => {
  const base = { isDismissed: false, isLater: false, isLive: false };
  it("既定: アーカイブだけ隠す", () => {
    expect(markHide({ ...base, filter: null })).toBe(false);
    expect(markHide({ ...base, isDismissed: true, filter: null })).toBe(true);
    expect(markHide({ ...base, isLater: true, filter: null })).toBe(false);
    expect(markHide({ ...base, isLive: true, filter: null })).toBe(false);
  });
  it("アーカイブのみ: dismiss 済みだけ残す", () => {
    expect(markHide({ ...base, isDismissed: true, filter: "hidden" })).toBe(false);
    expect(markHide({ ...base, filter: "hidden" })).toBe(true);
  });
  it("後でのみ: later だけ残す（dismiss は除外）", () => {
    expect(markHide({ ...base, isLater: true, filter: "later" })).toBe(false);
    expect(markHide({ ...base, filter: "later" })).toBe(true);
    expect(markHide({ ...base, isLater: true, isDismissed: true, filter: "later" })).toBe(true);
  });
  it("実行中のみ: live だけ残す（dismiss は除外）", () => {
    expect(markHide({ ...base, isLive: true, filter: "live" })).toBe(false);
    expect(markHide({ ...base, filter: "live" })).toBe(true);
    expect(markHide({ ...base, isLive: true, isDismissed: true, filter: "live" })).toBe(true);
  });
});

describe("searchHide", () => {
  it("search フィールド + パスに対する部分一致（空語は隠さない）", () => {
    const s = sess({ search: "新名 abc-id main" });
    expect(searchHide(s, "/home/x", "")).toBe(false);
    expect(searchHide(s, "/home/x", "新名")).toBe(false);
    expect(searchHide(s, "/home/x", "home")).toBe(false);
    expect(searchHide(s, "/home/x", "zzz")).toBe(true);
  });
});

describe("fmtNum", () => {
  it("現行の桁区切り仕様（999 / 1.0k / 10k / 1.5M）", () => {
    expect(fmtNum(0)).toBe("0");
    expect(fmtNum(999)).toBe("999");
    expect(fmtNum(1000)).toBe("1.0k");
    expect(fmtNum(9999)).toBe("10.0k");
    expect(fmtNum(10000)).toBe("10k");
    expect(fmtNum(1_500_000)).toBe("1.5M");
  });
});

describe("expireClass", () => {
  it("7 日以下 urgent / 30 日以下 soon / それ以外 exp（負も urgent）", () => {
    expect(expireClass(-5)).toBe("exp urgent");
    expect(expireClass(7)).toBe("exp urgent");
    expect(expireClass(8)).toBe("exp soon");
    expect(expireClass(30)).toBe("exp soon");
    expect(expireClass(31)).toBe("exp");
  });
});

describe("rankRepos（新規起動の候補の並び）", () => {
  function proj(path: string, last: string, last_ts: number): Project {
    return { path, count: 1, last, last_ts, search: "", sessions: [] };
  }
  const repos: Repo[] = [
    { path: "/r/gitlab.com/e/zebra", label: "gitlab.com/e/zebra" },
    { path: "/r/github.com/a/apple", label: "github.com/a/apple" },
    { path: "/r/gitlab.com/e/old", label: "gitlab.com/e/old" },
    { path: "/r/gitlab.com/e/new", label: "gitlab.com/e/new" },
  ];

  it("常にラベル昇順（使用歴は並びに効かない）", () => {
    const rows = rankRepos(repos, [
      proj("/r/gitlab.com/e/old", "2025-01-01 00:00", 100),
      proj("/r/gitlab.com/e/new", "2026-07-29 12:00", 900),
    ]);
    expect(rows.map((r) => r.label)).toEqual([
      "github.com/a/apple",
      "gitlab.com/e/new",
      "gitlab.com/e/old",
      "gitlab.com/e/zebra",
    ]);
  });

  it("大文字小文字は無視して並べる", () => {
    const rows = rankRepos(
      [
        { path: "/r/gitlab.com/e/c-example", label: "gitlab.com/e/c-example" },
        { path: "/r/gitlab.com/e/B/example-api", label: "gitlab.com/e/B/example-api" },
        { path: "/r/gitlab.com/e/a-example", label: "gitlab.com/e/a-example" },
      ],
      [],
    );
    expect(rows.map((r) => r.label)).toEqual([
      "gitlab.com/e/a-example",
      "gitlab.com/e/B/example-api",
      "gitlab.com/e/c-example",
    ]);
  });

  it("最終使用時刻はバッジ表示用に持つ（未使用は空）", () => {
    const rows = rankRepos(repos, [proj("/r/gitlab.com/e/new", "2026-07-29 12:00", 900)]);
    expect(rows.map((r) => r.last)).toEqual(["", "2026-07-29 12:00", "", ""]);
  });

  it("同じ表示パスのプロジェクトが複数あるときは新しい方を採る", () => {
    const rows = rankRepos([repos[0]], [
      proj("/r/gitlab.com/e/zebra", "2025-01-01 00:00", 100),
      proj("/r/gitlab.com/e/zebra", "2026-07-29 12:00", 900),
    ]);
    expect(rows[0].last).toBe("2026-07-29 12:00");
  });
});

describe("fuzzyMatch（fzf 風の部分列マッチ）", () => {
  const hit = (text: string, q: string) => fuzzyMatch(text, q)?.hit ?? null;

  it("順番どおりに出てくれば飛び飛びでも当たる", () => {
    expect(hit("example-api", "exapi")).toEqual([0, 1, 8, 9, 10]);
    expect(hit("example-api", "apiex")).toBeNull();
    expect(hit("example-api", "xyz")).toBeNull();
  });

  it("区切り直後と連続一致を優先して当てる（貪欲に前から掴まない）", () => {
    expect(hit("example-example-api", "api")).toEqual([16, 17, 18]);
    expect(hit("example-foo/example-foo-app", "foo")).toEqual([8, 9, 10]);
  });

  it("大文字小文字は無視する（ハイライト位置は元の文字列基準）", () => {
    expect(hit("github.com/Foo/foo", "FOO")).toEqual([11, 12, 13]);
  });

  it("空語はスコア 0・ハイライトなしで当たり扱い", () => {
    expect(fuzzyMatch("anything", "")).toEqual({ score: 0, hit: [] });
  });

  it("空白は AND 区切り（語順は問わない・ハイライトは両方）", () => {
    expect(hit("example/proxy-api-core", "example prox")).toEqual([0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11]);
    expect(hit("example/proxy-api-core", "prox example")).toEqual([0, 1, 2, 3, 4, 5, 6, 8, 9, 10, 11]);
    expect(hit("example/example-docs", "example zzz")).toBeNull();
  });

  it("区切り直後に揃う候補の方がスコアが高い", () => {
    const a = fuzzyMatch("example-api", "ea")!.score;
    const b = fuzzyMatch("xebxxxaxx", "ea")!.score;
    expect(a).toBeGreaterThan(b);
  });
});

describe("filterRepos", () => {
  const rows = rankRepos(
    [
      { path: "/r/gitlab.com/example/example-api", label: "gitlab.com/example/example-api" },
      { path: "/r/github.com/Foo/foo", label: "github.com/Foo/foo" },
    ],
    [],
  );
  it("ラベルへの部分列マッチ（大文字小文字を無視）・空語は全件で元の順", () => {
    expect(filterRepos(rows, "").map((r) => r.label)).toEqual(rows.map((r) => r.label));
    expect(filterRepos(rows, "example").map((r) => r.label)).toEqual([
      "gitlab.com/example/example-api",
    ]);
    expect(filterRepos(rows, "FOO").map((r) => r.label)).toEqual(["github.com/Foo/foo"]);
    expect(filterRepos(rows, "zzz")).toEqual([]);
  });

  it("ハイライト位置をラベル上の添字で返す", () => {
    const [r] = filterRepos(rows, "foo");
    expect(r.hit.map((i) => r.label[i]).join("")).toBe("Foo");
  });

  it("同点なら一致開始が早い方を上に置く", () => {
    const rows2 = rankRepos(
      [
        { path: "/r/a/archive/misc/old_batch_example", label: "a/archive/misc/old_batch_example" },
        { path: "/r/a/example/example-core", label: "a/example/example-core" },
        { path: "/r/a/example/example-infra", label: "a/example/example-infra" },
      ],
      [],
    );
    expect(filterRepos(rows2, "example").map((r) => r.label)).toEqual([
      "a/example/example-core",
      "a/example/example-infra",
      "a/archive/misc/old_batch_example",
    ]);
  });

  it("スコア順に並べ替え、同点は元の順（ラベル昇順）を保つ", () => {
    const base = rankRepos(
      [
        { path: "/r/a/ex-web", label: "a/ex-web" },
        { path: "/r/a/sample-example", label: "a/sample-example" },
        { path: "/r/a/ex-docs", label: "a/ex-docs" },
      ],
      [],
    );
    expect(filterRepos(base, "ex").map((r) => r.label)).toEqual([
      "a/ex-docs",
      "a/ex-web",
      "a/sample-example",
    ]);
  });
});

describe("markCounts", () => {
  it("フィルタと無関係に全セッションから数える", () => {
    const payload: Payload = {
      generated: "",
      total: 3,
      cleanup_days: 365,
      can_terminal: false,
      projects: [
        {
          path: "/a",
          count: 3,
          last: "",
          last_ts: 0,
          search: "",
          sessions: [sess({ id: "s1", live: true }), sess({ id: "s2" }), sess({ id: "s3" })],
        },
      ],
    };
    const { dn, ln, vn } = markCounts(payload, new Set(["s2"]), new Set(["s3"]));
    expect({ dn, ln, vn }).toEqual({ dn: 1, ln: 1, vn: 1 });
  });

  it("実行中は status に関わらず数える", () => {
    const payload: Payload = {
      generated: "",
      total: 3,
      cleanup_days: 365,
      can_terminal: false,
      projects: [
        {
          path: "/a",
          count: 3,
          last: "",
          last_ts: 0,
          search: "",
          sessions: [
            sess({ id: "s1", live: true, status: "idle" }),
            sess({ id: "s2", live: true, status: "waiting" }),
            sess({ id: "s3", live: true, status: "busy" }),
          ],
        },
      ],
    };
    expect(markCounts(payload, new Set(), new Set()).vn).toBe(3);
  });
});
