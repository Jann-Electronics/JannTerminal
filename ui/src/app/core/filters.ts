import { Injectable, inject } from '@angular/core';
import { ChartState } from './chart.model';
import { ChartsService } from './charts';
import { Filter, Panel } from './panel.model';
import { filterLabel } from './panel-logic';
import { SetupSyncService } from './setup-sync';
import { StoreService } from './store';
import { TerminalService } from './terminal';
import { UiService } from './ui';
import { plural } from './util';

/** Filters = sub-consoles (tabs) of a console, each with its own chart. */
@Injectable({ providedIn: 'root' })
export class FiltersService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private terminal = inject(TerminalService);
  private charts = inject(ChartsService);
  private sync = inject(SetupSyncService);
  private uid = 0;

  constructor() {
    this.store.onCreate(p => this.load(p));
    this.sync.register({
      key: 'filters', label: 'Text filters (tabs, charts, hide in ALL)', order: 10,
      count: p => plural(p.filters().length, 'filter'),
      countData: d => plural(d.length, 'filter'),
      get: p => this.toData(p),
      set: (p, d) => {
        const active = p.activeFilter();
        for (const f of p.filters()) this.charts.destroy(f.chart);
        const list = this.fromData(d);
        p.filters.set(list);
        // stay on the same tab if it still exists (matched by its pattern)
        const keep = active ? list.find(f => f.pattern === active.pattern) : null;
        p.activeFilterId.set(keep ? keep.id : null);
        for (const f of list) if (f.chart.on()) this.charts.reseed(p, f);
        this.persist(p);
        this.terminal.renderActiveConsole(p);
        if (keep && keep.chart.on()) this.charts.mount(p, keep);
      },
    });
  }

  // ── Data (localStorage, presets and sync share the format) ──
  toData(p: Panel): any[] {
    return p.filters().map(f => ({
      label: f.label,
      pattern: f.pattern,
      regex: f.regex,
      caseSensitive: f.caseSensitive,
      wholeWord: f.wholeWord,
      hideInAll: !!f.hideInAll,
      chartOn: f.chart.on(),
      chartMaxPoints: f.chart.maxPoints() || 200,
      chartAutoScale: f.chart.autoScale(),
      chartYMin: f.chart.yMin(),
      chartYMax: f.chart.yMax(),
      chartHidden: { ...f.chart.hidden() },
    }));
  }

  fromData(data: any[]): Filter[] {
    return data.map(d => {
      const chart = new ChartState({
        maxPoints: d.chartMaxPoints || 200, autoScale: d.chartAutoScale !== false,
        yMin: d.chartYMin ?? null, yMax: d.chartYMax ?? null, hidden: d.chartHidden || {},
      });
      chart.on.set(!!d.chartOn);   // mounts when its tab is selected
      const pattern = String(d.pattern || '');
      return {
        id: ++this.uid,
        label: d.label || filterLabel(pattern),
        pattern,
        regex: !!d.regex,
        caseSensitive: !!d.caseSensitive,
        wholeWord: !!d.wholeWord,
        hideInAll: !!d.hideInAll,
        chart,
      };
    });
  }

  private key(p: Panel): string { return `smartConsole.filters.${p.idx}`; }

  persist(p: Panel): void {
    try { localStorage.setItem(this.key(p), JSON.stringify(this.toData(p))); } catch { /* storage off */ }
    this.sync.push(p, 'filters');
  }

  private load(p: Panel): void {
    try {
      const data = JSON.parse(localStorage.getItem(this.key(p)) || 'null');
      if (Array.isArray(data)) p.filters.set(this.fromData(data));
    } catch { /* corrupt json */ }
  }

  /** replace a filter (filters are immutable: same id, same chart) */
  private replace(p: Panel, f: Filter, changes: Partial<Filter>): Filter {
    const next = { ...f, ...changes };
    p.filters.update(list => list.map(x => (x.id === f.id ? next : x)));
    return next;
  }

  private refit(p: Panel): void {
    this.ui.afterRender(() => { p.fit?.fit(); this.charts.resizeActiveChart(p); });
  }

  // ── Tabs ──
  select(p: Panel, filterId: number | null): void {
    if (p.activeFilterId() === filterId) { this.refit(p); return; }
    p.activeFilterId.set(filterId);
    this.terminal.renderActiveConsole(p);
    const f = p.activeFilter();
    if (f && f.chart.on()) this.charts.mount(p, f);
    this.refit(p);
  }

  toggleHideInAll(p: Panel, f: Filter): void {
    this.replace(p, f, { hideInAll: !f.hideInAll });
    if (p.activeFilterId() == null) this.terminal.renderActiveConsole(p);
    this.persist(p);
  }

  // ── Form ──
  startNew(p: Panel): void {
    p.editingFilterId.set(null);
    p.newFilter.reset();
    p.showFilterForm.set(true);
  }

  startEdit(p: Panel, f: Filter): void {
    p.editingFilterId.set(f.id);
    p.newFilter.reset(f);
    p.showFilterForm.set(true);
  }

  closeForm(p: Panel): void {
    p.showFilterForm.set(false);
    p.editingFilterId.set(null);
  }

  /** OK / SAVE: creates a filter or applies the changes to the edited one */
  submit(p: Panel): void {
    const nf = p.newFilter;
    const pattern = nf.pattern().trim();
    if (!pattern) return;
    const rule = {
      pattern,
      label: filterLabel(pattern),
      regex: nf.regex(),
      caseSensitive: nf.caseSensitive(),
      wholeWord: nf.wholeWord(),
      hideInAll: nf.hideInAll(),
    };
    const editing = p.editingFilterId();
    if (editing != null) {
      const old = p.filters().find(x => x.id === editing);
      if (old) {
        const f = this.replace(p, old, rule);
        // criterion changed: repaint (what it hides / colors may have changed) and re-seed its chart
        this.terminal.renderActiveConsole(p);
        if (f.chart.on()) {
          this.charts.reseed(p, f);
          if (p.activeFilterId() === f.id) this.charts.mount(p, f);
        }
      }
      this.closeForm(p);
      this.persist(p);
      return;
    }
    const f: Filter = { id: ++this.uid, ...rule, chart: new ChartState() };
    p.filters.update(list => [...list, f]);
    this.closeForm(p);
    this.persist(p);
    this.select(p, f.id);   // jump to the new sub-console
  }

  remove(p: Panel, id: number): void {
    const f = p.filters().find(x => x.id === id);
    if (!f) return;
    this.charts.destroy(f.chart);
    p.filters.update(list => list.filter(x => x.id !== id));
    this.persist(p);
    if (p.activeFilterId() === id) this.select(p, null);
    else if (p.activeFilterId() == null && f.hideInAll) this.terminal.renderActiveConsole(p);   // its lines come back
  }

  // ── Chart switches that persist ──
  toggleChart(p: Panel, f: Filter): void {
    const ch = f.chart;
    ch.on.update(v => !v);
    if (ch.on()) {
      p.mobileView.set('chart');
      this.charts.reseed(p, f);
      if (p.activeFilterId() !== f.id) this.select(p, f.id);
      this.charts.mount(p, f);
    } else {
      this.charts.destroy(ch);
      p.chartExpanded.set(false);
      this.ui.afterRender(() => p.fit?.fit());
    }
    this.persist(p);
  }

  setAutoScale(p: Panel, f: Filter, auto: boolean): void {
    const ch = f.chart;
    ch.autoScale.set(auto);
    // switching to manual: pre-fill min / max with the current range
    if (!auto && (ch.yMin() == null || ch.yMax() == null)) {
      const ys = this.charts.currentYRange(ch);
      if (ys) { ch.yMin.set(ys[0]); ch.yMax.set(ys[1]); }
    }
    this.charts.applyScale(f);
    this.persist(p);
  }

  /** manual Y range typed in */
  setRange(p: Panel, f: Filter): void {
    this.charts.applyScale(f);
    this.persist(p);
  }

  /** window of visible points; re-seeded from the buffer so a bigger window shows history */
  setMaxPoints(p: Panel, f: Filter, n: number): void {
    let max = Math.round(Number(n));
    if (!Number.isFinite(max) || max < 10) max = 10;
    if (max > 5000) max = 5000;
    f.chart.maxPoints.set(max);
    this.charts.reseed(p, f);
    this.persist(p);
  }

  toggleSeries(p: Panel, f: Filter, name: string): void {
    this.charts.toggleSeries(f, name);
    this.persist(p);
  }
}
