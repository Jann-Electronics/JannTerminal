import { DOCUMENT, Injectable, computed, effect, inject, linkedSignal, signal, untracked } from '@angular/core';
import { ChartsService } from './charts';
import { Panel } from './panel.model';
import { StoreService } from './store';
import { UiService, ViewMode } from './ui';

export interface Gutter { dir: 'col' | 'row'; i: number; at: number; }
export interface GridSizes { cols: number[]; rows: number[]; }
interface GridDims { n: number; cols: number; rows: number; }

const CHART_W_MIN = 20, CHART_W_MAX = 80;

/**
 * Where consoles sit: one at a time or a resizable grid, the console / chart
 * split, and re-fitting terminals and charts after any layout change.
 */
@Injectable({ providedIn: 'root' })
export class LayoutService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private charts = inject(ChartsService);

  /** where the consoles area starts (px from the top): app-level panels cover it from there */
  readonly consolesTop = signal(0);

  // ── Grid: 2 columns; 3 from 5 consoles on if the window is wide enough ──
  readonly dims = computed<GridDims>(() => {
    const n = this.ui.isMobile() || this.ui.viewMode() === 'single' ? 1 : this.store.panels().length;
    const cols = n <= 1 ? 1 : n <= 4 || this.ui.winW() < 1260 ? 2 : 3;
    return { n, cols, rows: Math.ceil(n / cols) };
  });
  private gridKey = computed(() => `gridSizes.${this.dims().cols}x${this.dims().rows}`);

  /** relative sizes (fr) per column / row, per device and layout; a new layout loads its own */
  readonly sizes = linkedSignal<string, GridSizes>({
    source: this.gridKey,
    computation: key => untracked(() => this.loadSizes(key, this.dims())),
  });

  readonly gridStyle = computed(() => {
    const d = this.dims();
    const s = this.sizes();
    const tpl = (a: number[], n: number) => (a.length === n ? a : Array(n).fill(1)).map(f => `minmax(0, ${f}fr)`).join(' ');
    return { 'grid-template-columns': tpl(s.cols, d.cols), 'grid-template-rows': tpl(s.rows, d.rows) };
  });

  /** draggable borders between columns / rows (where they sit, in %) */
  readonly gutters = computed<Gutter[]>(() => {
    const d = this.dims();
    if (d.n <= 1) return [];
    const s = this.sizes();
    const out: Gutter[] = [];
    const pos = (a: number[], i: number) => (a.slice(0, i + 1).reduce((x, y) => x + y, 0) / a.reduce((x, y) => x + y, 0)) * 100;
    for (let i = 0; i < d.cols - 1 && s.cols.length === d.cols; i++) out.push({ dir: 'col', i, at: pos(s.cols, i) });
    for (let i = 0; i < d.rows - 1 && s.rows.length === d.rows; i++) out.push({ dir: 'row', i, at: pos(s.rows, i) });
    return out;
  });

  constructor() {
    // as a CSS variable too: the side columns (port picker, crash report, workspaces) start there
    const root = inject(DOCUMENT).documentElement;
    effect(() => root.style.setProperty('--consoles-top', `${this.consolesTop()}px`));
    this.store.onCreate(p => {
      try {
        const w = parseFloat(localStorage.getItem(this.chartWKey(p)) as string);
        if (w >= CHART_W_MIN && w <= CHART_W_MAX) p.chartW.set(w);
      } catch { /* storage off */ }
    });
  }

  private loadSizes(key: string, d: GridDims): GridSizes {
    let saved: any = null;
    try { saved = JSON.parse(localStorage.getItem(key) || 'null'); } catch { /* storage off */ }
    const ok = (a: any, n: number) => Array.isArray(a) && a.length === n && a.every((x: number) => x > 0);
    // a saved split leaving a column too narrow for its header goes back to equal parts
    const tot = saved && ok(saved.cols, d.cols) ? saved.cols.reduce((x: number, y: number) => x + y, 0) : 0;
    const fits = tot && saved.cols.every((f: number) => (f / tot) * this.ui.winW() >= 410);
    return {
      cols: fits ? saved.cols : Array(d.cols).fill(1),
      rows: saved && ok(saved.rows, d.rows) ? saved.rows : Array(d.rows).fill(1),
    };
  }

  saveSizes(): void {
    try { localStorage.setItem(this.gridKey(), JSON.stringify(this.sizes())); } catch { /* storage off */ }
  }

  /** a gutter moved: the two sizes around it */
  setGutterPair(g: Gutter, a: number, b: number): void {
    this.sizes.update(s => {
      const list = [...(g.dir === 'col' ? s.cols : s.rows)];
      list.splice(g.i, 2, a, b);
      return g.dir === 'col' ? { ...s, cols: list } : { ...s, rows: list };
    });
  }

  resetGridSizes(): void {
    const d = this.dims();
    this.sizes.set({ cols: Array(d.cols).fill(1), rows: Array(d.rows).fill(1) });
    this.saveSizes();
    this.refitAll();
  }

  refitAll(): void {
    this.ui.afterRender(() => this.store.panels().forEach(p => { p.fit?.fit(); this.charts.resizeActiveChart(p); }));
  }

  /** one console changed width inside its cell */
  refit(p: Panel): void {
    this.ui.afterRender(() => { p.fit?.fit(); this.charts.resizeActiveChart(p); });
  }

  setViewMode(m: ViewMode): void {
    this.ui.viewMode.set(m);
    this.refitAll();
  }

  /** select a console (its tab) */
  selectTab(id: number): void {
    const changed = this.ui.activeTab() !== id;
    this.ui.activeTab.set(id);
    this.ui.focusedPanel.set(id);
    if (changed) this.refitAll();
  }

  panelShown(p: Panel): boolean {
    if (this.ui.isMobile() || this.ui.viewMode() === 'single' || this.store.panels().length === 1) return this.ui.activeTab() === p.idx;
    return true;
  }

  // ── Console / chart split (per device and console) ──
  private chartWKey(p: Panel): string { return `chartW.${p.idx}`; }

  clampChartWidth(w: number): number {
    return Math.min(CHART_W_MAX, Math.max(CHART_W_MIN, w));
  }

  setChartWidth(p: Panel, w: number): void {
    p.chartW.set(Math.round(this.clampChartWidth(w) * 10) / 10);
    try { localStorage.setItem(this.chartWKey(p), String(p.chartW())); } catch { /* storage off */ }
    this.ui.afterRender(() => p.fit?.fit());
  }

  /** small windows: console or chart, one at a time */
  setMobileView(p: Panel, v: 'console' | 'chart'): void {
    p.mobileView.set(v);
    this.ui.afterRender(() => {
      if (v === 'console') p.fit?.fit();
      this.charts.resizeActiveChart(p);
    });
  }
}
