import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  DISMISS_KEY,
  dismiss,
  LATER_KEY,
  loadFilter,
  loadLocalMarks,
  loadServerMarks,
  persistMarks,
  restore,
  saveFilter,
  toggleLater,
  type Marks,
} from "./marks";

function marksOf(dismissed: string[], later: string[]): Marks {
  return { dismissed: new Set(dismissed), later: new Set(later) };
}

beforeEach(() => localStorage.clear());
afterEach(() => vi.restoreAllMocks());

describe("排他規則", () => {
  it("later を付けると dismissed が外れる", () => {
    const next = toggleLater(marksOf(["a"], []), "a");
    expect([...next.dismissed]).toEqual([]);
    expect([...next.later]).toEqual(["a"]);
  });
  it("later は再クリックで外れる", () => {
    const next = toggleLater(marksOf([], ["a"]), "a");
    expect([...next.later]).toEqual([]);
  });
  it("dismiss すると later が外れる", () => {
    const next = dismiss(marksOf([], ["a"]), "a");
    expect([...next.dismissed]).toEqual(["a"]);
    expect([...next.later]).toEqual([]);
  });
  it("restore は dismissed だけ外す", () => {
    const next = restore(marksOf(["a"], ["b"]), "a");
    expect([...next.dismissed]).toEqual([]);
    expect([...next.later]).toEqual(["b"]);
  });
});

describe("persistMarks", () => {
  it("localStorage（控え）とサーバ POST の両方へ書く", () => {
    const fetchMock = vi.fn().mockResolvedValue({ ok: true });
    vi.stubGlobal("fetch", fetchMock);
    persistMarks(marksOf(["d1"], ["l1"]));
    expect(JSON.parse(localStorage.getItem(DISMISS_KEY)!)).toEqual(["d1"]);
    expect(JSON.parse(localStorage.getItem(LATER_KEY)!)).toEqual(["l1"]);
    expect(fetchMock).toHaveBeenCalledWith(
      "/api/state",
      expect.objectContaining({
        method: "POST",
        body: JSON.stringify({ dismissed: ["d1"], later: ["l1"] }),
      }),
    );
  });
});

describe("loadServerMarks", () => {
  it("サーバから復元し localStorage 控えも更新する", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn().mockResolvedValue({
        ok: true,
        json: async () => ({ dismissed: ["x"], later: ["y"] }),
      }),
    );
    const marks = await loadServerMarks();
    expect([...marks!.dismissed]).toEqual(["x"]);
    expect([...marks!.later]).toEqual(["y"]);
    expect(JSON.parse(localStorage.getItem(DISMISS_KEY)!)).toEqual(["x"]);
  });
  it("fetch 失敗時は null（呼び出し側が localStorage の控えを使う）", async () => {
    vi.stubGlobal("fetch", vi.fn().mockRejectedValue(new Error("offline")));
    localStorage.setItem(DISMISS_KEY, JSON.stringify(["cached"]));
    expect(await loadServerMarks()).toBeNull();
    expect([...loadLocalMarks().dismissed]).toEqual(["cached"]);
  });
});

describe("フィルタの localStorage 互換（3 キー個別・現行と同一キー）", () => {
  it("保存と復元がラウンドトリップする", () => {
    saveFilter("later");
    expect(localStorage.getItem("ccs.lateronly")).toBe("1");
    expect(localStorage.getItem("ccs.showhidden")).toBe("0");
    expect(loadFilter()).toBe("later");
    saveFilter(null);
    expect(loadFilter()).toBeNull();
  });
  it("現行 UI が残した値を引き継げる", () => {
    localStorage.setItem("ccs.showhidden", "1");
    expect(loadFilter()).toBe("hidden");
  });
});
