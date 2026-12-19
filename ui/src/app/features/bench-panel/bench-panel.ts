import { ChangeDetectionStrategy, Component, computed, inject } from '@angular/core';
import { BenchService, fmtAge, fmtDuration, fmtReasons } from '../../core/bench';

/** Bench summary: an app-level panel with every board's numbers. */
@Component({
  selector: 'app-bench-panel',
  templateUrl: './bench-panel.html',
  styleUrl: './bench-panel.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class BenchPanel {
  protected readonly bench = inject(BenchService);
  protected readonly duration = fmtDuration;
  protected readonly age = fmtAge;
  protected readonly reasons = fmtReasons;

  protected readonly totals = computed(() => {
    const boards = this.bench.data()?.boards || [];
    const sum = (k: 'boots' | 'crashes' | 'brownouts') => boards.reduce((n, b) => n + (b.stats?.[k] || 0), 0);
    return {
      boards: boards.filter(b => b.stats).length,
      connected: boards.filter(b => b.connected).length,
      boots: sum('boots'),
      crashes: sum('crashes'),
      brownouts: sum('brownouts'),
    };
  });
}
