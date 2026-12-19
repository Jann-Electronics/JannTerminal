import { Injectable, effect, inject } from '@angular/core';
import { ITheme, Terminal } from '@xterm/xterm';
import { FitAddon } from '@xterm/addon-fit';
import { SearchAddon } from '@xterm/addon-search';
import { LineEntry, Panel } from './panel.model';
import { highlightLine, shownInActiveTab } from './panel-logic';
import { StoreService } from './store';
import { UiService } from './ui';
import { copyText, nowTs, stripAnsi } from './util';

export const TERM_THEMES: Record<string, ITheme> = {
  dark: {
    background: '#00080a', foreground: '#d6f5f0', cursor: '#00e5cc', selectionBackground: '#0d3a37',
    black: '#5f7272',       // "black" as a grey: readable on the dark bg
    red: '#ff2d55', green: '#00e5cc', yellow: '#ffb020', blue: '#0087ff', magenta: '#cc66ff', cyan: '#00d4d4',
    white: '#d6f5f0', brightBlack: '#7f9494', brightRed: '#ff6680', brightGreen: '#4cf0dd', brightYellow: '#ffc840',
    brightBlue: '#33aaff', brightMagenta: '#dd88ff', brightCyan: '#33e0e0', brightWhite: '#eafffb',
  },
  // Light theme: grey console with white text, so the lines stand out from
  // the white UI around it; vivid colors on top.
  light: {
    background: '#aab4bc', foreground: '#ffffff', cursor: '#008576', selectionBackground: '#a9c9c5',
    black: '#000000', red: '#c8102e', green: '#007a6c', yellow: '#9a5b00', blue: '#1d4ed8', magenta: '#8a2be2',
    cyan: '#006f80', white: '#ffffff', brightBlack: '#4a5a66', brightRed: '#e11d48', brightGreen: '#00a08d',
    brightYellow: '#b86e00', brightBlue: '#2563eb', brightMagenta: '#9b4dff', brightCyan: '#0089a0', brightWhite: '#ffffff',
  },
};

const TS_PREFIX_COLOR = '\x1b[38;5;240m';   // fixed dark gray (never stripped)
const TS_RESET = '\x1b[0m';
const FONT_MIN = 8, FONT_MAX = 28;
// Search highlight colors: readable on both console backgrounds
const SEARCH_DECOR = {
  matchBackground: '#6b5300',
  matchOverviewRuler: '#ffb020',
  activeMatchBackground: '#d97706',
  activeMatchColorOverviewRuler: '#ff6a00',
};

