import { Injectable, inject } from '@angular/core';
import uPlot from 'uplot';
import { post } from './api';
import { ChartFit, ChartMark, ChartState, ChartStat } from './chart.model';
import { DesktopService } from './desktop';
import { Filter, Panel } from './panel.model';
import { extractValues } from './panel-logic';
import { SoundService } from './sound';
import { StoreService } from './store';
import { UiService } from './ui';
import { fileStamp, fmtNum, humanStamp, lineMatches, safeName } from './util';

// Series palette: the brand teal first, then distinguishable colors.
export const CHART_COLORS = ['#00e5cc', '#ffb020', '#0087ff', '#cc66ff', '#ff2d55', '#00d4d4', '#4cf0dd', '#ffc840'];
export const chartColor = (i: number) => CHART_COLORS[i % CHART_COLORS.length];

const TRIG_LABELS: Record<string, string> = { off: '', armed: 'armed…', capturing: 'capturing…', done: 'triggered' };

export interface ChartDelta {
  dt: number;
  dn: number;
  rows: { name: string; a: number | null; b: number | null; d: number | null; fit: ChartFit | null }[];
}

/**
 * Live charts embedded in each filter: the filter selects the lines, the
 * chart plots their key:number pairs. Also stats, A/B cursors, trigger,
 * PNG / CSV export and CSV recording (server side).
 */
@Injectable({ providedIn: 'root' })
export class ChartsService {
  private ui = inject(UiService);
  private sound = inject(SoundService);
  private desktop = inject(DesktopService);
  private store = inject(StoreService);

  constructor() {
    this.store.onDispose(p => {
      for (const f of p.filters()) this.destroy(f.chart);
    });
    window.addEventListener('resize', () => {
      for (const p of this.store.panels()) this.resizeActiveChart(p);
    });
  }

  destroy(ch: ChartState | null): void {
    if (!ch) return;
    if (ch.uplot) { ch.uplot.destroy(); ch.uplot = null; }
    if (ch.ro) { ch.ro.disconnect(); ch.ro = null; }
  }

  // ── Points ──
  /** EMA of the interval between points (Hz is published once per frame) */
  private tickSampleRate(chart: ChartState): void {
    const now = performance.now();
    const last = chart.lastSampleT;
    chart.lastSampleT = now;
    if (!last) return;
    const dt = now - last;
    if (dt <= 0 || dt > 10000) return;
    chart.avgDt = chart.avgDt ? chart.avgDt * 0.8 + dt * 0.2 : dt;
  }

  /**
   * Add a point. X is the POSITION (0..N-1) in the window, not an absolute
   * counter: the chart is a stable fixed-width window and the data shifts.
   */
  pushChartPoint(chart: ChartState, values: Record<string, number>, live = false, t = Date.now()): void {
    let names = chart.seriesNames();
    for (const name of Object.keys(values)) {
      if (!names.includes(name)) {
        names = [...names, name];
        chart.seriesNames.set(names);
        chart.data.push(new Array(chart.data[0].length).fill(null));
        if (chart.uplot) this.rebuild(chart);
      }
    }
    for (let i = 0; i < names.length; i++) {
      const name = names[i];
      chart.data[i + 1].push(name in values ? values[name] : null);
    }
    chart.times.push(t);
    chart.total++;
    const max = chart.maxPoints();
    const len = chart.data[1] ? chart.data[1].length : 0;
    if (len > max) {
      for (let i = 1; i < chart.data.length; i++) chart.data[i].splice(0, chart.data[i].length - max);
      chart.times.splice(0, chart.times.length - max);
    }
    const n = chart.data[1] ? chart.data[1].length : 0;
    chart.data[0] = Array.from({ length: n }, (_, k) => k);
    if (live) chart.dirty = true;   // redrawn on the next frame (flush)
    else chart.uplot?.setData(chart.data as uPlot.AlignedData);
  }

  /** a line matched filter f: feed its chart */
  feed(f: Filter, plainLine: string, t: number): void {
    const ch = f.chart;
    if (!ch.on() || ch.paused()) return;
    const vals = extractValues(plainLine, f);
    if (!vals) return;
    this.tickSampleRate(ch);
    this.pushChartPoint(ch, vals, true, t);
    const st = ch.trig.state();
    if (st === 'armed' || st === 'capturing') this.checkTrigger(f);
  }

