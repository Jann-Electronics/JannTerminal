import { Injectable, inject } from '@angular/core';
import { Panel } from './panel.model';
import { SetupSyncService } from './setup-sync';
import { TerminalService } from './terminal';
import { UiService } from './ui';

export type TsMode = 'off' | 'clock' | 'delta';

/** VIEW options of a console: ANSI colors, time column, echo (font size is per device). */
@Injectable({ providedIn: 'root' })
export class ViewService {
  private ui = inject(UiService);
  private terminal = inject(TerminalService);
  private sync = inject(SetupSyncService);

  constructor() {
    this.sync.register({
      key: 'view', label: 'View (ANSI, timestamps, echo, font size)', order: 70, local: ['fontSize'],
      count: p => [p.ansi() && 'ANSI', p.showTs() && 'TS', p.showEcho() && 'ECHO'].filter(Boolean).join(' ') || '—',
      countData: d => [d.ansi && 'ANSI', d.showTs && 'TS', d.showEcho && 'ECHO'].filter(Boolean).join(' ') || '—',
      get: p => ({ ansi: p.ansi(), showTs: p.showTs(), tsDelta: p.tsDelta(), showEcho: p.showEcho(), fontSize: p.fontSize() }),
      set: (p, d) => {
        p.ansi.set(!!d.ansi);
        p.showTs.set(!!d.showTs);
        p.tsDelta.set(!!d.tsDelta);
        p.showEcho.set(!!d.showEcho);
        if (d.fontSize && d.fontSize !== p.fontSize()) this.terminal.setFontSize(p, d.fontSize);
        this.terminal.renderActiveConsole(p);
      },
    });
  }

  /** the look changed: repaint the whole buffer and share it */
  private changed(p: Panel, repaint: boolean): void {
    if (repaint) this.terminal.renderActiveConsole(p);
    this.sync.push(p, 'view');
  }

  toggleAnsi(p: Panel): void {
    p.ansi.update(v => !v);
    this.changed(p, true);
    this.ui.showToast(`ANSI ${p.ansi() ? 'ON' : 'OFF'} — ${p.name()}`);
  }

  tsMode(p: Panel): TsMode {
    return !p.showTs() ? 'off' : p.tsDelta() ? 'delta' : 'clock';
  }

  setTsMode(p: Panel, mode: TsMode): void {
    p.showTs.set(mode !== 'off');
    p.tsDelta.set(mode === 'delta');
    this.changed(p, true);
  }

  cycleTs(p: Panel): void {
    const next: Record<TsMode, TsMode> = { off: 'clock', clock: 'delta', delta: 'off' };
    this.setTsMode(p, next[this.tsMode(p)]);
  }

  toggleEcho(p: Panel): void {
    p.showEcho.update(v => !v);
    this.changed(p, false);
  }

  /** pause the view: lines keep arriving (buffer, logs, charts, alerts); resume repaints */
  toggleConsolePause(p: Panel): void {
    p.consolePaused.update(v => !v);
    if (!p.consolePaused()) {
      p.stats.pending = 0;
      this.terminal.renderActiveConsole(p);
      p.term?.scrollToBottom();
    }
  }

  toggleAutoScroll(p: Panel): void {
    p.autoScroll.update(v => !v);
    if (p.autoScroll()) p.term?.scrollToBottom();
    this.ui.showToast(`Auto-scroll ${p.autoScroll() ? 'ON' : 'OFF'} — ${p.name()}`);
  }
}
