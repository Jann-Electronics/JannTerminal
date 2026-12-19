import { ChangeDetectionStrategy, Component, ElementRef, afterNextRender, inject, input, viewChild } from '@angular/core';
import { LayoutService } from '../../core/layout';
import { Panel } from '../../core/panel.model';
import { TerminalService } from '../../core/terminal';
import { FilterChart } from '../filter-chart/filter-chart';

const DEFAULT_CHART_W = 46;

/** The console text (xterm) and, next to it, the active filter's chart. */
@Component({
  selector: 'app-console-area',
  imports: [FilterChart],
  templateUrl: './console-area.html',
  styleUrl: './console-area.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: {
    class: 'console-area',
    '[class.has-chart]': 'panel().activeChartOn()',
    '[class.chart-expanded]': 'panel().activeChartOn() && panel().chartExpanded()',
    '[class.m-chart]': "panel().mobileView() === 'chart'",
  },
})
export class ConsoleArea {
  readonly panel = input.required<Panel>();

  protected readonly layout = inject(LayoutService);
  private readonly terminal = inject(TerminalService);
  private readonly termEl = viewChild.required<ElementRef<HTMLElement>>('term');

  protected readonly defaultChartW = DEFAULT_CHART_W;

  constructor() {
    afterNextRender(() => this.terminal.initPanel(this.panel(), this.termEl().nativeElement));
  }

  /** drag the border between the console text and its chart */
  protected startSplit(e: PointerEvent): void {
    e.preventDefault();
    const p = this.panel();
    const el = e.currentTarget as HTMLElement;
    const area = el.parentElement!.getBoundingClientRect();
    el.setPointerCapture(e.pointerId);
    el.classList.add('dragging');
    const move = (ev: PointerEvent) => {
      p.chartW.set(this.layout.clampChartWidth(((area.right - ev.clientX) / area.width) * 100));
    };
    const up = () => {
      el.classList.remove('dragging');
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      el.removeEventListener('pointercancel', up);
      this.layout.setChartWidth(p, p.chartW());
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
  }
}