  /** once per frame: redraw charts that got points, refresh rate / stats */
  flush(p: Panel): void {
    for (const f of p.filters()) {
      const ch = f.chart;
      if (!ch.dirty) continue;
      ch.dirty = false;
      ch.sampleHz.set(ch.avgDt > 0 ? 1000 / ch.avgDt : 0);
      ch.uplot?.setData(ch.data as uPlot.AlignedData);
      const now = performance.now();
      if (now - ch.statsT > 250) { ch.statsT = now; this.computeStats(ch); }
    }
  }

  /** rebuild a chart's data from the console buffer */
  reseed(p: Panel, f: Filter): void {
    const chart = f.chart;
    chart.seriesNames.set([]);
    chart.data = [[]];
    chart.times = [];
    chart.total = 0;
    chart.marks.set({ a: null, b: null });
    chart.abView.set(false);
    chart.lastSampleT = 0;
    for (const entry of p.lineBuffer) {
      if (lineMatches(entry.plain, f)) {
        const vals = extractValues(entry.plain, f);
        if (vals) this.pushChartPoint(chart, vals, false, entry.t || Date.now());
      }
    }
    this.computeStats(chart);
    if (chart.uplot) this.rebuild(chart);
  }

  // ── Pause / trigger ──
  /** paused: the view (stats, marks) stays; console, logs and CSV keep going */
  togglePause(p: Panel, f: Filter): void {
    const ch = f.chart;
    ch.paused.update(v => !v);
    if (!ch.paused() && ch.trig.state() === 'done') ch.trig.state.set('off');
    if (!ch.paused()) {
      this.reseed(p, f);
      ch.uplot?.setData(ch.data as uPlot.AlignedData);
    } else {
      ch.sampleHz.set(0);
    }
  }

  armTrigger(p: Panel, f: Filter): void {
    const tr = f.chart.trig;
    const st = tr.state();
    if (st === 'armed' || st === 'capturing') { tr.state.set('off'); this.redraw(f.chart); return; }
    if (!tr.series()) tr.series.set(f.chart.seriesNames()[0] || '');
    if (!tr.series()) { this.ui.showToast('No series to trigger on yet'); return; }
    if (f.chart.paused()) this.togglePause(p, f);
    this.clearMarks(f.chart);
    tr.state.set('armed');
    tr.abs = null;
    this.redraw(f.chart);
  }

  toggleTrigPanel(f: Filter): void {
    const tr = f.chart.trig;
    tr.open.update(v => !v);
    if (tr.open() && !tr.series()) tr.series.set(f.chart.seriesNames()[0] || '');
    this.redraw(f.chart);
  }

  redraw(chart: ChartState): void { chart.uplot?.redraw(false); }

  private checkTrigger(f: Filter): void {
    const ch = f.chart, tr = ch.trig;
    const len = ch.times.length;
    if (tr.state() === 'armed') {
      const i = ch.seriesNames().indexOf(tr.series());
      if (i < 0 || len < 2) return;
      const col = ch.data[i + 1];
      const cur = col[len - 1], prev = col[len - 2];
      if (cur == null || prev == null) return;
      const L = Number(tr.level());
      const up = prev < L && cur >= L, down = prev > L && cur <= L;
      const edge = tr.edge();
      if ((edge === 'rising' && up) || (edge === 'falling' && down) || (edge === 'both' && (up || down))) {
        tr.state.set('capturing');
        tr.abs = ch.total - 1;
        tr.t = ch.times[len - 1];
      }
    }
    if (tr.state() === 'capturing') {
      // points after the trigger so that it lands at pre% of the window
      const max = ch.maxPoints();
      const preN = Math.round(max * Math.min(95, Math.max(0, tr.pre())) / 100);
      const postN = Math.max(1, max - preN - 1);
      if (ch.total - 1 - (tr.abs as number) >= postN) {
        tr.state.set('done');
        ch.paused.set(true);
        ch.sampleHz.set(0);
        ch.dirty = false;
        ch.uplot?.setData(ch.data as uPlot.AlignedData);
        this.computeStats(ch);
        const edge = tr.edge();
        const arrow = edge === 'rising' ? '↑' : edge === 'falling' ? '↓' : '↕';
        this.ui.showToast(`Triggered: ${tr.series()} ${arrow} ${tr.level()}`);
        this.sound.play('info');
      }
    }
  }

  trigLabel(chart: ChartState): string {
    return TRIG_LABELS[chart.trig.state()] || '';
  }

