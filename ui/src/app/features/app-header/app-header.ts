import { ChangeDetectionStrategy, Component, computed, inject } from '@angular/core';
import { AppDataService } from '../../core/app-data';
import { AppShellService } from '../../core/app-shell';
import { AccessService } from '../../core/access';
import { BenchService } from '../../core/bench';
import { BroadcastService } from '../../core/broadcast';
import { LayoutService } from '../../core/layout';
import { McpService } from '../../core/mcp';
import { PresetsService } from '../../core/presets';
import { MAX_CONSOLES, StoreService } from '../../core/store';
import { UiService } from '../../core/ui';
import { WindowFrame } from '../../core/window-frame';
import { WorkspacesService } from '../../core/workspaces';
import { WindowControls } from '../../shared/window-controls';

/** Top bar: brand, the app's addresses, app-level actions, theme and view mode. */
@Component({
  selector: 'app-header',
  imports: [WindowControls],
  templateUrl: './app-header.html',
  styleUrl: './app-header.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AppHeader {
  protected readonly ui = inject(UiService);
  protected readonly shell = inject(AppShellService);
  protected readonly win = inject(WindowFrame);
  protected readonly layout = inject(LayoutService);
  protected readonly presets = inject(PresetsService);
  protected readonly broadcast = inject(BroadcastService);
  protected readonly workspaces = inject(WorkspacesService);
  protected readonly bench = inject(BenchService);
  protected readonly access = inject(AccessService);
  protected readonly appData = inject(AppDataService);
  protected readonly mcp = inject(McpService);
  private readonly store = inject(StoreService);
  protected readonly maxConsoles = MAX_CONSOLES;

  protected readonly count = computed(() => this.store.panels().length);
  protected readonly connected = computed(() => this.store.panels().filter(p => p.connected()).length);

  protected toggleAppData(): void {
    if (this.ui.appDrawer() === 'data') this.appData.close(); else this.appData.open();
  }

  protected toggleMcp(): void {
    if (this.ui.appDrawer() === 'mcp') this.mcp.close(); else this.mcp.open();
  }

  protected addClick(e: MouseEvent): void {
    this.presets.onAddClick((e.currentTarget as HTMLElement).getBoundingClientRect());
  }
}
