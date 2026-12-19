import { ChangeDetectionStrategy, Component, computed, inject, input } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { FiltersService } from '../../core/filters';
import { Filter, Panel } from '../../core/panel.model';
import { allCount, filterCount } from '../../core/panel-logic';
import { TerminalService } from '../../core/terminal';
import { Autofocus } from '../../shared/autofocus';

/** ALL + one tab per filter (sub-console), the filter form and the search bar. */
@Component({
  selector: 'app-filter-tabs',
  imports: [FormsModule, Autofocus],
  templateUrl: './filter-tabs.html',
  styleUrl: './filter-tabs.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class FilterTabs {
  readonly panel = input.required<Panel>();

  protected readonly filters = inject(FiltersService);
  protected readonly terminal = inject(TerminalService);

  protected readonly allCount = computed(() => allCount(this.panel()));

  protected count(f: Filter): number {
    return filterCount(this.panel(), f);
  }

  protected matchTitle(f: Filter): string {
    return (f.regex ? 'regex: ' : f.wholeWord ? 'whole word: ' : 'contains: ') + f.pattern + (f.caseSensitive ? ' (Aa)' : '');
  }

  protected searchResult(): string {
    const s = this.panel().search;
    if (!s.term()) return '';
    if (s.count() === 0) return 'no results';
    return (s.index() >= 0 ? s.index() + 1 : '?') + ' / ' + s.count();
  }

  protected searchEnter(e: Event): void {
    e.preventDefault();
    this.terminal.searchStep(this.panel(), (e as KeyboardEvent).shiftKey ? -1 : 1);
  }
}
