import { Injectable, inject } from '@angular/core';
import { post } from './api';
import { ChipsService } from './chips';
import { Alerts, CustomAlert, Panel } from './panel.model';
import { SetupSyncService } from './setup-sync';
import { SoundService } from './sound';
import { StoreService } from './store';
import { UiService } from './ui';
import { plural, stripAnsi } from './util';

export interface BuiltinAlert { key: string; label: string; hint: string; re?: RegExp; cap?: string; family?: string; }

export const BUILTIN_ALERTS: BuiltinAlert[] = [
  { key: 'crash', cap: 'crash', label: 'Crash (panic / abort / WDT)', hint: 'Guru Meditation, abort(), stack overflow, watchdog…' },
  { key: 'brownout', family: 'esp32', label: 'Brownout', hint: 'Brownout detector was triggered (power dip)', re: /Brownout detector/i },
  { key: 'reboot', cap: 'boots', label: 'Reboot', hint: 'The board booted again (boot line in the output)' },
  { key: 'silence', label: 'Silence', hint: 'No data from the board for the given seconds' },
];
const COOLDOWN_MS = 3000;

/**
 * Alerts: built-in rules (crash comes from the server's crash report; the
 * rest match live lines) + text patterns. One sound per rule every
 * COOLDOWN_MS at most, so a flood of errors doesn't become a flood of sounds.
 */
@Injectable({ providedIn: 'root' })
export class AlertsService {
  private ui = inject(UiService);
  private sound = inject(SoundService);
  private chips = inject(ChipsService);
  private store = inject(StoreService);
  private sync = inject(SetupSyncService);
  private last: Record<string, number> = {};   // "<panel>:<rule>" -> last time it sounded

  constructor() {
    this.store.onCreate(p => this.load(p));
    this.sync.register({
      key: 'alerts', label: 'Alerts', order: 50, local: ['sound'],
      count: p => (p.alerts().on ? 'on' : 'off') + ` · ${plural(p.alerts().custom.length, 'pattern')}`,
      countData: d => (d.on ? 'on' : 'off') + ` · ${plural((d.custom || []).length, 'pattern')}`,
      get: p => p.alerts(),
      set: (p, d) => {
        p.alerts.set(this.merge(p.alerts(), d));
        this.save(p);
      },
    });
  }

  private key(p: Panel): string { return `alerts.${p.idx}`; }

  /** stored / shared data over the current settings */
  private merge(cur: Alerts, d: any): Alerts {
    return {
      on: !!d.on,
      sound: d.sound !== false,
      builtin: { ...cur.builtin, ...(d.builtin || {}) },
      sounds: { ...cur.sounds, ...(d.sounds || {}) },
      silenceSec: d.silenceSec > 0 ? d.silenceSec : cur.silenceSec,
      custom: this.normCustom(d.custom),
    };
  }

  save(p: Panel): void {
    try { localStorage.setItem(this.key(p), JSON.stringify(p.alerts())); } catch { /* storage off */ }
    this.sync.push(p, 'alerts');
  }

  /** change some settings and keep them */
  update(p: Panel, changes: Partial<Alerts>): void {
    p.alerts.update(a => ({ ...a, ...changes }));
    this.save(p);
  }

  setBuiltin(p: Panel, key: string, on: boolean): void {
    this.update(p, { builtin: { ...p.alerts().builtin, [key]: on } });
  }

  setSound(p: Panel, key: string, sound: string): void {
    this.update(p, { sounds: { ...p.alerts().sounds, [key]: sound } });
    this.sound.play(sound);
  }

  setCustomSound(p: Panel, i: number, sound: string): void {
    this.update(p, { custom: p.alerts().custom.map((c, k) => (k === i ? { ...c, sound } : c)) });
    this.sound.play(sound);
  }

  private load(p: Panel): void {
    try {
      const d = JSON.parse(localStorage.getItem(this.key(p)) || 'null');
      if (d) p.alerts.set(this.merge(p.alerts(), d));
    } catch { /* corrupt json */ }
  }

  /** older versions stored plain strings */
  normCustom(list: any): CustomAlert[] {
    return (Array.isArray(list) ? list : [])
      .map((c: any) => (typeof c === 'string' ? { text: c, sound: 'warning' } : { text: String(c.text || ''), sound: c.sound || 'warning' }))
      .filter((c: CustomAlert) => c.text);
  }

  /** the built-in rules that apply to this console's chip */
  builtins(p: Panel): BuiltinAlert[] {
    const c = this.chips.chipOf(p);
    return BUILTIN_ALERTS.filter(r => (!r.cap || c.caps[r.cap]) && (!r.family || r.family === c.family));
  }

  addPattern(p: Panel): void {
    const t = p.alertNew().trim();
    if (!t || p.alerts().custom.some(c => c.text === t)) return;
    this.update(p, { custom: [...p.alerts().custom, { text: t, sound: p.alertNewSound() || 'warning' }] });
    p.alertNew.set('');
  }

  removePattern(p: Panel, i: number): void {
    this.update(p, { custom: p.alerts().custom.filter((_, k) => k !== i) });
  }

  resetCounts(p: Panel): void {
    p.alertCounts.set({});
    p.alertUnseen.set(0);
    p.crashes.set([]);
    const v = this.ui.crashView();
    if (v.open && v.panelIdx === p.idx) this.ui.closeCrash();
    const port = p.port();
    if (port) post(`/api/ports/${port}/crashes/clear`).catch(() => {});
  }

  /** a live line (alerts on) */
  check(p: Panel, line: string): void {
    if (!line) return;
    const plain = stripAnsi(line);
    const a = p.alerts();
    for (const r of this.builtins(p)) {
      const re = r.key === 'reboot' ? this.chips.bootRe(p) : r.re;
      if (re && a.builtin[r.key] && re.test(plain)) {
        this.fire(p, r.key, `${r.label.split('(')[0].trim()}: ${plain.trim()}`, a.sounds[r.key]);
      }
    }
    const low = plain.toLowerCase();
    for (const c of a.custom) {
      if (low.includes(c.text.toLowerCase())) this.fire(p, 'c:' + c.text, `${c.text}: ${plain.trim()}`, c.sound);
    }
  }

  fire(p: Panel, key: string, text: string, sound: string): void {
    p.alertCounts.update(c => ({ ...c, [key]: (c[key] || 0) + 1 }));
    if (p.drawer() !== 'alerts') p.alertUnseen.update(n => n + 1);
    const k = `${p.idx}:${key}`;
    const now = Date.now();
    if (this.last[k] && now - this.last[k] < COOLDOWN_MS) return;   // count, but stay quiet
    this.last[k] = now;
    this.ui.showToast(`${p.name()} — ${text.length > 90 ? text.slice(0, 89) + '…' : text}`);
    // restart the bell animation
    p.alertRing.set(false);
    this.ui.afterRender(() => {
      p.alertRing.set(true);
      setTimeout(() => p.alertRing.set(false), 1900);
    });
    if (p.alerts().sound) this.sound.play(sound);
  }

  /** once per second: the silence rule */
  checkSilence(p: Panel): void {
    const st = p.stats;
    const a = p.alerts();
    if (!(p.connected() && a.on && a.builtin['silence'] && !st.silenceFired)) return;
    const idle = Date.now() - (st.lastLineT || p.connT() || Date.now());
    if (idle > Math.max(1, a.silenceSec || 10) * 1000) {
      st.silenceFired = true;   // once per silence period
      this.fire(p, 'silence', `No data for ${Math.round(idle / 1000)} s`, a.sounds['silence']);
    }
  }
}
