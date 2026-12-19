import { ChangeDetectionStrategy, Component, inject, input } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { FiltersService } from '../../../core/filters';
import { PanelUiService } from '../../../core/panel-ui';
import { Panel } from '../../../core/panel.model';
import { Autofocus } from '../../../shared/autofocus';

/** Small windows: the new / edit filter form, in the side column. */
@Component({
  selector: 'app-filter-sheet',
  imports: [FormsModule, Autofocus],
  templateUrl: './filter-sheet.html',
  styleUrl: '../settings-section.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class FilterSheet {
  readonly panel = input.required<Panel>();

  protected readonly filters = inject(FiltersService);
  protected readonly panelUi = inject(PanelUiService);

  protected cancel(): void {
    this.filters.closeForm(this.panel());
    this.panelUi.backToMenu(this.panel());
  }
}
