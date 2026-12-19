// Pure logic over a console's state: visibility in ALL, counts, highlight
// rendering, value extraction. No Angular services, no side effects beyond
// the panel's own caches.
import { Filter, Highlight, LineEntry, Panel } from './panel.model';
import { escapeRegex, lineMatches, ruleSig } from './util';

/** Is the line shown in ALL? Hidden if any "hide in ALL" filter matches. */
export function visibleInAll(p: Panel, plainLine: string): boolean {
  for (const f of p.filters()) {
    if (f.hideInAll && lineMatches(plainLine, f)) return false;
  }
  return true;
}

/** Signature of the set of filters hiding lines from ALL */
export function hideSig(p: Panel): string {
  return p.filters().filter(f => f.hideInAll).map(ruleSig).join('\n');
}

/** Should the entry be painted in the console's current tab? */
export function shownInActiveTab(p: Panel, entry: LineEntry): boolean {
  const f = p.activeFilter();
  return f ? lineMatches(entry.plain, f) : visibleInAll(p, entry.plain);
}

/** Lines visible in ALL (cached; kept incrementally by ingestLine). Reactive on uiTick. */
export function allCount(p: Panel): number {
  p.uiTick();
  const sig = hideSig(p);
  if (!sig) return p.lineBuffer.length;
  const counts = p.stats.counts;
  let c = counts['__all'];
  if (!c || c.sig !== sig) {
    let n = 0;
    for (const entry of p.lineBuffer) if (visibleInAll(p, entry.plain)) n++;
    c = counts['__all'] = { sig, n };
  }
  return c.n;
}

/** Cached count per filter (kept incrementally by ingestLine). Reactive on uiTick. */
export function filterCount(p: Panel, f: Filter): number {
  p.uiTick();
  const counts = p.stats.counts;
  const sig = ruleSig(f);
  let c = counts[f.id];
  if (!c || c.sig !== sig) {
    let n = 0;
    for (const entry of p.lineBuffer) if (lineMatches(entry.plain, f)) n++;
    c = counts[f.id] = { sig, n };
  }
  return c.n;
}

/** Lines that arrived while the console was paused. Reactive on uiTick. */
export function pendingCount(p: Panel): number {
  p.uiTick();
  return p.stats.pending;
}

export function filterLabel(pattern: string): string {
  return pattern.length > 14 ? pattern.slice(0, 13) + '…' : pattern;
}

// ── Values for charts: key:number / key=number pairs ──
const AUTO_NUM_RE = /([A-Za-z_]\w*)\s*[:=]\s*(-?\d+(?:\.\d+)?)/g;

/**
 * {name: value} from a (filtered) line. When the filter is a plain word (an
 * ESP_LOG tag, say), parsing starts where it matches: the log prefix
 * (timestamp, level…) would add noise, and the filter text may itself be a
 * key ("Env: Temperature").
 */
export function extractValues(plainLine: string, f: Filter | null): Record<string, number> | null {
  let text = plainLine;
  if (f && f.pattern && !f.regex) {
    const idx = f.caseSensitive
      ? plainLine.indexOf(f.pattern)
      : plainLine.toLowerCase().indexOf(f.pattern.toLowerCase());
    // from the match on: the filter may itself hold a key ("Env: Temperature")
    if (idx !== -1) text = plainLine.slice(idx);
  }
  const out: Record<string, number> = {};
  let m: RegExpExecArray | null;
  AUTO_NUM_RE.lastIndex = 0;
  while ((m = AUTO_NUM_RE.exec(text)) !== null) out[m[1]] = parseFloat(m[2]);
  return Object.keys(out).length ? out : null;
}

// ── Highlight rules ──
// Independent from filters (no tab): pattern + text and/or background color,
// for the whole line or only the matching text. Truecolor ANSI sequences, so
// any color works. First matching "line" rule wins; "match" rules all apply.
function sgr(fg: string | null, bg: string | null): string {
  const rgb = (h: string) => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16)).join(';');
  return (fg ? `\x1b[38;2;${rgb(fg)}m` : '') + (bg ? `\x1b[48;2;${rgb(bg)}m` : '');
}

const hlReCache = new WeakMap<object, { sig: string; re: RegExp | null }>();
function hlRegex(h: Highlight): RegExp | null {
  const sig = ruleSig(h);
  const c = hlReCache.get(h);
  if (c && c.sig === sig) {
    if (c.re) c.re.lastIndex = 0;
    return c.re;
  }
  let re: RegExp | null = null;
  try {
    const src = h.regex ? h.pattern : (h.wholeWord ? '\\b' : '') + escapeRegex(h.pattern) + (h.wholeWord ? '\\b' : '');
    re = new RegExp(src, h.caseSensitive ? 'g' : 'gi');
  } catch { re = null; }
  hlReCache.set(h, { sig, re });
  return re;
}

/** Highlighted text for a line, or null when no rule applies. */
export function highlightLine(p: Panel, plain: string): string | null {
  const rules = p.highlights();
  if (!rules.length) return null;
  const body = plain.replace(/\r?\n$/, '');
  let lineRule: Highlight | null = null;
  const ranges: [number, number, Highlight][] = [];
  for (const h of rules) {
    if (!h.on || !h.pattern || (!h.fg && !h.bg)) continue;
    if (h.scope === 'line') {
      if (!lineRule && lineMatches(body, h)) lineRule = h;
    } else {
      const re = hlRegex(h);
      if (!re) continue;
      let m: RegExpExecArray | null;
      while ((m = re.exec(body)) !== null) {
        if (!m[0]) { re.lastIndex++; continue; }
        ranges.push([m.index, m.index + m[0].length, h]);
      }
    }
  }
  if (!lineRule && !ranges.length) return null;
  const base = lineRule ? sgr(lineRule.fg, lineRule.bg) : '';
  let out = base;
  if (ranges.length) {
    ranges.sort((a, b) => a[0] - b[0]);
    let pos = 0;
    for (const [a, b, h] of ranges) {
      if (a < pos) continue; // overlapping: first one wins
      out += body.slice(pos, a) + sgr(h.fg, h.bg) + body.slice(a, b) + '\x1b[0m' + base;
      pos = b;
    }
    out += body.slice(pos);
  } else {
    out += body;
  }
  // \x1b[K: with a background, paint it to the end of the row
  return out + (lineRule && lineRule.bg ? '\x1b[K' : '') + '\x1b[0m\r\n';
}
