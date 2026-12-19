import { Injectable, inject } from '@angular/core';
import { getJson, postJson } from './api';
import { Panel } from './panel.model';
import { StoreService } from './store';
import { TerminalService } from './terminal';

/** One part of a console's setup (filters, colors, quick commands…). */
export interface SetupSection {
  key: string;
  label: string;
  order: number;
  /** summary of the live value (presets list) */
  count: (p: Panel) => string;
  /** summary of a stored value */
  countData: (d: any) => string;
  get: (p: Panel) => any;
  set: (p: Panel, d: any) => void;
  /** per-device fields left out of the shared copy */
  local?: string[];
}

/**
 * Shared console setup, synced through the server: every change is pushed
 * there and every other viewer (windows, phones on the LAN) applies it live.
 * Per-device on purpose: theme, font size, layout, alert sound.
 *
 * Each domain service registers its section here; this service knows the
 * protocol, not the sections.
 */
@Injectable({ providedIn: 'root' })
export class SetupSyncService {
  private store = inject(StoreService);
  private terminal = inject(TerminalService);

  readonly clientId = Math.random().toString(36).slice(2, 10);
  private sections: SetupSection[] = [];
  private applyingRemote = false;   // applying a change from elsewhere: don't echo it back
  private ready = false;            // the server's setup was loaded (before that, don't push)
  private pushTimers: Record<string, ReturnType<typeof setTimeout>> = {};

  register(sec: SetupSection): void {
    this.sections.push(sec);
    this.sections.sort((a, b) => a.order - b.order);
  }

  get all(): SetupSection[] { return this.sections; }

  section(key: string): SetupSection | undefined {
    return this.sections.find(s => s.key === key);
  }

  /** what is synced of a section (minus per-device bits) */
  syncData(key: string, p: Panel): any {
    const sec = this.section(key);
    if (!sec) return null;
    const d = JSON.parse(JSON.stringify(sec.get(p)));
    for (const f of sec.local || []) delete d[f];
    return d;
  }

  push(p: Panel, key: string): void {
    if (this.applyingRemote || !this.ready) return;
    const k = `${p.idx}:${key}`;
    clearTimeout(this.pushTimers[k]);
    this.pushTimers[k] = setTimeout(() => {
      delete this.pushTimers[k];
      const data = this.syncData(key, p);
      if (data == null) return;
      postJson(`/api/slots/${p.idx}/setup`, { sections: { [key]: data }, origin: this.clientId }).catch(() => {});
    }, 250);
  }

  /** Apply sections that changed elsewhere (untouched ones keep charts / tabs as they are). */
  apply(p: Panel, sections: Record<string, any>): void {
    this.applyingRemote = true;
    try {
      for (const [key, data] of Object.entries(sections || {})) {
        const sec = this.section(key);
        if (!sec || data == null) continue;
        if (JSON.stringify(this.syncData(key, p)) === JSON.stringify(data)) continue;
        const d = JSON.parse(JSON.stringify(data));
        // keep this device's own bits
        const live = sec.get(p);
        for (const f of sec.local || []) d[f] = live[f];
        try { sec.set(p, d); } catch (e) { console.warn('[JANN] setup', key, e); }
      }
    } finally {
      this.applyingRemote = false;
    }
    this.terminal.renderActiveConsole(p);
  }

  /**
   * Startup / new consoles: the server's setup wins; sections it doesn't know
   * yet get this browser's copy uploaded. Sections with a local change still
   * waiting to be pushed are skipped (a reload never undoes what the user did).
   */
  async loadShared(ids: number[] | null = null): Promise<void> {
    let all: Record<string, any> = {};
    try { all = await getJson('/api/setup'); } catch { /* server not ready */ }
    this.ready = true;
    for (const p of this.store.panels()) {
      if (ids && !ids.includes(p.idx)) continue;
      const srv = { ...(all[String(p.idx)] || {}) };
      const pending = Object.keys(srv).filter(k => this.pushTimers[`${p.idx}:${k}`]);
      for (const k of pending) delete srv[k];
      const missing = this.sections.map(s => s.key).filter(k => !(k in srv) && !pending.includes(k));
      if (Object.keys(srv).length) this.apply(p, srv);
      if (missing.length) {
        const sections: Record<string, any> = {};
        for (const k of missing) sections[k] = this.syncData(k, p);
        postJson(`/api/slots/${p.idx}/setup`, { sections, origin: this.clientId }).catch(() => {});
      }
    }
  }
}
