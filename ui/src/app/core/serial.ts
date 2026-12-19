import { Injectable, inject } from '@angular/core';
import { post } from './api';
import { Panel, SerialCfg } from './panel.model';
import { SetupSyncService } from './setup-sync';
import { StoreService } from './store';
import { UiService } from './ui';

export const BAUDS = [300, 1200, 2400, 4800, 9600, 14400, 19200, 38400, 57600, 74880, 115200,
  230400, 250000, 460800, 500000, 921600, 1000000, 1500000, 2000000];

const CFG_KEYS = ['bytesize', 'parity', 'stopbits', 'flow'] as const;

/** What a DTR / RTS pair does on each connection profile (the advanced line buttons warn with it). */
export function lineEffect(link: string, dtr: boolean, rts: boolean): string {
  switch (link) {
    case 'esp-bridge':
      if (!dtr && rts) return 'The board is held in reset (EN low).';
      if (dtr && !rts) return 'IO0 is low: the next reset starts the bootloader.';
      return 'At rest: the board runs.';
    case 'usb-jtag':
      if (!dtr && rts) return 'The chip resets.';
      if (dtr && !rts) return 'Marks the next reset for download mode, until both lines are off.';
      return 'At rest: the board runs.';
    case 'tinyusb':
    case 'native-cdc':
      if (!dtr) return 'The firmware sees no terminal: it drops what it prints.';
      if (!rts) return 'The firmware may count the port as closed.';
      return 'At rest: the firmware sends its output.';
    case 'avr':
      return dtr ? 'Turning DTR on resets the board.' : 'At rest: the board runs.';
    default:
      return 'No effect unless the lines are wired to the board.';
  }
}

/** Baud, frame, flow, line ending and connection profile of each console; RESET / BOOT on the open port. */
@Injectable({ providedIn: 'root' })
export class SerialService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private sync = inject(SetupSyncService);

  constructor() {
    this.store.onCreate(p => this.load(p));
    this.sync.register({
      key: 'serial', label: 'Serial settings (baud, frame, flow, line ending, connection)', order: 40,
      count: p => `${p.baud()} ${this.label(p)}`,
      countData: d => `${d.baud} ${d.bytesize}${d.parity}${d.stopbits}`,
      get: p => ({ baud: p.baud(), ...p.serialCfg(), lineEnding: p.lineEnding(), link: p.linkChoice() }),
      set: (p, d) => {
        this.applyCfg(p, d);
        if (typeof d.lineEnding === 'string') p.lineEnding.set(d.lineEnding);
        if (!d.baud) { this.save(p); return; }
        if (!p.connected()) { p.baud.set(d.baud); this.save(p); return; }
        // port open: keep the live baud, store the new one for next time
        this.persist(p, d.baud);
        this.sync.push(p, 'serial');
      },
    });
  }

  label(p: Panel): string {
    const c = p.serialCfg();
    return `${c.bytesize}${c.parity}${c.stopbits}` + (c.flow !== 'none' ? ' ' + c.flow.toUpperCase() : '');
  }

  private key(p: Panel): string { return `serialCfg.${p.idx}`; }

  private applyCfg(p: Panel, d: any): void {
    if (typeof d.link === 'string' && d.link) p.linkChoice.set(d.link);
    const cfg: Partial<SerialCfg> = {};
    for (const k of CFG_KEYS) if (d[k] != null) (cfg as any)[k] = d[k];
    p.serialCfg.update(c => ({ ...c, ...cfg }));
  }

  private persist(p: Panel, baud: number): void {
    try {
      localStorage.setItem(this.key(p), JSON.stringify({ baud, ...p.serialCfg(), link: p.linkChoice() }));
    } catch { /* storage off */ }
  }

  save(p: Panel): void {
    this.persist(p, p.baud());
    this.sync.push(p, 'serial');
  }

  /** The server listens at the usual speeds on the open port (the board is not reset) and keeps the one that
   *  reads as text; the board must be printing meanwhile. */
  async autobaud(p: Panel): Promise<void> {
    const port = p.port();
    if (!port || !p.connected() || p.autobauding()) return;
    p.autobauding.set(true);
    this.ui.showToast('Finding the speed: the board must be printing…');
    try {
      const d = await post(`/api/ports/${port}/autobaud`);
      if (d.ok) {
        p.baud.set(d.baud);
        this.save(p);
        this.ui.showToast(`Speed found: ${d.baud} baud`);
      } else {
        this.ui.showToast(`Speed not found: ${d.msg}`);
      }
    } finally {
      p.autobauding.set(false);
    }
  }

  setBaud(p: Panel, baud: number): void {
    if (baud > 0) p.baud.set(baud);
    this.save(p);
  }

  setCfg(p: Panel, changes: Partial<SerialCfg>): void {
    p.serialCfg.update(c => ({ ...c, ...changes }));
    this.save(p);
  }

  /** 'auto' or a profile id; with the port open the server moves the lines to the new levels at rest */
  setLink(p: Panel, id: string): void {
    p.linkChoice.set(id);
    this.save(p);
  }

  setLineEnding(p: Panel, le: string): void {
    p.lineEnding.set(le);
    this.sync.push(p, 'serial');
  }

  private load(p: Panel): void {
    try {
      const d = JSON.parse(localStorage.getItem(this.key(p)) || 'null');
      if (!d) return;
      if (d.baud) p.baud.set(d.baud);
      this.applyCfg(p, d);
    } catch { /* corrupt json */ }
  }

  async setLine(p: Panel, which: 'dtr' | 'rts'): Promise<void> {
    const lines = p.lines();
    const port = p.port();
    if (!lines || !port) return;
    const d = await post(`/api/ports/${port}/lines?${which}=${!lines[which]}`);
    if (d.ok) p.lines.set(d.lines);
    else this.ui.showToast(`Error: ${d.msg}`);
  }

  async resetBoard(p: Panel, mode: 'run' | 'boot'): Promise<void> {
    const port = p.port();
    if (!port) return;
    const d = await post(`/api/ports/${port}/reset?mode=${mode}`);
    if (!d.ok) { this.ui.showToast(`Error: ${d.msg}`); return; }
    const cdc = !!p.link() && ['tinyusb', 'native-cdc'].includes(p.link()!.id);
    this.ui.showToast(mode === 'boot'
      ? (cdc ? 'Board restarting into its bootloader: the port comes back as another device' : 'Board in download mode')
      : 'Board reset');
  }
}
