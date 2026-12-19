import { ConfirmService } from './confirm';
import { Injectable, inject, signal } from '@angular/core';
import { enc, getJson, post, postJson } from './api';
import { DesktopService } from './desktop';
import { LayoutService } from './layout';
import { StoreService } from './store';
import { UiService } from './ui';
import { readFileText, safeName } from './util';

export interface WorkspaceInfo { name: string; saved: string; consoles: string[]; }
export interface WorkspaceReport { console: string; status: string; port?: string; msg?: string; }

/** Workspaces (server side): every console's name, setup and board, saved and restored at once. */
@Injectable({ providedIn: 'root' })
export class WorkspacesService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private desktop = inject(DesktopService);
  private layout = inject(LayoutService);
  private confirm = inject(ConfirmService);

  readonly name = signal('');
  readonly list = signal<WorkspaceInfo[]>([]);
  /** a workspace file read from disk, waiting for LOAD */
  readonly imported = signal<any>(null);
  readonly fileName = signal('');
  readonly report = signal<WorkspaceReport[] | null>(null);

  /** header button: open / close the app-level panel */
  toggle(): void {
    if (this.ui.appDrawer() === 'workspace') { this.ui.appDrawer.set(null); return; }
    this.imported.set(null);
    this.report.set(null);
    this.refresh();
    this.ui.openAppDrawer('workspace');
  }

  /** small windows: ‹ goes back to the menu of the console on screen */
  back(): void {
    this.ui.backToMenu();
  }

  async refresh(): Promise<void> {
    try { this.list.set(await getJson('/api/workspaces')); } catch { this.list.set([]); }
  }

  async save(): Promise<void> {
    const name = this.name().trim();
    if (!name) return;
    if (this.list().some(w => w.name.toLowerCase() === name.toLowerCase()) && !(await this.confirm.ask({ title: 'Replace workspace', message: `A workspace named "${name}" already exists. Replace it?`, ok: 'REPLACE' }))) return;
    const d = await post(`/api/workspaces/save?name=${enc(name)}`);
    this.ui.showToast(d.ok ? `Workspace "${name}" saved` : `Error: ${d.msg}`);
    this.refresh();
  }

  async exportFile(): Promise<void> {
    const name = this.name().trim() || 'workspace';
    const doc = await getJson(`/api/workspaces/current?name=${enc(name)}`);
    doc.viewMode = this.ui.viewMode();   // a convenience, applied on import
    const file = `${safeName(name) || 'workspace'}.jann-workspace.json`;
    const path = await this.desktop.saveText(file, JSON.stringify(doc, null, 2) + '\n', 'JANN workspace (*.json)', 'application/json');
    this.ui.showToast(this.desktop.savedMessage('Workspace', file, path));
  }

  /** loading replaces the current consoles: ask if boards would be disconnected */
  private async confirmReplace(what: string): Promise<boolean> {
    const panels = this.store.panels();
    const busy = panels.filter(p => p.connected() || p.reconnecting());
    if (!busy.length) return true;
    return this.confirm.ask({
      title: 'Load workspace', ok: 'LOAD', danger: true,
      message: `Load ${what}? It replaces the current ${panels.length} console(s) and disconnects `
        + busy.map(p => `${p.name()} (${p.port()})`).join(', ') + '.',
    });
  }

  private showReport(d: any, name: string): void {
    if (!d.ok) { this.ui.showToast(`Error: ${d.msg}`); return; }
    const report: WorkspaceReport[] = d.report;
    this.report.set(report);
    const ok = report.filter(r => r.status === 'connected').length;
    const miss = report.filter(r => r.status === 'missing').map(r => r.console);
    this.ui.showToast(`${name}: ${report.length} console(s) · ${ok} connected` + (miss.length ? ` · not found: ${miss.join(', ')}` : ''));
  }

  async load(name: string): Promise<void> {
    if (!(await this.confirmReplace(`"${name}"`))) return;
    const d = await post(`/api/workspaces/load?name=${enc(name)}`);
    this.name.set(name);
    this.showReport(d, name);
  }

  async remove(name: string): Promise<void> {
    if (!(await this.confirm.ask({ title: 'Delete workspace', message: `Delete the workspace "${name}"?`, ok: 'DELETE', danger: true }))) return;
    await post(`/api/workspaces/delete?name=${enc(name)}`);
    this.refresh();
  }

  async readFile(file: File): Promise<void> {
    try {
      const doc = JSON.parse(await readFileText(file));
      if (!doc || doc.type !== 'workspace' || !Array.isArray(doc.consoles)) throw new Error('not a JANN Terminal workspace');
      this.imported.set(doc);
      this.fileName.set(file.name);
      this.report.set(null);
    } catch (err: any) {
      this.imported.set(null);
      this.ui.showToast(`Invalid workspace: ${err.message}`);
    }
  }

  importedNames(): string {
    return (this.imported()?.consoles || []).map((c: any, i: number) => c.label || 'B' + (i + 1)).join(' · ');
  }

  async applyImported(): Promise<void> {
    const doc = this.imported();
    if (!doc || !(await this.confirmReplace(`"${doc.name || this.fileName()}"`))) return;
    const d = await postJson('/api/workspaces/apply', doc);
    if (d.ok && (doc.viewMode === 'grid' || doc.viewMode === 'single')) this.layout.setViewMode(doc.viewMode);
    this.name.set(doc.name || '');
    this.imported.set(null);
    this.showReport(d, doc.name || this.fileName());
  }
}
