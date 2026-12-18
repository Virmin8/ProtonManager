// The app's look (Classic or Flat) and its mode (follow the system, light or dark).
// Kept in localStorage so app.html can apply it before the first paint; app.css does the rest
// from the data-look and data-theme attributes on <html>.

export type Look = "classic" | "flat";
export type Mode = "system" | "light" | "dark";

import { getCurrentWindow } from "@tauri-apps/api/window";

const LOOKS: Look[] = ["classic", "flat"];
const MODES: Mode[] = ["system", "light", "dark"];

const dark = window.matchMedia("(prefers-color-scheme: dark)");

function stored<T extends string>(key: string, ok: T[], fallback: T): T {
  const v = localStorage.getItem(key) as T | null;
  return v && ok.includes(v) ? v : fallback;
}

class Theme {
  look = $state<Look>(stored("pm.look", LOOKS, "classic"));
  mode = $state<Mode>(stored("pm.mode", MODES, "system"));
  /** The system asks for dark (only matters while mode is "system"). */
  systemDark = $state(dark.matches);
  /** A test run's fixed theme (PM_THEME), not saved. */
  private fixed = false;

  constructor() {
    dark.addEventListener("change", (e) => {
      this.systemDark = e.matches;
      this.apply();
    });
  }

  get isDark() {
    return this.mode === "dark" || (this.mode === "system" && this.systemDark);
  }

  set(look: Look, mode: Mode) {
    this.look = look;
    this.mode = mode;
    if (!this.fixed) {
      localStorage.setItem("pm.look", look);
      localStorage.setItem("pm.mode", mode);
    }
    this.apply();
  }

  /** For screenshots: "flat:dark", "classic:light"… without touching the saved choice. */
  useFixed(spec: string) {
    const [l, m] = spec.split(":");
    this.fixed = true;
    this.set(LOOKS.includes(l as Look) ? (l as Look) : this.look, MODES.includes(m as Mode) ? (m as Mode) : this.mode);
  }

  apply() {
    const root = document.documentElement;
    root.dataset.look = this.look;
    root.dataset.theme = this.isDark ? "dark" : "light";
    // GTK draws a few things itself (context menus, the title bar under X11): tell it too.
    // "System" hands the choice back to the desktop, which is also where prefers-color-scheme comes from.
    getCurrentWindow().setTheme(this.mode === "system" ? null : this.mode).catch(() => {});
  }
}

export const theme = new Theme();
