// State of a filter's live chart.
//
// What the templates show is in signals; the plotted data and the uPlot
// instance are plain fields: they change for every point and are drawn once
// per frame by ChartsService.flush, never through change detection.
import { signal } from '@angular/core';
import type uPlot from 'uplot';

export interface ChartMark {
  abs: number;
  t: number;
  vals: Record<string, number>;
}

/** least-squares line of one series between A and B: v ≈ intercept + slope·(t − t0) [s] */
export interface ChartFit {
  slope: number;
  intercept: number;
  t0: number;
  r2: number;
  n: number;
}

export interface ChartMarks {
  a: ChartMark | null;
  b: ChartMark | null;
  /** per series, computed when B is placed (the window keeps shifting) */
  fits?: Record<string, ChartFit>;
}

export interface ChartStat {
  name: string;
  color: string;
  last: number;
  min: number;
  max: number;
  avg: number;
  sd: number;
  n: number;
}

export type TriggerEdge = 'rising' | 'falling' | 'both';
export type TriggerPhase = 'off' | 'armed' | 'capturing' | 'done';

export class TriggerState {
  readonly open = signal(false);
  readonly series = signal('');
  readonly edge = signal<TriggerEdge>('rising');
  readonly level = signal(0);
  /** part of the window kept before the trigger point, % */
  readonly pre = signal(20);
  readonly state = signal<TriggerPhase>('off');
  /** absolute index / time of the trigger point */
  abs: number | null = null;
  t: number | null = null;
}

export interface ChartOptions {
  maxPoints?: number;
  autoScale?: boolean;
  yMin?: number | null;
  yMax?: number | null;
  hidden?: Record<string, boolean>;
}

export class ChartState {
  readonly on = signal(false);
  /** width of the visible window, in points */
  readonly maxPoints = signal(200);
  readonly seriesNames = signal<string[]>([]);
  readonly stats = signal<ChartStat[]>([]);
  readonly marks = signal<ChartMarks>({ a: null, b: null });
  /** the table under the chart shows the A–B measurement instead of the stats */
  readonly abView = signal(false);
  readonly paused = signal(false);
  readonly trig = new TriggerState();
  readonly autoScale = signal(true);
  readonly yMin = signal<number | null>(null);
  readonly yMax = signal<number | null>(null);
  readonly hidden = signal<Record<string, boolean>>({});
  /** points per second reaching the chart (published once per frame) */
  readonly sampleHz = signal(0);

  // ── Plotted data and drawing (not rendered by Angular) ──
  /** uPlot layout: [x positions, series 1, series 2…] */
  data: (number | null)[][] = [[]];
  times: number[] = [];
  /** points ever pushed (absolute index of the newest one + 1) */
  total = 0;
  statsT = 0;
  dirty = false;
  uplot: uPlot | null = null;
  el: HTMLElement | null = null;
  ro: ResizeObserver | null = null;
  lastSampleT = 0;
  avgDt = 0;

  constructor(opts: ChartOptions = {}) {
    this.maxPoints.set(opts.maxPoints || 200);
    this.autoScale.set(opts.autoScale !== false);
    this.yMin.set(opts.yMin ?? null);
    this.yMax.set(opts.yMax ?? null);
    this.hidden.set({ ...(opts.hidden || {}) });
  }

  isHidden(name: string): boolean {
    return !!this.hidden()[name];
  }
}
