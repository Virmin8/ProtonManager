// A small renderer for GitHub release notes: headings, lists, quotes, code, bold and italics.
// Everything is HTML-escaped first, so notes can't inject markup. Links show as their text only:
// the notes are read in the app, nothing opens a browser.

const esc = (s: string) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");

function link(text: string, _url: string): string {
  return `<span class="ref">${text}</span>`;
}

function inline(s: string): string {
  // code spans first, kept out of the other rules
  const code: string[] = [];
  s = s.replace(/`([^`]+)`/g, (_, c) => `\u0000${code.push(c) - 1}\u0000`);
  s = s
    .replace(/!\[([^\]]*)\]\(([^)\s]+)[^)]*\)/g, (_, alt, url) => link(alt ? `[image: ${alt}]` : "[image]", url))
    .replace(/\[([^\]]+)\]\(([^)\s]+)[^)]*\)/g, (_, text, url) => link(text, url))
    .replace(/(^|[\s(])(https?:\/\/[^\s<)]+)/g, (_, pre, url) => pre + link(url, url))
    .replace(/\*\*([^*]+)\*\*|__([^_]+)__/g, (_, a, b) => `<strong>${a ?? b}</strong>`)
    .replace(/(^|[^*\w])\*([^*\s][^*]*)\*/g, (_, pre, t) => `${pre}<em>${t}</em>`)
    .replace(/~~([^~]+)~~/g, "<del>$1</del>");
  return s.replace(/\u0000(\d+)\u0000/g, (_, i) => `<code>${code[Number(i)]}</code>`);
}

export function markdown(src: string): string {
  // GitHub notes sometimes carry raw HTML comments and <details> blocks: drop the tags, keep the text
  return render(esc(src.replace(/<!--[\s\S]*?-->/g, "").replace(/<\/?(details|summary|br|p|div)[^>]*>/gi, "\n")).split(/\r?\n/));
}

const ALERTS: Record<string, string> = { NOTE: "Note", TIP: "Tip", IMPORTANT: "Important", WARNING: "Warning", CAUTION: "Caution" };

/** Renders lines that are already HTML-escaped. */
function render(lines: string[]): string {
  const out: string[] = [];
  let quote: string[] | null = null;
  let para: string[] = [];
  let list: "ul" | "ol" | null = null;
  let fence: string[] | null = null;
  const flush = () => {
    if (para.length) out.push(`<p>${inline(para.join(" "))}</p>`);
    para = [];
  };
  const close = () => {
    if (list) out.push(`</${list}>`);
    list = null;
  };
  const endQuote = () => {
    if (!quote) return;
    // GitHub alerts: "> [!IMPORTANT]" heads the quote
    const alert = /^\s*\[!(\w+)\]\s*$/.exec(quote[0] ?? "");
    const kind = alert && ALERTS[alert[1].toUpperCase()] ? alert[1].toLowerCase() : "";
    if (kind) quote.shift();
    out.push(`<blockquote${kind ? ` class="alert ${kind}"` : ""}>${kind ? `<strong>${ALERTS[kind.toUpperCase()]}</strong>` : ""}${render(quote)}</blockquote>`);
    quote = null;
  };
  for (const line of lines) {
    if (/^\s*&gt;/.test(line) && !fence) {
      flush();
      close();
      (quote ??= []).push(line.replace(/^\s*&gt;\s?/, ""));
      continue;
    }
    endQuote();
    if (fence) {
      if (/^\s*```/.test(line)) {
        out.push(`<pre>${fence.join("\n")}</pre>`);
        fence = null;
      } else fence.push(line);
      continue;
    }
    if (/^\s*```/.test(line)) {
      flush();
      close();
      fence = [];
      continue;
    }
    const h = /^\s*(#{1,6})\s+(.*?)\s*#*\s*$/.exec(line);
    const li = /^(\s*)[-*+]\s+(.*)$/.exec(line);
    const oli = /^(\s*)\d+[.)]\s+(.*)$/.exec(line);
    if (h) {
      flush();
      close();
      const n = Math.min(h[1].length + 2, 6); // inside the dialog the top level is h3
      out.push(`<h${n}>${inline(h[2])}</h${n}>`);
    } else if (/^\s*([-*_])(\s*\1){2,}\s*$/.test(line)) {
      flush();
      close();
      out.push("<hr>");
    } else if (li || oli) {
      flush();
      const kind = li ? "ul" : "ol";
      if (list !== kind) {
        close();
        out.push(`<${kind}>`);
        list = kind;
      }
      const m = (li ?? oli)!;
      out.push(`<li${m[1].length >= 2 ? ' class="sub"' : ""}>${inline(m[2])}</li>`);
    } else if (!line.trim()) {
      flush();
      close();
    } else if (list && /^\s{2,}/.test(line)) {
      // a wrapped list item
      out[out.length - 1] = out[out.length - 1].replace(/<\/li>$/, ` ${inline(line.trim())}</li>`);
    } else {
      close();
      para.push(line.trim());
    }
  }
  if (fence) out.push(`<pre>${fence.join("\n")}</pre>`);
  endQuote();
  flush();
  close();
  return out.join("\n");
}
