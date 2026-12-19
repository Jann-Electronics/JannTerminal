import { ChangeDetectionStrategy, Component, computed, inject, input } from '@angular/core';
import { AppShellService } from '../../core/app-shell';
import { ChipsService } from '../../core/chips';
import { CrashService } from '../../core/crash';
import { LayoutService } from '../../core/layout';
import { PanelUiService } from '../../core/panel-ui';
import { Panel } from '../../core/panel.model';
import { SerialService } from '../../core/serial';
import { UiService } from '../../core/ui';
import { pad2 } from '../../core/util';
import { FmtRate } from '../../shared/pipes/fmt-rate';

/** The board at a glance; each item opens its setting. */
@Component({
  selector: 'app-status-bar',
  imports: [FmtRate],
  templateUrl: './status-bar.html',
  styleUrl: './status-bar.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'statusbar' },
})
export class StatusBar {
  readonly panel = input.required<Panel>();

  protected readonly shell = inject(AppShellService);
  protected readonly chips = inject(ChipsService);
  protected readonly crash = inject(CrashService);
  protected readonly layout = inject(LayoutService);
  protected readonly panelUi = inject(PanelUiService);
  protected readonly serial = inject(SerialService);
  private readonly ui = inject(UiService);

  /** since the last boot (or the connection), refreshed every second */
  protected readonly uptime = computed(() => {
    const p = this.panel();
    const from = p.lastBootT() || p.upSince() || p.connT();
    if (!from) return '';
    const s = Math.max(0, Math.floor((this.ui.nowTick() - from) / 1000));
    const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), sec = s % 60;
    return h ? `${h}:${pad2(m)}:${pad2(sec)}` : `${m}:${pad2(sec)}`;
  });

  protected readonly bootTitle = computed(() => {
    const p = this.panel();
    const since = p.lastBootT() ? 'since the last boot' : 'since connected (no boot seen yet)';
    const reasons = p.bootReasons().length ? '\nLast resets:\n' + p.bootReasons().join('\n') : '';
    return `${p.boots()} boot(s) since connected · uptime ${since}${reasons}`;
  });

  protected readonly csvTitle = computed(() => 'Recording CSV: ' + this.panel().csvRecs().map(r => r.path).join(', '));

  protected copyHost(): void {
    this.shell.copyAddr(this.shell.host().nameAddr ? 'name' : 'ip');
  }
}
