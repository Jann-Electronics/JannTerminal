import { Injectable, inject, signal } from '@angular/core';
import { BASE, enc, post } from './api';
import { ConnectionService } from './connection';
import { DesktopService } from './desktop';
import { Panel } from './panel.model';
import { UiService } from './ui';
import { fileStamp, safeName } from './util';

/** this device's choice: session logs keep the board's ANSI colors */
const ANSI_KEY = 'jann.logAnsi';

/**
 * Session log: the server writes every line of a console to a file (what the
 * buffer already has + every new line) until it is stopped or the app closes.
 * Desktop app: native "Save as". Browser: the server's default folder.
 * A saved log opens back in a console, read-only (the server keeps it for every viewer).
 */
@Injectable({ providedIn: 'root' })
export class SessionLogService {
  private ui = inject(UiService);
  private desktop = inject(DesktopService);
  private conn = inject(ConnectionService);

  /** keep the colors in the file (ANSI codes): an opened log shows them again, a text editor shows the codes */
  readonly ansi = signal(this.loadAnsi());

  private loadAnsi(): boolean {
    try { return localStorage.getItem(ANSI_KEY) === '1'; } catch { return false; }
  }

  setAnsi(on: boolean): void {
    this.ansi.set(on);
    try { localStorage.setItem(ANSI_KEY, on ? '1' : '0'); } catch { /* storage off */ }
  }

  async toggle(p: Panel): Promise<void> {
    if (p.recording()) {
      const d = await post(`/api/slots/${p.idx}/log/stop`);
      p.recording.set('');
      if (d.ok && d.path) this.ui.showToast(`Log saved: ${d.path}`);
      return;
    }
    const name = `${safeName(p.name()) || `B${p.idx + 1}`}_${fileStamp()}`;
    let path = '';
    const api = this.desktop.api;
    if (api && api.pick_log_path) {
      path = await api.pick_log_path(`${name}.log`);
      if (!path) return;   // dialog cancelled
    }
    const d = await post(`/api/slots/${p.idx}/log/start?path=${enc(path)}&name=${enc(name)}&ansi=${this.ansi() ? 1 : 0}`);
    if (!d.ok) { this.ui.showToast(`Error: ${d.msg}`); return; }
    p.recording.set(d.path);
    this.ui.showToast(`Saving session to ${d.path}`);
  }

  /** the file picker, then open the file */
  pickAndOpen(p: Panel): void {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = '.log,.txt,text/plain';
    input.onchange = () => { const f = input.files?.[0]; if (f) this.open(p, f); };
    input.click();
  }

  /** a log can open where no board is: in this console, else in a new one */
  canOpenHere(p: Panel): boolean {
    return !p.connected() && !p.reconnecting() && !p.flashing();
  }

  /** show a saved log file: in this console when it has no board, else in a new console */
  async open(p: Panel, file: File): Promise<void> {
    const here = this.canOpenHere(p);
    const slot = here ? p.idx : await this.conn.addConsole();
    if (slot == null) return;
    // a console made for the file is named after it
    if (!here) post(`/api/slots/${slot}/label?label=${enc(file.name.replace(/\.(log|txt)$/i, '').slice(0, 40))}`).catch(() => {});
    const form = new FormData();
    form.append('file', file);
    try {
      const res = await fetch(`${BASE}/api/slots/${slot}/log/open`, { method: 'POST', body: form });
      const d = await res.json();
      if (!d.ok) this.ui.showToast(`Log not opened: ${d.msg}`);
    } catch (err) {
      this.ui.showToast(`Log not opened: ${err}`);
    }
  }
}
