import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ConnectionService } from '../../core/connection';
import { PanelUiService } from '../../core/panel-ui';
import { PresetsService } from '../../core/presets';
import { MAX_CONSOLES, StoreService } from '../../core/store';
import { UiService } from '../../core/ui';
import { Autofocus } from '../../shared/autofocus';

/** Console tabs: only when one console is shown at a time (single view, phones). */
@Component({
  selector: 'app-console-tabs',
  imports: [FormsModule, Autofocus],
  templateUrl: './console-tabs.html',
  styleUrl: './console-tabs.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'mob-tabs' },
})
export class ConsoleTabs {
  protected readonly ui = inject(UiService);
  protected readonly store = inject(StoreService);
  protected readonly conn = inject(ConnectionService);
  protected readonly panelUi = inject(PanelUiService);
  protected readonly presets = inject(PresetsService);
  protected readonly maxConsoles = MAX_CONSOLES;

  protected addClick(e: MouseEvent): void {
    this.presets.onAddClick((e.currentTarget as HTMLElement).getBoundingClientRect());
  }
}