  // ── Stats / measurement ──
  computeStats(chart: ChartState): void {
    const out: ChartStat[] = [];
    chart.seriesNames().forEach((name, i) => {
      const col = chart.data[i + 1] || [];
      let nn = 0, sum = 0, sum2 = 0, min = Infinity, max = -Infinity, last = 0;
      for (const v of col) {
        if (v == null || !Number.isFinite(v)) continue;
        nn++; sum += v; sum2 += v * v;
        if (v < min) min = v;
        if (v > max) max = v;
        last = v;
      }
      if (!nn) return;
      const avg = sum / nn;
      out.push({ name, color: chartColor(i), last, min, max, avg, sd: Math.sqrt(Math.max(0, sum2 / nn - avg * avg)), n: nn });
    });
    chart.stats.set(out);
  }

  private pointAt(chart: ChartState, idx: number | null): ChartMark | null {
    if (idx == null || idx < 0) return null;
    const len = chart.times.length;
    if (idx >= len) return null;
    const vals: Record<string, number> = {};
    chart.seriesNames().forEach((name, i) => {
      const v = chart.data[i + 1] ? chart.data[i + 1][idx] : null;
      if (v != null) vals[name] = v;
    });
    return { abs: chart.total - len + idx, t: chart.times[idx], vals };
  }

  /** click = A, click = B, click again = new A */
  private setMark(chart: ChartState, idx: number | null): void {
    const pt = this.pointAt(chart, idx);
    if (!pt) return;
    const m = chart.marks();
    const isB = !!m.a && !m.b;
    chart.marks.set(isB ? { a: m.a, b: pt, fits: this.fitBetween(chart, m.a!, pt) } : { a: pt, b: null });
    chart.abView.set(isB);
    chart.uplot?.redraw(false);
  }

  /**
   * Least-squares slope (per second, on the real arrival times) of every
   * series over the points between A and B still in the window. More robust
   * than Δ/Δt: it uses every point, not just the two ends.
   */
  private fitBetween(chart: ChartState, a: ChartMark, b: ChartMark): Record<string, ChartFit> {
    const len = chart.times.length;
    const first = chart.total - len;
    const lo = Math.max(0, Math.min(a.abs, b.abs) - first);
    const hi = Math.min(len - 1, Math.max(a.abs, b.abs) - first);
    const t0 = chart.times[lo];
    const fits: Record<string, ChartFit> = {};
    chart.seriesNames().forEach((name, s) => {
      const col = chart.data[s + 1] || [];
      let n = 0, sx = 0, sy = 0;
      for (let i = lo; i <= hi; i++) {
        const v = col[i];
        if (v == null || !Number.isFinite(v)) continue;
        n++; sx += (chart.times[i] - t0) / 1000; sy += v;
      }
      if (n < 2) return;
      const mx = sx / n, my = sy / n;
      let sxx = 0, sxy = 0, syy = 0;
      for (let i = lo; i <= hi; i++) {
        const v = col[i];
        if (v == null || !Number.isFinite(v)) continue;
        const dx = (chart.times[i] - t0) / 1000 - mx, dy = v - my;
        sxx += dx * dx; sxy += dx * dy; syy += dy * dy;
      }
      if (sxx <= 0) return;   // every point arrived at the same instant
      // a constant series only leaves rounding noise around its mean: slope 0
      const flat = syy <= n * (1e-9 * Math.max(1, Math.abs(my))) ** 2;
      const slope = flat ? 0 : sxy / sxx;
      fits[name] = { slope, intercept: my - slope * mx, t0, r2: flat ? 1 : (sxy * sxy) / (sxx * syy), n };
    });
    return fits;
  }

  clearMarks(chart: ChartState): void {
    chart.marks.set({ a: null, b: null });
    chart.abView.set(false);
    chart.uplot?.redraw(false);
  }

  /** Δt, and Δ and fitted slope per series between A and B */
  delta(chart: ChartState): ChartDelta | null {
    const { a, b, fits } = chart.marks();
    if (!a || !b) return null;
    const rows = [];
    for (const name of chart.seriesNames()) {
      const fit = fits?.[name] ?? null;
      const va = a.vals[name] ?? null, vb = b.vals[name] ?? null;
      const d = va != null && vb != null ? vb - va : null;
      if (d != null || fit) rows.push({ name, a: va, b: vb, d, fit });
    }
    return { dt: (b.t - a.t) / 1000, dn: b.abs - a.abs, rows };
  }

