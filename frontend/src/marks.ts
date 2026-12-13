import type { Filter, SortDir } from "./logic";

export const DISMISS_KEY = "ccs.dismissed";
export const LATER_KEY = "ccs.later";
export const HIDDEN_KEY = "ccs.showhidden";
export const LATERONLY_KEY = "ccs.lateronly";
export const LIVEONLY_KEY = "ccs.liveonly";
export const SORT_KEY = "ccs.sortdir";

export interface Marks {
  dismissed: Set<string>;
  later: Set<string>;
}

function readSet(key: string): Set<string> {
  try {
    return new Set(JSON.parse(localStorage.getItem(key) || "[]"));
  } catch {
    return new Set();
  }
}

export function loadLocalMarks(): Marks {
  return { dismissed: readSet(DISMISS_KEY), later: readSet(LATER_KEY) };
}

export async function loadServerMarks(): Promise<Marks | null> {
  try {
    const r = await fetch("/api/state", { cache: "no-store" });
    if (!r.ok) return null;
    const s = await r.json();
    const marks: Marks = {
      dismissed: new Set(s.dismissed || []),
      later: new Set(s.later || []),
    };
    saveLocal(marks);
    return marks;
  } catch {
    return null;
  }
}

function saveLocal(marks: Marks) {
  localStorage.setItem(DISMISS_KEY, JSON.stringify([...marks.dismissed]));
  localStorage.setItem(LATER_KEY, JSON.stringify([...marks.later]));
}

export function persistMarks(marks: Marks) {
  saveLocal(marks);
  fetch("/api/state", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ dismissed: [...marks.dismissed], later: [...marks.later] }),
  }).catch(() => {
  });
}

export function toggleLater(marks: Marks, id: string): Marks {
  const dismissed = new Set(marks.dismissed);
  const later = new Set(marks.later);
  if (later.has(id)) {
    later.delete(id);
  } else {
    later.add(id);
    dismissed.delete(id);
  }
  return { dismissed, later };
}

export function dismiss(marks: Marks, id: string): Marks {
  const dismissed = new Set(marks.dismissed);
  const later = new Set(marks.later);
  dismissed.add(id);
  later.delete(id);
  return { dismissed, later };
}

export function restore(marks: Marks, id: string): Marks {
  const dismissed = new Set(marks.dismissed);
  dismissed.delete(id);
  return { dismissed, later: marks.later };
}

export function loadFilter(): Filter {
  if (localStorage.getItem(HIDDEN_KEY) === "1") return "hidden";
  if (localStorage.getItem(LATERONLY_KEY) === "1") return "later";
  if (localStorage.getItem(LIVEONLY_KEY) === "1") return "live";
  return null;
}

export function saveFilter(filter: Filter) {
  localStorage.setItem(HIDDEN_KEY, filter === "hidden" ? "1" : "0");
  localStorage.setItem(LATERONLY_KEY, filter === "later" ? "1" : "0");
  localStorage.setItem(LIVEONLY_KEY, filter === "live" ? "1" : "0");
}

export function loadSortDir(): SortDir {
  return localStorage.getItem(SORT_KEY) === "asc" ? "asc" : "desc";
}

export function saveSortDir(dir: SortDir) {
  localStorage.setItem(SORT_KEY, dir);
}
