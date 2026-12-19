import { inject } from '@angular/core';
import { AlertsService } from './core/alerts';
import { AppDataService } from './core/app-data';
import { AppShellService } from './core/app-shell';
import { BroadcastService } from './core/broadcast';
import { ChartsService } from './core/charts';
import { ChipsService } from './core/chips';
import { ConnectionService } from './core/connection';
import { CrashService } from './core/crash';
import { SessionLogService } from './core/session-log';
import { BenchService } from './core/bench';
import { AccessService } from './core/access';
import { SequencesService } from './core/sequences';
import { SerialService } from './core/serial';
import { FiltersService } from './core/filters';
import { FlashService } from './core/flash';
import { HighlightsService } from './core/highlights';
import { LayoutService } from './core/layout';
import { PanelUiService } from './core/panel-ui';
import { PresetsService } from './core/presets';
import { QuickService } from './core/quick';
import { StoreService } from './core/store';
import { TerminalService } from './core/terminal';
import { UiService } from './core/ui';
import { ViewService } from './core/view';
import { WorkspacesService } from './core/workspaces';

/**
 * The services, exposed as `window.__jann` for automated UI checks
 * (tools/capture_docs.js) and debugging from the console. State is in
 * signals: read `__jann.store.panels()[0].connected()`.
 */
export function debugHandle() {
  return {
    ui: inject(UiService),
    store: inject(StoreService),
    conn: inject(ConnectionService),
    terminal: inject(TerminalService),
    filters: inject(FiltersService),
    charts: inject(ChartsService),
    highlights: inject(HighlightsService),
    alerts: inject(AlertsService),
    quick: inject(QuickService),
    chips: inject(ChipsService),
    crash: inject(CrashService),
    flash: inject(FlashService),
    presets: inject(PresetsService),
    workspaces: inject(WorkspacesService),
    appData: inject(AppDataService),
    broadcast: inject(BroadcastService),
    layout: inject(LayoutService),
    panelUi: inject(PanelUiService),
    shell: inject(AppShellService),
    view: inject(ViewService),
    sessionLog: inject(SessionLogService),
    bench: inject(BenchService),
    access: inject(AccessService),
    seqs: inject(SequencesService),
    serial: inject(SerialService),
  };
}
