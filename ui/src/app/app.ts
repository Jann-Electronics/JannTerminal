import { ChangeDetectionStrategy, Component, afterNextRender, inject } from '@angular/core';
import { AccessService } from './core/access';
import { AppDataService } from './core/app-data';
import { AppShellService } from './core/app-shell';
import { BroadcastService } from './core/broadcast';
import { ConnectionService } from './core/connection';
import { PanelUiService } from './core/panel-ui';
import { UiService } from './core/ui';
import { debugHandle } from './debug-handle';
import { ConfirmDialog } from './shared/confirm-dialog/confirm-dialog';
import { AddMenu } from './features/add-menu/add-menu';
import { AppDataPanel } from './features/app-data-panel/app-data-panel';
import { McpPanel } from './features/mcp-panel/mcp-panel';
import { AppHeader } from './features/app-header/app-header';
import { BroadcastBar } from './features/broadcast-bar/broadcast-bar';
import { ConsoleGrid } from './features/console-grid/console-grid';
import { ConsoleTabs } from './features/console-tabs/console-tabs';
import { CrashModal } from './features/crash-modal/crash-modal';
import { DataNotice } from './features/data-notice/data-notice';
import { PortModal } from './features/port-modal/port-modal';
import { Toast } from './shared/toast/toast';
import { WorkspacesPanel } from './features/workspaces-panel/workspaces-panel';
import { BenchPanel } from './features/bench-panel/bench-panel';
import { AccessPanel } from './features/access-panel/access-panel';
import { PinGate } from './features/pin-gate/pin-gate';

/** JANN Terminal: header, broadcast bar, console tabs, the consoles and the app-wide overlays. */
@Component({
  selector: 'app-root',
  imports: [AppHeader, BroadcastBar, ConsoleTabs, AddMenu, ConsoleGrid, WorkspacesPanel, BenchPanel, AccessPanel, PinGate, AppDataPanel, McpPanel, DataNotice, CrashModal, PortModal, Toast, ConfirmDialog],
  templateUrl: './app.html',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: {
    '(document:click)': 'onDocumentClick($event)',
    '(window:drop)': 'shell.clearDrops()',
    '(window:dragend)': 'shell.clearDrops()',
    '(window:dragleave)': 'onWindowDragLeave($event)',
  },
})
export class App {
  protected readonly ui = inject(UiService);
  protected readonly broadcast = inject(BroadcastService);
  protected readonly shell = inject(AppShellService);
  private readonly panelUi = inject(PanelUiService);
  private readonly conn = inject(ConnectionService);
  private readonly appData = inject(AppDataService);
  protected readonly access = inject(AccessService);

  constructor() {
    // the console list and live state, once the app is on screen (consoles are built as they arrive)
    afterNextRender(async () => {
      // a PIN is needed first: the PIN screen asks for it, and the page reloads once signed in
      if (!(await this.access.check())) return;
      this.conn.start();
      this.appData.checkNotice();   // desktop window, first run: where the data is kept
    });
    // handle for automated UI checks / debugging (tools/ scripts)
    (window as any).__jann = debugHandle();
  }

  /** a click outside the console popovers closes them */
  protected onDocumentClick(e: MouseEvent): void {
    if (!(e.target as HTMLElement).closest?.('.pop-wrap')) this.panelUi.closeAllPops();
  }

  /** the drag left the window */
  protected onWindowDragLeave(e: DragEvent): void {
    if (!e.relatedTarget) this.shell.clearPanelDrops();
  }
}