/** The xterm.js console of each panel: painting, font size, search, touch selection. */
@Injectable({ providedIn: 'root' })
export class TerminalService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  /** panel idx -> the user chose a font size (kept across window resizes) */
  private fontCustom: Record<number, boolean> = {};
  private fontToastT: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    this.store.onDispose(p => { if (p.term) { try { p.term.dispose(); } catch { /* gone */ } } });
    window.addEventListener('resize', () => {
      for (const p of this.store.panels()) { this.refreshFontSize(p); p.fit?.fit(); }
    });
    // the scrollback follows the server's lines per console
    effect(() => {
      const n = this.store.bufferMax();
      for (const p of this.store.panels()) if (p.term && p.term.options.scrollback !== n) p.term.options.scrollback = n;
    });
  }

  themeColors(): ITheme {
    return TERM_THEMES[this.ui.theme()] || TERM_THEMES['dark'];
  }

  /** Build the terminal of one console once its DOM exists. */
  async initPanel(p: Panel, el: HTMLElement): Promise<void> {
    if (p.term) return;
    const term = new Terminal({
      theme: this.themeColors(),
      fontFamily: "'Share Tech Mono', monospace",
      fontSize: this.loadFontSize(p),
      lineHeight: 1.4,
      scrollback: this.store.bufferMax(),
      convertEol: true,
      cursorBlink: false,
      disableStdin: true,
      rightClickSelectsWord: true,
      allowProposedApi: true,   // search addon: match highlights + result count
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    const sa = new SearchAddon();
    term.loadAddon(sa);
    sa.onDidChangeResults(({ resultIndex, resultCount }) => {
      p.search.index.set(resultIndex);
      p.search.count.set(resultCount);
    });
    p.searchAddon = sa;
    term.open(el);
    fit.fit();
    this.makeReadOnly(el, term);
    // Ctrl + wheel over the console: font size (instead of page zoom)
    el.addEventListener('wheel', e => {
      if (!e.ctrlKey) return;
      e.preventDefault();
      this.setFontSize(p, p.fontSize() + (e.deltaY < 0 ? 1 : -1));
    }, { passive: false });

    term.attachCustomKeyEventHandler(e => {
      if (e.type !== 'keydown') return true;
      const ctrlOrMeta = e.ctrlKey || e.metaKey;
      // leave Ctrl+F / F3 to the app's console search
      if ((ctrlOrMeta && e.key.toLowerCase() === 'f') || e.key === 'F3') return false;
      if (ctrlOrMeta && (e.key === 'c' || e.key === 'C') && term.hasSelection()) {
        const sel = term.getSelection();
        if (sel) {
          copyText(sel);
          this.ui.showToast('Copied');
        }
        e.preventDefault();
        return false;
      }
      if (ctrlOrMeta && (e.key === 'v' || e.key === 'V')) return false;
      return true;
    });
    p.term = term;
    p.fit = fit;

    // Manual scroll (wheel / scrollbar / finger): away from the bottom turns
    // auto-scroll OFF, back at the bottom turns it ON.
    const viewport = el.querySelector<HTMLElement>('.xterm-viewport');
    viewport?.addEventListener('scroll', () => {
      const atBottom = viewport.scrollHeight - viewport.scrollTop - viewport.clientHeight <= 4;
      p.autoScroll.set(atBottom);
    }, { passive: true });
    // what arrived before the terminal existed
    this.renderActiveConsole(p);
    // second fit after the full render, in case the box had no size yet
    await new Promise(r => setTimeout(r, 50));
    fit.fit();
  }

  // ── Painting ──
  private writeToTerm(p: Panel, line: string, withTs: boolean, tsValue: string | null, keepAnsi = false): void {
    const term = p.term;
    if (!term) return;
    const ansi = p.ansi() || keepAnsi;
    if (withTs && p.showTs()) {
      const ts = `${TS_PREFIX_COLOR}${tsValue ?? nowTs()} │${TS_RESET} `;
      const parts = (ansi ? line : stripAnsi(line)).split('\n');
      for (let i = 0; i < parts.length; i++) {
        const isLast = i === parts.length - 1;
        if (isLast && parts[i] === '') break;
        term.write(ts + parts[i] + (isLast ? '' : '\r\n'));
      }
    } else {
      term.write(ansi ? line : stripAnsi(line));
    }
  }

  /** Time column: clock (entry.ts) or Δ since the previous line in this tab. */
  private lineStamp(p: Panel, entry: LineEntry): string {
    if (!p.showTs() || !p.tsDelta()) return entry.ts;
    const st = p.stats;
    const d = st.lastPaintT && entry.t ? entry.t - st.lastPaintT : 0;
    st.lastPaintT = entry.t || st.lastPaintT;
    const txt = d < 10000 ? `+${d}ms` : `+${(d / 1000).toFixed(1)}s`;
    return txt.padStart(12);
  }

  /** Write a buffer entry (respects time column, ANSI and highlight rules). */
  paintLine(p: Panel, entry: LineEntry): void {
    const ts = this.lineStamp(p, entry);
    const hl = highlightLine(p, entry.plain);
    if (hl) {
      this.writeToTerm(p, hl, true, ts, true);   // keep our colors even with ANSI off
      return;
    }
    this.writeToTerm(p, entry.raw, true, ts);
  }

  /** Full repaint of the console for the active tab / filter. */
  renderActiveConsole(p: Panel): void {
    if (!p.term) return;
    p.term.clear();
    p.stats.lastPaintT = 0;   // Δt restarts with the repaint
    for (const entry of p.lineBuffer) {
      if (shownInActiveTab(p, entry)) this.paintLine(p, entry);
    }
    // search open: re-run once xterm has parsed the new content
    if (p.search.open() && p.search.term()) p.term.write('', () => this.runSearch(p));
  }

  applyTheme(): void {
    for (const p of this.store.panels()) if (p.term) p.term.options.theme = this.themeColors();
  }

  // ── Font size (per console, per device) ──
  defaultFontSize(): number { return this.ui.isMobile() ? 11 : 13; }
  private fontKey(p: Panel): string { return `fontSize.${p.idx}`; }

  loadFontSize(p: Panel): number {
    let v = 0;
    try { v = parseInt(localStorage.getItem(this.fontKey(p)) as string, 10); } catch { /* storage off */ }
    this.fontCustom[p.idx] = v >= FONT_MIN && v <= FONT_MAX;
    p.fontSize.set(this.fontCustom[p.idx] ? v : this.defaultFontSize());
    return p.fontSize();
  }

  private applyFontSize(p: Panel): void {
    if (p.term && p.term.options.fontSize !== p.fontSize()) {
      p.term.options.fontSize = p.fontSize();
      p.fit?.fit();
    }
  }

  /** window resized: a custom size stays; otherwise follow the default */
  refreshFontSize(p: Panel): void {
    if (!this.fontCustom[p.idx]) p.fontSize.set(this.defaultFontSize());
    this.applyFontSize(p);
  }

  private fontToast(p: Panel, text: string): void {
    clearTimeout(this.fontToastT);
    this.fontToastT = setTimeout(() => this.ui.showToast(`${text} — ${p.name()}`), 150);
  }

  /** A−, A+, wheel: a size the user chose, kept from now on */
  setFontSize(p: Panel, size: number): void {
    const v = Math.min(FONT_MAX, Math.max(FONT_MIN, Math.round(size)));
    p.fontSize.set(v);
    this.fontCustom[p.idx] = true;
    this.applyFontSize(p);
    try { localStorage.setItem(this.fontKey(p), String(v)); } catch { /* storage off */ }
    this.fontToast(p, `Font ${v}px`);
  }

  /** the size button / Ctrl+0: back to the device default */
  resetFontSize(p: Panel): void {
    this.fontCustom[p.idx] = false;
    try { localStorage.removeItem(this.fontKey(p)); } catch { /* storage off */ }
    p.fontSize.set(this.defaultFontSize());
    this.applyFontSize(p);
    this.fontToast(p, `Font ${p.fontSize()}px (default)`);
  }

  // ── Search ──
  private searchOpts(p: Panel) {
    const s = p.search;
    return {
      caseSensitive: s.caseSensitive(),
      wholeWord: s.wholeWord() && !s.regex(),
      regex: s.regex(),
      incremental: false,
      decorations: SEARCH_DECOR,
    };
  }

  openSearch(p: Panel): void {
    p.search.open.set(true);
    p.search.focusReq.update(n => n + 1);
    if (p.search.term()) this.runSearch(p);
  }

  closeSearch(p: Panel): void {
    p.search.open.set(false);
    p.search.index.set(-1);
    p.search.count.set(0);
    p.searchAddon?.clearDecorations();
    if (p.term) { p.term.clearSelection(); p.term.scrollToBottom(); }
  }

  toggleSearch(p: Panel): void {
    if (p.search.open()) this.closeSearch(p); else this.openSearch(p);
  }

  /** typing: newest match first */
  runSearch(p: Panel): void {
    const sa = p.searchAddon;
    if (!sa) return;
    const term = p.search.term();
    if (!term) {
      sa.clearDecorations();
      p.search.index.set(-1);
      p.search.count.set(0);
      p.term?.clearSelection();
      return;
    }
    try { sa.findPrevious(term, this.searchOpts(p)); } catch { p.search.count.set(0); }
  }

  searchStep(p: Panel, dir: number): void {
    const sa = p.searchAddon;
    const term = p.search.term();
    if (!sa || !term) return;
    try {
      if (dir > 0) sa.findNext(term, this.searchOpts(p));
      else sa.findPrevious(term, this.searchOpts(p));
    } catch { /* invalid regex */ }
  }

  // ── Read-only console with touch selection ──
  // No caret, no on-screen keyboard. Touch: press and hold (~0.5 s) selects
  // the line under the finger; without lifting, drag to extend the selection
  // (the console scrolls at the edges); lifting copies it.
  private makeReadOnly(el: HTMLElement, term: Terminal): void {
    const ta = el.querySelector<HTMLTextAreaElement>('.xterm-helper-textarea');
    if (ta) {
      ta.readOnly = true;
      ta.setAttribute('inputmode', 'none');
    }
    term.write('\x1b[?25l');   // hide the cursor (DECTCEM)

    let holdT: ReturnType<typeof setTimeout> | undefined;
    let scrollT: ReturnType<typeof setTimeout> | 0 = 0;
    let start: number[] | null = null, lastY = 0;
    let sel: { aStart: number[]; aEnd: number[]; cur: number[]; x: number } | null = null;
    const screenRect = () => el.querySelector<HTMLElement>('.xterm-screen')!.getBoundingClientRect();
    const cellAt = (x: number, y: number) => {
      const r = screenRect();
      const cw = r.width / term.cols, ch = r.height / term.rows;
      const col = Math.min(term.cols - 1, Math.max(0, Math.floor((x - r.left) / cw)));
      const vRow = Math.min(term.rows - 1, Math.max(0, Math.floor((y - r.top) / ch)));
      return [col, term.buffer.active.viewportY + vRow];
    };
    const before = (a: number[], b: number[]) => a[1] < b[1] || (a[1] === b[1] && a[0] <= b[0]);
    const paint = () => {
      const { aStart, aEnd, cur } = sel!;
      const [from, to] = before(aStart, cur) ? [aStart, before(cur, aEnd) ? aEnd : cur] : [cur, aEnd];
      term.select(from[0], from[1], (to[1] - from[1]) * term.cols + (to[0] - from[0]) + 1);
    };
    const edgeScroll = () => {
      scrollT = 0;
      if (!sel) return;
      const r = screenRect();
      const ch = r.height / term.rows;
      const dir = lastY < r.top + ch ? -1 : lastY > r.bottom - ch ? 1 : 0;
      if (dir) {
        term.scrollLines(dir);
        sel.cur = cellAt(sel.x, lastY);
        paint();
        scrollT = setTimeout(edgeScroll, 60);
      }
    };
    el.addEventListener('touchstart', e => {
      if (e.touches.length !== 1) { clearTimeout(holdT); return; }
      const tc = e.touches[0];
      start = [tc.clientX, tc.clientY];
      sel = null;
      clearTimeout(holdT);
      holdT = setTimeout(() => {
        const line = this.lineAt(term, cellAt(start![0], start![1])[1]);
        if (!line) return;
        sel = { aStart: [0, line.row], aEnd: [term.cols - 1, line.end], cur: [0, line.row], x: start![0] };
        term.selectLines(line.row, line.end);
        navigator.vibrate?.(15);
      }, 550);
    }, { passive: true });
    // capture + not passive: while selecting, the drag must not reach xterm's
    // own touch scrolling (the text would move under the finger)
    el.addEventListener('touchmove', e => {
      const tc = e.touches[0];
      if (!sel) {
        if (start && Math.hypot(tc.clientX - start[0], tc.clientY - start[1]) > 10) clearTimeout(holdT);
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      lastY = tc.clientY;
      sel.x = tc.clientX;
      sel.cur = cellAt(tc.clientX, tc.clientY);
      paint();
      if (!scrollT) scrollT = setTimeout(edgeScroll, 120);
    }, { passive: false, capture: true });
    const finish = () => {
      clearTimeout(holdT);
      if (scrollT) clearTimeout(scrollT);
      scrollT = 0;
      if (!sel) return;
      const pos = term.getSelectionPosition();
      const text = term.getSelection().replace(/[ \t]+$/gm, '').trimEnd();
      sel = null;
      if (!text) return;
      copyText(text);
      const n = text.split('\n').length;
      this.ui.showToast(n > 1 ? `Copied ${n} lines` : 'Line copied');
      // lifting the finger (emulated click) clears xterm's selection: restore it
      if (pos) {
        const len = (pos.end.y - pos.start.y) * term.cols + (pos.end.x - pos.start.x);
        setTimeout(() => term.select(pos.start.x, pos.start.y, len), 350);
      }
    };
    el.addEventListener('touchend', finish);
    el.addEventListener('touchcancel', finish);
  }

  /** the logical line (joining wrapped rows) containing a buffer row */
  private lineAt(term: Terminal, row: number): { row: number; end: number } | null {
    const buf = term.buffer.active;
    if (!buf.getLine(row)) return null;
    while (row > 0 && buf.getLine(row)!.isWrapped) row--;
    let end = row;
    while (buf.getLine(end + 1) && buf.getLine(end + 1)!.isWrapped) end++;
    return { row, end };
  }
}
