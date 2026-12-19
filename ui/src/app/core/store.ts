import { Injectable, signal } from '@angular/core';
import { Panel } from './panel.model';

export const MAX_CONSOLES = 8;
/** lines kept per console: the server's choices and its default */
export const BUFFER_CHOICES = [1000, 2000, 5000, 10000, 20000];
export const BUFFER_DEFAULT = 5000;

/**
 * The consoles (panels). The server owns the list of ids; ConnectionService
 * creates / disposes panels to follow it. Services that keep per-console
 * state hook into creation and disposal here.
 */
@Injectable({ providedIn: 'root' })
export class StoreService {
  readonly panels = signal<Panel[]>([]);
  /** lines kept per console (a server setting, the same for every viewer): line buffer and xterm scrollback */
  readonly bufferMax = signal(BUFFER_DEFAULT);
  /** server clock − this device's clock (the server's times are shown in this device's clock) */
  skew = 0;

  /** run for every console when it is created (loaders) */
  private createHooks: ((p: Panel) => void)[] = [];
  /** run for every console before it is removed (free resources) */
  private disposeHooks: ((p: Panel) => void)[] = [];

  onCreate(fn: (p: Panel) => void): void { this.createHooks.push(fn); }
  onDispose(fn: (p: Panel) => void): void { this.disposeHooks.push(fn); }

  panelById(id: number): Panel | null {
    return this.panels().find(p => p.idx === id) || null;
  }

  consoleName(id: number): string {
    return this.panelById(id)?.name() || `B${id + 1}`;
  }

  create(id: number): Panel {
    const p = new Panel(id);
    for (const h of this.createHooks) h(p);
    this.panels.update(list => [...list, p]);
    return p;
  }

  dispose(p: Panel): void {
    for (const h of this.disposeHooks) h(p);
    this.panels.update(list => list.filter(x => x !== p));
  }

  /** follow the server's order */
  order(ids: number[]): void {
    this.panels.update(list => [...list].sort((a, b) => ids.indexOf(a.idx) - ids.indexOf(b.idx)));
  }
}