  // ── uPlot ──
  /** click to place marks; draws A / B and the trigger level / point */
  private measurePlugin(chart: ChartState): uPlot.Plugin {
    const css = (n: string) => this.ui.cssVar(n);
    return {
      hooks: {
        init: (u: uPlot) => {
          u.over.addEventListener('click', () => this.setMark(chart, u.cursor.idx ?? null));
        },
        draw: (u: uPlot) => {
          const len = chart.times.length;
          const ctx = u.ctx;
          const dpr = devicePixelRatio;
          const tr = chart.trig;
          if (tr.state() !== 'off' && tr.series()) {
            ctx.save();
            ctx.strokeStyle = css('--danger') || '#ff2d55';
            ctx.fillStyle = ctx.strokeStyle;
            ctx.lineWidth = dpr;
            ctx.font = `${11 * dpr}px 'Share Tech Mono', monospace`;
            const y = Math.round(u.valToPos(Number(tr.level()), 'y', true));
            if (y >= u.bbox.top && y <= u.bbox.top + u.bbox.height) {
              ctx.setLineDash([6 * dpr, 4 * dpr]);
              ctx.beginPath();
              ctx.moveTo(u.bbox.left, y);
              ctx.lineTo(u.bbox.left + u.bbox.width, y);
              ctx.stroke();
              ctx.fillText(`T ${tr.level()}`, u.bbox.left + 4 * dpr, y - 4 * dpr);
            }
            if (tr.abs != null) {
              const pos = tr.abs - (chart.total - len);
              if (pos >= 0 && pos < len) {
                const x = Math.round(u.valToPos(pos, 'x', true));
                ctx.setLineDash([]);
                ctx.beginPath();
                ctx.moveTo(x, u.bbox.top);
                ctx.lineTo(x, u.bbox.top + u.bbox.height);
                ctx.stroke();
              }
            }
            ctx.restore();
          }
          const marks = chart.marks();
          for (const [key, m] of [['A', marks.a], ['B', marks.b]] as const) {
            if (!m) continue;
            const pos = m.abs - (chart.total - len);   // still inside the window?
            if (pos < 0 || pos >= len) continue;
            const x = Math.round(u.valToPos(pos, 'x', true));
            ctx.save();
            ctx.strokeStyle = css('--warn') || '#ffb020';
            ctx.fillStyle = ctx.strokeStyle;
            ctx.lineWidth = dpr;
            ctx.setLineDash([4 * dpr, 3 * dpr]);
            ctx.beginPath();
            ctx.moveTo(x, u.bbox.top);
            ctx.lineTo(x, u.bbox.top + u.bbox.height);
            ctx.stroke();
            ctx.setLineDash([]);
            ctx.font = `${11 * dpr}px 'Share Tech Mono', monospace`;
            ctx.fillText(key, x + 3 * dpr, u.bbox.top + 11 * dpr);
            ctx.restore();
          }
          // fitted line of each visible series, over the A–B points still in the window
          if (marks.a && marks.b && marks.fits) {
            const first = chart.total - len;
            const lo = Math.max(0, Math.min(marks.a.abs, marks.b.abs) - first);
            const hi = Math.min(len - 1, Math.max(marks.a.abs, marks.b.abs) - first);
            ctx.save();
            ctx.beginPath();
            ctx.rect(u.bbox.left, u.bbox.top, u.bbox.width, u.bbox.height);
            ctx.clip();
            // in the text color: in the series' own color it vanishes into the data
            ctx.strokeStyle = css('--text') || '#fff';
            ctx.lineWidth = 1.5 * dpr;
            ctx.setLineDash([7 * dpr, 4 * dpr]);
            chart.seriesNames().forEach(name => {
              const fit = marks.fits![name];
              if (!fit || hi <= lo || chart.isHidden(name)) return;
              // a straight segment: per-point times step (lines arrive in USB chunks)
              const yAt = (k: number) => u.valToPos(fit.intercept + fit.slope * (chart.times[k] - fit.t0) / 1000, 'y', true);
              ctx.beginPath();
              ctx.moveTo(u.valToPos(lo, 'x', true), yAt(lo));
              ctx.lineTo(u.valToPos(hi, 'x', true), yAt(hi));
              ctx.stroke();
            });
            ctx.restore();
          }
        },
      },
    };
  }

