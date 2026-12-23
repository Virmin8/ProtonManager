import { describe, expect, it } from "vitest";
import { markdown } from "./markdown";

describe("markdown", () => {
  it("escapes HTML so notes cannot inject markup", () => {
    const out = markdown('<img src=x onerror="alert(1)">');
    expect(out).not.toContain("<img");
    expect(out).toContain("&lt;img");
  });
  it("shows links as their text only", () => {
    const out = markdown("[site](https://example.com) and https://example.org");
    expect(out).not.toContain("href");
    expect(out).toContain('<span class="ref">site</span>');
  });
  it("renders headings, lists, code and alerts", () => {
    const out = markdown("## Fixes\n- **one** `x<y`\n- two\n\n> [!WARNING]\n> careful");
    expect(out).toContain("<h4>Fixes</h4>");
    expect(out).toContain("<li><strong>one</strong> <code>x&lt;y</code></li>");
    expect(out).toContain('<blockquote class="alert warning"><strong>Warning</strong>');
  });
});
