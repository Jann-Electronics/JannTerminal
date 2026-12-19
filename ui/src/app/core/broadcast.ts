import { Injectable, computed, inject, signal } from '@angular/core';
import { ConnectionService } from './connection';
import { LayoutService } from './layout';
import { StoreService } from './store';
import { UiService } from './ui';

/** Broadcast (app level): its own input, sends to the selected consoles. */
@Injectable({ providedIn: 'root' })
export class BroadcastService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private conn = inject(ConnectionService);
  private layout = inject(LayoutService);

  readonly open = signal(false);
  readonly targets = signal<number[]>([]);
  readonly cmd = signal('');
  readonly history = signal<string[]>([]);
  readonly showHistory = signal(false);
  private hIdx = -1;

  /** selected, connected and not flashing */
  readonly live = computed(() => {
    const targets = this.targets();
    return this.store.panels().filter(t => targets.includes(t.idx) && t.connected() && !t.flashing());
  });

  constructor() {
    // closed consoles leave the target list
    this.store.onDispose(p => this.targets.update(list => list.filter(x => x !== p.idx)));
  }

  toggle(): void {
    this.open.update(v => !v);
    if (this.open()) {
      const panels = this.store.panels();
      // start with every connected console
      if (!this.targets().length) this.targets.set(panels.filter(t => t.connected()).map(t => t.idx));
      for (const p of panels) p.sideOpen.set(false);
    }
    this.layout.refitAll();
  }

  toggleTarget(id: number): void {
    this.targets.update(list => (list.includes(id) ? list.filter(x => x !== id) : [...list, id]));
  }

  selectAll(): void {
    const all = this.store.panels().map(t => t.idx);
    this.targets.update(list => (list.length === all.length ? [] : all));
  }

  send(): void {
    const cmd = this.cmd();
    const targets = this.live();
    if (!cmd.trim() || !targets.length) return;
    for (const t of targets) this.conn.sendOne(t, cmd);
    if (this.history()[0] !== cmd) this.history.update(h => [cmd, ...h].slice(0, 50));
    this.hIdx = -1;
    this.cmd.set('');
    const skipped = this.targets().length - targets.length;
    this.ui.showToast(`Sent to ${targets.map(t => t.name()).join(', ')}` + (skipped ? ` · ${skipped} skipped (not connected)` : ''));
  }

  step(dir: number): void {
    const h = this.history();
    if (!h.length) return;
    this.hIdx = Math.max(-1, Math.min(this.hIdx + dir, h.length - 1));
    this.cmd.set(this.hIdx < 0 ? '' : h[this.hIdx]);
  }

  pickHistory(cmd: string): void {
    this.cmd.set(cmd);
    this.showHistory.set(false);
  }
}