  /** floating box with each series' value under the cursor (mouse or finger) */
  private tooltipPlugin(): uPlot.Plugin {
    let tt: HTMLDivElement;
    let over: HTMLElement;
    return {
      hooks: {
        init: (u: uPlot) => {
          over = u.over;
          tt = document.createElement('div');
          tt.className = 'uplot-tooltip';
          tt.style.display = 'none';
          over.appendChild(tt);
          const onTouch = (e: TouchEvent) => {
            const t = e.touches && e.touches[0];
            if (!t) return;
            const r = over.getBoundingClientRect();
            u.setCursor({ left: t.clientX - r.left, top: t.clientY - r.top });
            e.preventDefault();
          };
          over.addEventListener('touchstart', onTouch, { passive: false });
          over.addEventListener('touchmove', onTouch, { passive: false });
        },
        setCursor: (u: uPlot) => {
          const { idx, left, top } = u.cursor;
          if (idx == null || (left as number) < 0) { tt.style.display = 'none'; return; }
          tt.replaceChildren();
          for (let i = 1; i < u.series.length; i++) {
            const s = u.series[i];
            if (s.show === false) continue;
            const v = u.data[i][idx];
            if (v == null) continue;
            const stroke = s.stroke;
            const col = stroke ? (typeof stroke === 'function' ? String(stroke(u, i)) : String(stroke)) : '#fff';
            const row = document.createElement('div');
            row.className = 'utt-row';
            const dot = document.createElement('span');
            dot.className = 'utt-dot';
            dot.style.background = col;
            const name = document.createElement('span');
            name.className = 'utt-name';
            name.textContent = String(s.label ?? '');
            const val = document.createElement('span');
            val.className = 'utt-val';
            val.textContent = String(v);
            row.append(dot, name, val);
            tt.appendChild(row);
          }
          if (!tt.childElementCount) { tt.style.display = 'none'; return; }
          tt.style.display = 'block';
          const ttW = tt.offsetWidth, ttH = tt.offsetHeight;
          let x = (left as number) + 12, y = (top as number) + 12;
          if (x + ttW > u.over.clientWidth) x = (left as number) - ttW - 12;
          if (y + ttH > u.over.clientHeight) y = (top as number) - ttH - 12;
          tt.style.transform = `translate(${Math.max(0, x)}px, ${Math.max(0, y)}px)`;
        },
      },
    };
  }

  private opts(chart: ChartState, el: HTMLElement): uPlot.Options {
    const css = (n: string) => this.ui.cssVar(n);
    const hidden = chart.hidden();
    const series: uPlot.Series[] = [{}];
    chart.seriesNames().forEach((name, i) => {
      series.push({ label: name, stroke: chartColor(i), width: 1.5, spanGaps: true, show: !hidden[name] });
    });
    const autoScale = chart.autoScale();
    const yScale: uPlot.Scale = { auto: autoScale };
    if (!autoScale) {
      const lo = Number(chart.yMin()), hi = Number(chart.yMax());
      if (Number.isFinite(lo) && Number.isFinite(hi) && hi > lo) yScale.range = [lo, hi];
    }
    return {
      width: el.clientWidth || 400,
      height: el.clientHeight || 200,
      series,
      plugins: [this.tooltipPlugin(), this.measurePlugin(chart)],
      cursor: { points: { size: 7 }, drag: { x: false, y: false } },
      // fixed-width X window (maxPoints): the axis does not rescale every point
      scales: { x: { time: false, range: [0, Math.max(1, chart.maxPoints() - 1)] }, y: yScale },
      legend: { live: true },
      axes: [
        { stroke: css('--chart-axis'), grid: { stroke: css('--chart-grid') }, ticks: { stroke: css('--chart-grid') }, values: () => [], size: 18 },
        {
          stroke: css('--chart-axis'), grid: { stroke: css('--chart-grid') }, ticks: { stroke: css('--chart-grid') },
          values: (u, splits) => splits.map(fmtNum),
          size: (u, values) => Math.ceil(Math.max(4, ...(values || []).map(v => String(v).length)) * 7 + 18),
        },
      ],
    };
  }

  private rebuild(chart: ChartState): void {
    if (!chart.uplot || !chart.el) return;
    chart.uplot.destroy();
    chart.uplot = new uPlot(this.opts(chart, chart.el), chart.data as uPlot.AlignedData, chart.el);
  }

