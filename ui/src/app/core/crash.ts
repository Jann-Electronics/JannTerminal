import { Injectable, computed, inject } from '@angular/core';
import { enc, post, postForm } from './api';
import { AlertsService } from './alerts';
import { ChipsService } from './chips';
import { DesktopService } from './desktop';
import { CrashFrame, CrashReport, Panel } from './panel.model';
import { StoreService } from './store';
import { UiService } from './ui';
import { copyText } from './util';

/**
 * Crash reports (the server collects and decodes them with the console's
 * .elf; one report pops up here) and the .elf itself.
 */
@Injectable({ providedIn: 'root' })
export class CrashService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private alerts = inject(AlertsService);
  private chips = inject(ChipsService);
  private desktop = inject(DesktopService);

  /** the console whose report is shown */
  readonly panel = computed(() => this.store.panelById(this.ui.crashView().panelIdx));
  /** the report shown (null = modal closed or nothing to show) */
  readonly report = computed<CrashReport | null>(() => {
    const v = this.ui.crashView();
    return (v.open && this.panel()?.crashes()[v.index]) || null;
  });

  add(p: Panel, report: CrashReport, show: boolean): void {
    if (!report || p.crashes().some(c => c.id === report.id)) return;
    p.crashes.update(list => [...list, report].slice(-10));
    // a core dump read from the flash is an old crash: no alert, and it opens only for the viewer who asked
    // one found in an opened log file is history too: listed (status bar ⚠), never alerted or opened
    if (report.source === 'log') return;
    if (report.source === 'coredump') {
      if (show && p.wantCoredump) this.open(p, p.crashes().length - 1);
      p.wantCoredump = false;
      return;
    }
    if (show) {
      const a = p.alerts();
      if (a.on && a.builtin['crash']) this.alerts.fire(p, 'crash', 'Crash: ' + (report.reason || ''), a.sounds['crash']);
      this.open(p, p.crashes().length - 1);
    }
  }

  open(p: Panel, index: number): void {
    this.ui.crashView.set({ open: true, panelIdx: p.idx, index });
  }

  /** previous / next report of the same console */
  step(dir: number): void {
    this.ui.crashView.update(v => ({ ...v, index: v.index + dir }));
  }

  /** status bar ⚠: open the last one, or close it */
  toggle(p: Panel): void {
    const v = this.ui.crashView();
    if (v.open && v.panelIdx === p.idx) { this.ui.closeCrash(); return; }
    p.sideOpen.set(false);
    p.setDrawer(null);
    this.open(p, p.crashes().length - 1);
  }

  /** frames from the project / its libraries (not ESP-IDF, toolchain or ROM) */
  isAppFrame(f: CrashFrame): boolean {
    return !!f.file && !/^(esp-idf|framework-arduinoespressif32|include\/c\+\+)\//.test(f.file) && !f.file.includes('/include/c++/');
  }

  async copy(): Promise<void> {
    const r = this.report();
    if (!r) return;
    const lines = [`${r.reason}`, `${r.time} · ${r.port}${r.fault_addr ? ' · ' + r.fault_addr : ''}${r.elf ? ' · ELF: ' + r.elf : ''}`];
    if (r.elf_match === false) lines.push('WARNING: the .elf does not match the firmware that crashed');
    if (r.frames.length) {
      lines.push('', 'Stack:');
      for (const f of r.frames) lines.push(`  ${f.kind.padStart(4)} ${f.addr}: ${f.func || '??'}${f.file ? ` at ${f.file}:${f.line}` : ''}`);
    }
    lines.push('', 'Raw output:', r.text);
    await copyText(lines.join('\n'));
    this.ui.showToast('Crash report copied');
  }

  // ── Firmware .elf ──
  // Desktop app: native dialog and the file is used from where it is (a
  // rebuilt .elf is picked up by itself). Browser: a copy is uploaded.

  /** native dialog in the desktop app; false = the caller opens its file input */
  async pickNative(p: Panel): Promise<boolean> {
    const api = this.desktop.api;
    if (!api || !api.pick_elf_path) return false;
    const path = await api.pick_elf_path();
    if (!path) return true;
    const d = await post(`/api/slots/${p.idx}/elf/path?path=${enc(path)}`);
    this.ui.showToast(d.ok ? `ELF loaded: ${d.name}` : `Error: ${d.msg}`);
    return true;
  }

  isElfFile(f: File | null | undefined): boolean {
    return !!f && /\.(elf|axf|out)$/i.test(f.name);
  }

  /** dropped on the ELF section */
  async drop(e: DragEvent, p: Panel): Promise<void> {
    p.elfDrag.set(false);
    p.panelDrag.set(false);   // this drop does not reach the console (stopped here)
    const f = e.dataTransfer && e.dataTransfer.files[0];
    if (!f) return;
    if (!this.isElfFile(f)) { this.ui.showToast(`Not an .elf file: ${f.name}`); return; }
    await this.send(p, f);
  }

  /** dropped anywhere on a console: only .elf files are taken */
  async dropOnPanel(e: DragEvent, p: Panel): Promise<void> {
    p.panelDrag.set(false);
    const f = e.dataTransfer && e.dataTransfer.files[0];
    if (!this.isElfFile(f) || !this.chips.can(p, 'elf')) return;
    await this.send(p, f!);
  }

  /** a file dragged over a console: an .elf (decodes its crashes) or a log (opens it); the name is only known
   *  on drop */
  panelDragOver(e: DragEvent, p: Panel): void {
    const types = e.dataTransfer ? [...e.dataTransfer.types] : [];
    // the flash panel and the ELF section have their own drop zones
    if (!types.includes('Files') || p.showFlash() || p.drawer() === 'elf') return;
    e.preventDefault();
    p.panelDrag.set(true);
  }

  panelDragLeave(e: DragEvent, p: Panel): void {
    if (!(e.currentTarget as HTMLElement).contains(e.relatedTarget as Node)) p.panelDrag.set(false);
  }

  async send(p: Panel, file: File): Promise<void> {
    const fd = new FormData();
    fd.append('file', file);
    this.ui.showToast(`Uploading ${file.name}…`);
    const d = await postForm(`/api/slots/${p.idx}/elf`, fd);
    this.ui.showToast(d.ok ? `ELF loaded: ${d.name}` : `Error: ${d.msg}`);
  }

  async clear(p: Panel): Promise<void> {
    await post(`/api/slots/${p.idx}/elf/clear`);
    p.elf.set(null);
  }
}
