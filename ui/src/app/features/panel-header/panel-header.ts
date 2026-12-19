import { ChangeDetectionStrategy, Component, computed, inject, input } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ChipsService } from '../../core/chips';
import { ConnectionService } from '../../core/connection';
import { FlashService } from '../../core/flash';
import { PanelUiService } from '../../core/panel-ui';
import { Panel } from '../../core/panel.model';
import { pendingCount } from '../../core/panel-logic';
import { StoreService } from '../../core/store';
import { TerminalService } from '../../core/terminal';
import { UiService } from '../../core/ui';
import { ViewService } from '../../core/view';
import { AnchoredPop } from '../../shared/anchored-pop';
import { Autofocus } from '../../shared/autofocus';

/** A console's header: name (grid view), the controls used all the time, VIEW, flash, settings, CONN. */
@Component({
  selector: 'app-panel-header',
  imports: [FormsModule, Autofocus, AnchoredPop],
  templateUrl: './panel-header.html',
  styleUrl: './panel-header.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'panel-header' },
})
export class PanelHeader {
  readonly panel = input.required<Panel>();

  protected readonly ui = inject(UiService);
  protected readonly store = inject(StoreService);
  protected readonly conn = inject(ConnectionService);
  protected readonly view = inject(ViewService);
  protected readonly terminal = inject(TerminalService);
  protected readonly flash = inject(FlashService);
  protected readonly chips = inject(ChipsService);
  protected readonly panelUi = inject(PanelUiService);

  protected readonly pending = computed(() => pendingCount(this.panel()));
}