  /** the chart's box is in the DOM (FilterChart): draw it if it is on screen */
  attach(p: Panel, f: Filter, el: HTMLElement): void {
    f.chart.el = el;
    if (p.activeFilterId() === f.id && f.chart.on()) this.mount(p, f);
  }

  /** (re)create the uPlot of a filter once its box is laid out */
  mount(p: Panel, f: Filter): void {
    this.ui.afterRender(() => {
      const chart = f.chart;
      const el = chart.el;
      if (!el || !chart.on()) return;
      chart.uplot?.destroy();
      chart.uplot = new uPlot(this.opts(chart, el), chart.data as uPlot.AlignedData, el);
      this.watchSize(chart, el);
      p.fit?.fit();   // the terminal gave space to the chart
      this.ui.afterRender(() => this.resizeActiveChart(p));
    });
  }

  /** keep the chart the size of its box whatever changes around it */
  private watchSize(chart: ChartState, el: HTMLElement): void {
    chart.ro?.disconnect();
    let raf = 0;
    const ro = new ResizeObserver(() => {
      if (raf) return;
      raf = requestAnimationFrame(() => {
        raf = 0;
        const u = chart.uplot;
        if (!u || !el.isConnected || el.clientWidth === 0) return;   // hidden tab
        const w = el.clientWidth || 400, h = el.clientHeight || 200;
        if (u.width !== w || u.height !== h) u.setSize({ width: w, height: h });
      });
    });
    ro.observe(el);
    chart.ro = ro;
  }

  resizeActiveChart(p: Panel): void {
    const ch = p.activeFilter()?.chart;
    if (ch && ch.on() && ch.uplot && ch.el) {
      ch.uplot.setSize({ width: ch.el.clientWidth || 400, height: ch.el.clientHeight || 200 });
    }
  }

  toggleExpand(p: Panel): void {
    p.chartExpanded.update(v => !v);
    this.ui.afterRender(() => {
      this.resizeActiveChart(p);
      if (!p.chartExpanded()) p.fit?.fit();
    });
  }

  /**
   * Apply range / scale. uPlot fixes its range function when created, so
   * switching auto ⇄ manual needs a rebuild.
   */
  applyScale(f: Filter): void {
    if (f.chart.uplot && f.chart.el) this.rebuild(f.chart);
  }

  /** current visible Y range of the data (ignores nulls / hidden series) */
  currentYRange(chart: ChartState): [number, number] | null {
    let lo = Infinity, hi = -Infinity;
    const names = chart.seriesNames();
    const hidden = chart.hidden();
    for (let i = 1; i < chart.data.length; i++) {
      if (hidden[names[i - 1]]) continue;
      for (const v of chart.data[i]) {
        if (v == null || !Number.isFinite(v)) continue;
        if (v < lo) lo = v;
        if (v > hi) hi = v;
      }
    }
    if (!Number.isFinite(lo) || !Number.isFinite(hi)) return null;
    if (lo === hi) { lo -= 1; hi += 1; }
    return [Number(lo.toFixed(3)), Number(hi.toFixed(3))];
  }

  toggleSeries(f: Filter, name: string): void {
    const chart = f.chart;
    if (!chart.uplot) return;
    chart.hidden.update(h => ({ ...h, [name]: !h[name] }));
    const idx = chart.seriesNames().indexOf(name) + 1;
    if (idx >= 1) chart.uplot.setSeries(idx, { show: !chart.isHidden(name) });
  }

  // ── Export ──
  async exportPng(p: Panel, f: Filter): Promise<void> {
    const u = f.chart.uplot;
    if (!u) { this.ui.showToast('Chart not visible'); return; }
    const src = u.ctx.canvas;
    const dpr = devicePixelRatio || 1;
    const band = Math.round(30 * dpr);
    const c = document.createElement('canvas');
    c.width = src.width;
    c.height = src.height + band;
    const ctx = c.getContext('2d')!;
    ctx.fillStyle = this.ui.cssVar('--surface') || '#061417';
    ctx.fillRect(0, 0, c.width, c.height);
    ctx.font = `${13 * dpr}px 'Share Tech Mono', monospace`;
    ctx.textBaseline = 'middle';
    ctx.fillStyle = this.ui.cssVar('--text') || '#fff';
    let x = 10 * dpr;
    const title = `${p.name()} · ${f.pattern} · ${humanStamp()}`;
    ctx.fillText(title, x, band / 2);
    x += ctx.measureText(title).width + 16 * dpr;
    f.chart.seriesNames().forEach((name, i) => {
      if (f.chart.isHidden(name)) return;
      ctx.fillStyle = chartColor(i);
      ctx.fillText(`■ ${name}`, x, band / 2);
      x += ctx.measureText(`■ ${name}`).width + 12 * dpr;
    });
    ctx.drawImage(src, 0, band);
    const name = [safeName(p.name()), safeName(f.pattern), fileStamp()].filter(Boolean).join('_') + '.png';
    const path = await this.desktop.saveDataUrl(name, c.toDataURL('image/png'));
    this.ui.showToast(this.desktop.savedMessage('PNG', name, path));
  }

