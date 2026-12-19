import { Injectable, computed, inject, signal } from '@angular/core';
import { ConfirmService } from './confirm';
import { AppDataInfo, DesktopService } from './desktop';
import { UiService } from './ui';

/** 1536 → "1.5 KB" */
export function fmtBytes(b: number): string {
  if (b < 1024) return `${b} B`;
  if (b < 1024 * 1024) return `${(b / 1024).toFixed(1)} KB`;
  if (b < 1024 ** 3) return `${(b / 1024 ** 2).toFixed(1)} MB`;
  return `${(b / 1024 ** 3).toFixed(2)} GB`;
}

/**
 * The app's own folders on this PC (desktop window only: the commands live
 * in desktop.rs, never over HTTP, so a phone or browser on the LAN has none
 * of this). An app-level panel like Workspaces, plus the one-time notice
 * telling where the data is kept.
 */
@Injectable({ providedIn: 'root' })
export class AppDataService {
  private ui = inject(UiService);
  private desktop = inject(DesktopService);
  private confirm = inject(ConfirmService);

  readonly info = signal<AppDataInfo | null>(null);
  readonly total = computed(() => (this.info()?.folders ?? []).reduce((s, f) => s + f.bytes, 0));
  /** first-run notice on screen */
  readonly notice = signal(false);
  /** delete accepted: the app is closing */
  readonly closing = signal(false);

  /** only the desktop window can see or delete its folders */
  get available(): boolean {
    return !!this.desktop.api;
  }

  /** once per user (a marker in the data folder, so other windows and later runs skip it) */
  async checkNotice(): Promise<void> {
    const api = this.desktop.api;
    if (!api) return;
    if (await api.app_data_notice().catch(() => false)) this.notice.set(true);
    this.refresh();   // the size in the side menu
  }

  dismissNotice(): void {
    this.notice.set(false);
  }

  /** side menu / notice: open the panel (closes whatever is open over the consoles) */
  open(): void {
    if (!this.available) return;
    this.notice.set(false);
    this.refresh();
    this.ui.openAppDrawer('data');
  }

  close(): void {
    this.ui.appDrawer.set(null);
  }

  /** small windows: ‹ goes back to the menu of the console on screen */
  back(): void {
    this.ui.backToMenu();
  }

  async refresh(): Promise<void> {
    const api = this.desktop.api;
    if (!api) return;
    try { this.info.set(await api.app_data_info()); } catch { this.info.set(null); }
  }

  async openFolder(kind: string): Promise<void> {
    const api = this.desktop.api;
    if (api && !(await api.app_data_open(kind).catch(() => false))) this.ui.showToast('Could not open the folder');
  }

  async wipe(): Promise<void> {
    const api = this.desktop.api;
    if (!api) return;
    const logs = this.info()?.logs;
    const ok = await this.confirm.ask({
      title: 'Delete app data', ok: 'DELETE AND EXIT', danger: true,
      message: 'This deletes everything JANN Terminal keeps on this PC: the consoles and their setup (filters, '
        + 'colors, quick commands, alerts), presets, saved workspaces, attached .elf copies and the window '
        + 'preferences. The app then closes; the next start is like the first one. '
        + `Session logs and CSV recordings ${logs ? `in ${logs} ` : ''}are kept.`,
    });
    if (!ok) return;
    this.closing.set(true);
    const err = await api.app_data_wipe().catch(e => String(e));
    if (err) {
      this.closing.set(false);
      this.ui.showToast(`Not deleted: ${err}`);
    }
  }
}
