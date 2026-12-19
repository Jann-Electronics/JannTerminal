import { ConfirmService } from './confirm';
import { Injectable, computed, inject, signal } from '@angular/core';
import { enc, getJson, post, postJson } from './api';
import { ConnectionService } from './connection';
import { DesktopService } from './desktop';
import { Panel } from './panel.model';
import { SetupSection, SetupSyncService } from './setup-sync';
import { UiService } from './ui';
import { readFileText, safeName } from './util';

const SEC_NAMES: Record<string, string> = {
  filters: 'filters', highlights: 'colors', quick: 'quick cmds', serial: 'serial', alerts: 'alerts', view: 'view', chip: 'chip',
};

export interface PresetInfo { name: string; saved: string; sections: string[]; }

/** Presets: a library of console setups kept by the server; new consoles can start from one. */
@Injectable({ providedIn: 'root' })
export class PresetsService {
  private ui = inject(UiService);
  private sync = inject(SetupSyncService);
  private conn = inject(ConnectionService);
  private desktop = inject(DesktopService);
  private confirm = inject(ConfirmService);

  readonly list = signal<PresetInfo[]>([]);
  /** the "+" chooser position (null = closed) */
  readonly menu = signal<{ x: number; y: number } | null>(null);
  /** "save this console as preset" form */
  readonly name = signal('');
  /** sections left out of the preset (every one is in until unticked) */
  readonly unpicked = signal<Record<string, boolean>>({});
  readonly anyPicked = computed(() => this.sections.some(s => !this.unpicked()[s.key]));

  get sections(): SetupSection[] { return this.sync.all; }

  secName(key: string): string { return SEC_NAMES[key] || key; }

  sectionsText(pr: PresetInfo): string { return pr.sections.map(k => this.secName(k)).join(' · '); }

  isPicked(key: string): boolean { return !this.unpicked()[key]; }

  setPicked(key: string, on: boolean): void {
    this.unpicked.update(m => ({ ...m, [key]: !on }));
  }

  private exists(name: string): boolean {
    return this.list().some(x => x.name.toLowerCase() === name.toLowerCase());
  }

  private askReplace(name: string): Promise<boolean> {
    return this.confirm.ask({ title: 'Replace preset', message: `A preset named "${name}" already exists. Replace it?`, ok: 'REPLACE' });
  }

  async refresh(): Promise<void> {
    try { this.list.set(await getJson('/api/presets')); } catch { this.list.set([]); }
  }

  async save(p: Panel): Promise<void> {
    const name = this.name().trim() || p.name();
    const sections: Record<string, any> = {};
    for (const s of this.sections) if (this.isPicked(s.key)) sections[s.key] = this.sync.syncData(s.key, p);
    if (!Object.keys(sections).length) return;
    await this.refresh();
    if (this.exists(name) && !(await this.askReplace(name))) return;
    const d = await postJson('/api/presets/save', { name, sections });
    this.ui.showToast(d.ok ? `Preset "${name}" saved` : `Error: ${d.msg}`);
    this.name.set('');
    this.refresh();
  }

  async apply(p: Panel, name: string): Promise<void> {
    const d = await post(`/api/presets/apply?slot=${p.idx}&name=${enc(name)}`);
    if (!d.ok) { this.ui.showToast(`Error: ${d.msg}`); return; }
    const conn = d.sections.includes('serial') && p.connected() ? ' · serial applies on the next connection' : '';
    this.ui.showToast(`Preset "${name}" applied to ${p.name()}${conn}`);
    this.ui.afterRender(() => p.fit?.fit());
  }

  async remove(name: string): Promise<void> {
    if (!(await this.confirm.ask({ title: 'Delete preset', message: `Delete the preset "${name}"?`, ok: 'DELETE', danger: true }))) return;
    await post(`/api/presets/delete?name=${enc(name)}`);
    this.refresh();
  }

  async exportOne(name: string): Promise<void> {
    const doc = await getJson(`/api/presets/get?name=${enc(name)}`);
    if (!doc.sections) { this.ui.showToast('Preset not found'); return; }
    const file = `${safeName(name) || 'preset'}.jann-preset.json`;
    const path = await this.desktop.saveText(file, JSON.stringify(doc, null, 2) + '\n', 'JANN preset (*.json)', 'application/json');
    this.ui.showToast(this.desktop.savedMessage('Preset', file, path));
  }

  /** import = add to the library (old profile exports work too) */
  async importFile(file: File): Promise<void> {
    try {
      const doc = JSON.parse(await readFileText(file));
      if (!doc || (doc.type !== 'preset' && doc.type !== 'profile') || typeof doc.sections !== 'object') throw new Error('not a JANN Terminal preset');
      const name = String(doc.name || '').trim() || file.name.replace(/\.jann-(preset|profile)\.json$|\.json$/i, '');
      await this.refresh();
      if (this.exists(name) && !(await this.askReplace(name))) return;
      const d = await postJson('/api/presets/save', { name, sections: doc.sections });
      this.ui.showToast(d.ok ? `Preset "${name}" imported` : `Error: ${d.msg}`);
      this.refresh();
    } catch (err: any) {
      this.ui.showToast(`Invalid preset: ${err.message}`);
    }
  }

  /** "+": no presets → a new empty console; else the small chooser under the button */
  async onAddClick(anchor: DOMRect): Promise<void> {
    if (this.menu()) { this.menu.set(null); return; }
    await this.refresh();
    if (!this.list().length) { this.conn.addConsole(); return; }
    this.menu.set({ x: Math.max(8, Math.min(anchor.left, window.innerWidth - 248)), y: anchor.bottom + 4 });
  }

  addConsole(preset = ''): void {
    this.menu.set(null);
    this.conn.addConsole(preset);
  }
}