  /**
   * CSV of every matching line still in the console buffer (more history and
   * real times than the chart window): time, elapsed seconds, one column per series.
   */
  async exportCsv(p: Panel, f: Filter): Promise<void> {
    const cell = (v: unknown) => { const t = String(v); return /[",\r\n]/.test(t) ? `"${t.replace(/"/g, '""')}"` : t; };
    const rows: [number, string, Record<string, number>][] = [];
    const names: string[] = [];
    for (const entry of p.lineBuffer) {
      if (!lineMatches(entry.plain, f)) continue;
      const vals = extractValues(entry.plain, f);
      if (!vals) continue;
      for (const k of Object.keys(vals)) if (!names.includes(k)) names.push(k);
      rows.push([entry.t || 0, entry.ts, vals]);
    }
    if (!rows.length) { this.ui.showToast('No values to export'); return; }
    const pad = (n: number, w = 2) => String(n).padStart(w, '0');
    const fmt = (t: number) => {
      const d = new Date(t);
      return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}.${pad(d.getMilliseconds(), 3)}`;
    };
    const t0 = rows[0][0];
    const out = [['time', 'elapsed_s', ...names].map(cell).join(',')];
    for (const [t, ts, vals] of rows) {
      out.push([t ? fmt(t) : ts, t && t0 ? ((t - t0) / 1000).toFixed(3) : '', ...names.map(n => (n in vals ? vals[n] : ''))].map(cell).join(','));
    }
    const name = [safeName(p.name()), safeName(f.pattern), fileStamp()].filter(Boolean).join('_') + '.csv';
    const path = await this.desktop.saveText(name, out.join('\r\n') + '\r\n', undefined, 'text/csv;charset=utf-8');
    this.ui.showToast(this.desktop.savedMessage('CSV', name, path, ` (${rows.length} rows)`));
  }

  /** the server-side CSV recording of this filter, if running */
  csvRecOf(p: Panel, f: Filter) {
    return p.csvRecs().find(r => r.pattern === f.pattern && !!r.regex === !!f.regex
      && !!r.case === !!f.caseSensitive && !!r.word === !!(f.wholeWord && !f.regex)) || null;
  }

  async toggleCsvRec(p: Panel, f: Filter): Promise<void> {
    const rec = this.csvRecOf(p, f);
    if (rec) {
      const d = await post(`/api/slots/${p.idx}/csv/stop?id=${rec.id}`);
      p.csvRecs.update(list => list.filter(r => r.id !== rec.id));
      if (d.ok) {
        let msg = `CSV saved: ${d.path} (${d.rows} rows)`;
        if (d.extra && d.extra.length) msg += ` — not recorded (appeared later): ${d.extra.join(', ')}`;
        this.ui.showToast(msg);
      }
      return;
    }
    const name = [safeName(p.name()), safeName(f.pattern), fileStamp(), 'rec'].filter(Boolean).join('_');
    let path = '';
    const api = this.desktop.api;
    if (api && api.pick_save_path) {
      path = await api.pick_save_path(`${name}.csv`);
      if (!path) return;
    }
    const qs = new URLSearchParams({
      pattern: f.pattern, regex: String(!!f.regex), case: String(!!f.caseSensitive),
      word: String(!!(f.wholeWord && !f.regex)), path, name,
    });
    const d = await post(`/api/slots/${p.idx}/csv/start?${qs}`);
    if (!d.ok) { this.ui.showToast(`Error: ${d.msg}`); return; }
    if (!this.csvRecOf(p, f)) {
      p.csvRecs.update(list => [...list, { id: d.id, pattern: f.pattern, regex: !!f.regex, case: !!f.caseSensitive, word: !!(f.wholeWord && !f.regex), path: d.path }]);
    }
    this.ui.showToast(`Recording CSV to ${d.path}`);
  }
}
