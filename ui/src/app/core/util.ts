// Pure helpers shared by every service (no Angular, no state).

// ── Text ──
export function stripAnsi(str: string): string {
  return str.replace(/\x1B\[[0-9;]*[mGKHF]/g, '');
}

export function nowTs(t = Date.now()): string {
  const d = new Date(t);
  return d.toTimeString().slice(0, 8) + '.' + String(d.getMilliseconds()).padStart(3, '0');
}

export function escapeRegex(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

/** File-name safe text (also used for log / CSV / PNG names). */
export function safeName(t: string): string {
  return String(t).replace(/[^\w.-]+/g, '_').replace(/^[_.]+|[_.]+$/g, '');
}

export const pad2 = (n: number) => String(n).padStart(2, '0');

/** 20261008-174512 */
export function fileStamp(d = new Date()): string {
  return `${d.getFullYear()}${pad2(d.getMonth() + 1)}${pad2(d.getDate())}-${pad2(d.getHours())}${pad2(d.getMinutes())}${pad2(d.getSeconds())}`;
}

/** 2026-10-08 17:45:12 */
export function humanStamp(d = new Date()): string {
  return `${d.getFullYear()}-${pad2(d.getMonth() + 1)}-${pad2(d.getDate())} ${pad2(d.getHours())}:${pad2(d.getMinutes())}:${pad2(d.getSeconds())}`;
}

// ── Pattern rules (filters, highlights, CSV recordings share the shape) ──
export interface MatchRule {
  pattern: string;
  regex?: boolean;
  caseSensitive?: boolean;
  wholeWord?: boolean;
}

export function ruleSig(f: MatchRule): string {
  return `${f.regex ? 1 : 0}${f.wholeWord ? 1 : 0}${f.caseSensitive ? 1 : 0}${f.pattern}`;
}

// Compiled RegExp per rule, rebuilt only when the rule changes
// (compiling it for every line was a hot spot under heavy streams).
const reCache = new WeakMap<object, { sig: string; re: RegExp | null }>();
function ruleRegex(f: MatchRule): RegExp | null {
  const sig = ruleSig(f);
  const c = reCache.get(f);
  if (c && c.sig === sig) return c.re;
  const src = f.regex ? f.pattern : `\\b${escapeRegex(f.pattern)}\\b`;
  let re: RegExp | null = null;
  try { re = new RegExp(src, f.caseSensitive ? '' : 'i'); } catch { re = null; }
  reCache.set(f, { sig, re });
  return re;
}

/** Does the (plain, no ANSI) line match the rule? An invalid regex matches nothing. */
export function lineMatches(plainLine: string, f: MatchRule | null): boolean {
  if (!f || !f.pattern) return true;
  try {
    if (f.regex || f.wholeWord) {
      const re = ruleRegex(f);
      return re ? re.test(plainLine) : false;
    }
    const hay = f.caseSensitive ? plainLine : plainLine.toLowerCase();
    const needle = f.caseSensitive ? f.pattern : f.pattern.toLowerCase();
    return hay.includes(needle);
  } catch {
    return false;
  }
}

// ── Number / time formatting ──
export function fmtNum(v: number | null | undefined): string {
  if (v == null || !Number.isFinite(v)) return '—';
  const a = Math.abs(v);
  if (a !== 0 && (a < 0.001 || a >= 1e6)) return v.toExponential(2);
  return Number(v.toPrecision(a >= 1000 ? 6 : 4)).toString();
}

export function fmtDt(s: number): string {
  const a = Math.abs(s);
  return a < 1 ? `${(s * 1000).toFixed(1)} ms` : `${s.toFixed(3)} s`;
}

export function fmtRate(r: { lps: number; bps: number }): string {
  const b = r.bps;
  const bs = b >= 1024 * 1024 ? (b / 1048576).toFixed(1) + ' MB/s' : b >= 1024 ? (b / 1024).toFixed(1) + ' kB/s' : b + ' B/s';
  return `${r.lps} l/s · ${bs}`;
}

/** Fast → Hz; slow (<1 Hz) → period in seconds; no data → "—". */
export function fmtSampleRate(hz: number): string {
  if (!hz || !Number.isFinite(hz) || hz <= 0) return '— Hz';
  if (hz >= 1) return (hz >= 100 ? Math.round(hz) : hz.toFixed(1)) + ' Hz';
  return '1 / ' + (1 / hz).toFixed(1) + ' s';
}

/** A flash size: "20 KB", "6.25 MB" (1024 based, like the partition tables) */
export function fmtBytes(n: number): string {
  if (n >= 1048576) return `${Number((n / 1048576).toFixed(2))} MB`;
  if (n >= 1024) return `${Number((n / 1024).toFixed(1))} KB`;
  return `${n} B`;
}

/** A flash address: 0x9000 */
export function fmtAddr(n: number): string {
  return '0x' + n.toString(16);
}

export function plural(x: number, unit: string): string {
  return `${x} ${unit}${x === 1 ? '' : 's'}`;
}

// ── Browser helpers ──
export async function copyText(text: string): Promise<void> {
  try {
    await navigator.clipboard.writeText(text);
  } catch {
    // Fallback for non-secure contexts where the Clipboard API is off
    const ta = document.createElement('textarea');
    ta.value = text;
    ta.style.position = 'fixed';
    ta.style.opacity = '0';
    document.body.appendChild(ta);
    ta.select();
    try { document.execCommand('copy'); } catch { /* nothing else to try */ }
    document.body.removeChild(ta);
  }
}

/** Save a file through the browser (download). */
export function downloadBlob(name: string, blob: Blob): void {
  const url = URL.createObjectURL(blob);
  downloadUrl(name, url);
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function downloadUrl(name: string, url: string): void {
  const a = document.createElement('a');
  a.href = url;
  a.download = name;
  document.body.appendChild(a);
  a.click();
  a.remove();
}

/** Read a picked file as text. */
export function readFileText(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result));
    r.onerror = () => reject(r.error);
    r.readAsText(file);
  });
}
