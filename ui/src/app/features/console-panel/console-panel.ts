import { ChangeDetectionStrategy, Component, effect, inject, input, untracked } from '@angular/core';
import { ChipsService } from '../../core/chips';
import { CrashService } from '../../core/crash';
import { SessionLogService } from '../../core/session-log';
import { LayoutService } from '../../core/layout';
import { PanelUiService } from '../../core/panel-ui';
import { Panel } from '../../core/panel.model';
import { UiService } from '../../core/ui';
import { CommandInput } from '../command-input/command-input';
import { ConsoleArea } from '../console-area/console-area';
import { FilterTabs } from '../filter-tabs/filter-tabs';
import { FlashPanel } from '../flash-panel/flash-panel';
import { PanelHeader } from '../panel-header/panel-header';
import { QuickBar } from '../quick-bar/quick-bar';
import { SettingsDrawer } from '../settings-drawer/settings-drawer';
import { SideMenu } from '../side-menu/side-menu';
import { StatusBar } from '../status-bar/status-bar';

/** One console: header, filter tabs, text + chart, quick commands, input, status bar and its overlays. */
@Component({
  selector: 'app-console-panel',
  imports: [PanelHeader, FilterTabs, ConsoleArea, QuickBar, CommandInput, StatusBar, SideMenu, SettingsDrawer, FlashPanel],
  templateUrl: './console-panel.html',
  styleUrl: './console-panel.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: {
    class: 'panel',
    '[class.mob-active]': 'ui.activeTab() === panel().idx',
    '[class.drop-elf]': 'panel().panelDrag()',
    '[style.display]': "layout.panelShown(panel()) ? null : 'none'",
    // a pointer anywhere in the console selects it (before the click reaches its controls)
    '(pointerdown)': 'panelUi.focusPanel(panel())',
    '(dragover)': 'crash.panelDragOver($event, panel())',
    '(dragleave)': 'crash.panelDragLeave($event, panel())',
    '(drop)': '$event.preventDefault(); drop($event)',
  },
})
export class ConsolePanel {
  readonly panel = input.required<Panel>();

  protected readonly ui = inject(UiService);
  protected readonly layout = inject(LayoutService);
  protected readonly panelUi = inject(PanelUiService);
  protected readonly crash = inject(CrashService);
  protected readonly chips = inject(ChipsService);
  private readonly log = inject(SessionLogService);

  constructor() {
    // on a wide console the flash panel sits beside the terminal, which then changes width
    effect(() => {
      const p = this.panel();
      p.showFlash();
      untracked(() => this.layout.refit(p));
    });
  }

  /** an .elf decodes this console's crashes; a .log or .txt opens (here when there is no board) */
  protected drop(e: DragEvent): void {
    const p = this.panel();
    const f = e.dataTransfer?.files[0];
    if (f && /\.(log|txt)$/i.test(f.name)) {
      p.panelDrag.set(false);
      this.log.open(p, f);
      return;
    }
    this.crash.dropOnPanel(e, p);
  }
}
