import { ChangeDetectionStrategy, Component, ElementRef, afterNextRender, computed, inject, input, viewChild } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ChartsService, chartColor } from '../../core/charts';
import { FiltersService } from '../../core/filters';
import { Filter, Panel } from '../../core/panel.model';
import { AnchoredPop } from '../../shared/anchored-pop';
import { FmtDt } from '../../shared/pipes/fmt-dt';
import { FmtNum } from '../../shared/pipes/fmt-num';
import { FmtSampleRate } from '../../shared/pipes/fmt-sample-rate';

/** A filter's live chart: toolbar, trigger, plot, A/B measurement and statistics. */
@Component({
  selector: 'app-filter-chart',
  imports: [FormsModule, AnchoredPop, FmtDt, FmtNum, FmtSampleRate],
  templateUrl: './filter-chart.html',
  styleUrl: './filter-chart.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'chart-panel' },
})
export class FilterChart {
  readonly panel = input.required<Panel>();
  readonly filter = input.required<Filter>();

  protected readonly charts = inject(ChartsService);
  protected readonly filters = inject(FiltersService);
  protected readonly color = chartColor;
  private readonly plot = viewChild.required<ElementRef<HTMLElement>>('plot');

  protected readonly armed = computed(() => {
    const st = this.filter().chart.trig.state();
    return st === 'armed' || st === 'capturing';
  });
  /** the server-side CSV recording of this filter, if running */
  protected readonly rec = computed(() => this.charts.csvRecOf(this.panel(), this.filter()));
  protected readonly delta = computed(() => this.charts.delta(this.filter().chart));

  constructor() {
    // uPlot draws into this box; it is created when the chart is shown
    afterNextRender(() => this.charts.attach(this.panel(), this.filter(), this.plot().nativeElement));
  }
}
