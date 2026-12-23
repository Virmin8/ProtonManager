import { afterEach, describe, expect, it, vi } from "vitest";
import { ago, bytes, date, playtime } from "./format";

describe("bytes", () => {
  it("shows GB from 1 GiB", () => expect(bytes(3.25 * 2 ** 30)).toBe("3.3 GB"));
  it("shows MB below that, never 0", () => {
    expect(bytes(840 * 2 ** 20)).toBe("840 MB");
    expect(bytes(10)).toBe("1 MB");
  });
});

describe("playtime", () => {
  it("is empty for none", () => expect(playtime(0)).toBe(""));
  it("rounds to minutes, at least one", () => {
    expect(playtime(20)).toBe("1 min");
    expect(playtime(45 * 60)).toBe("45 min");
  });
  it("never shows 60 minutes", () => {
    expect(playtime(2 * 3600 - 10)).toBe("2 h");
    expect(playtime(12 * 3600 + 5 * 60)).toBe("12 h 5 min");
  });
});

describe("date", () => {
  it("is empty when missing or unreadable", () => {
    expect(date(null)).toBe("");
    expect(date(0)).toBe("");
    expect(date("not a date")).toBe("");
  });
  it("reads unix seconds and ISO times alike", () => {
    expect(date(1_798_000_000)).toBe(date(new Date(1_798_000_000_000).toISOString()));
  });
});

describe("ago", () => {
  afterEach(() => vi.useRealTimers());
  const at = (secsAgo: number) => {
    vi.useFakeTimers();
    vi.setSystemTime(1_800_000_000_000);
    return ago(1_800_000_000 - secsAgo);
  };
  it("counts up from just now", () => {
    expect(at(30)).toBe("just now");
    expect(at(25 * 60)).toBe("25 min ago");
    expect(at(3 * 3600)).toBe("3 h ago");
    expect(at(30 * 3600)).toBe("yesterday");
    expect(at(4 * 86400)).toBe("4 days ago");
  });
  it("gives the date after a month", () => expect(at(40 * 86400)).toBe(date(1_800_000_000 - 40 * 86400)));
});
