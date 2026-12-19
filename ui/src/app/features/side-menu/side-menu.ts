import { ChangeDetectionStrategy, Component, computed, inject, input } from '@angular/core';
import { AppDataService, fmtBytes } from '../../core/app-data';
import { AppShellService } from '../../core/app-shell';
import { AccessService } from '../../core/access';
import { BenchService } from '../../core/bench';
import { BroadcastService } from '../../core/broadcast';
import { ChipsService } from '../../core/chips';
import { ConnectionService } from '../../core/connection';
import { FiltersService } from '../../core/filters';
import { FlashService } from '../../core/flash';
import { McpService } from '../../core/mcp';
import { PanelUiService } from '../../core/panel-ui';
import { Filter, Panel } from '../../core/panel.model';
import { allCount, filterCount, pendingCount } from '../../core/panel-logic';
import { StoreService } from '../../core/store';
import { TerminalService } from '../../core/terminal';
import { UiService } from '../../core/ui';
import { ViewService } from '../../core/view';
import { WorkspacesService } from '../../core/workspaces';

const TS_LABELS = { off: 'OFF', clock: 'CLOCK', delta: 'Δt' };

/** Small windows: everything the hidden bars had, in one column. */
@Component({
  selector: 'app-side-menu',
  templateUrl: './side-menu.html',
  styleUrl: './side-menu.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SideMenu {
  readonly panel = input.required<Panel>();

  protected readonly ui = inject(UiService);
  protected readonly store = inject(StoreService);
  protected readonly conn = inject(ConnectionService);
  protected readonly chips = inject(ChipsService);
  protected readonly flash = inject(FlashService);
  protected readonly view = inject(ViewService);
  protected readonly terminal = inject(TerminalService);
  protected readonly filters = inject(FiltersService);
  protected readonly panelUi = inject(PanelUiService);
  protected readonly broadcast = inject(BroadcastService);
  protected readonly workspaces = inject(WorkspacesService);
  protected readonly bench = inject(BenchService);
  protected readonly access = inject(AccessService);
  protected readonly shell = inject(AppShellService);
  protected readonly appData = inject(AppDataService);
  protected readonly mcp = inject(McpService);
  protected readonly size = fmtBytes;
  protected readonly tsLabels = TS_LABELS;

  protected readonly allCount = computed(() => allCount(this.panel()));
  protected readonly pending = computed(() => pendingCount(this.panel()));

  protected count(f: Filter): number {
    return filterCount(this.panel(), f);
  }
}
