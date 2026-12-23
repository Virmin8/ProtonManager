import { describe, expect, it } from "vitest";
import { capOf, withCap } from "./fpscap";

describe("capOf", () => {
  it("is null without the variable or a limit", () => {
    expect(capOf([])).toBeNull();
    expect(capOf([["MANGOHUD_CONFIG", "read_cfg,no_display"]])).toBeNull();
  });
  it("reads the limit", () => {
    expect(capOf([["MANGOHUD_CONFIG", "read_cfg, fps_limit = 60"]])).toBe(60);
    expect(capOf([["MANGOHUD_CONFIG", "fps_limit=0"]])).toBe(0);
  });
});

describe("withCap", () => {
  it("adds read_cfg to a new variable so MangoHud.conf still applies", () => expect(withCap(undefined, 90)).toBe("read_cfg,fps_limit=90"));
  it("replaces the limit and keeps the game's other options", () => expect(withCap("no_display,fps_limit=60", 144)).toBe("no_display,fps_limit=144"));
  it("removes the variable when only what it added is left", () => {
    expect(withCap("read_cfg,fps_limit=60", null)).toBeNull();
    expect(withCap(undefined, null)).toBeNull();
  });
});
