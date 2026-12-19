import { Injectable, inject, signal } from '@angular/core';
import { getJson } from './api';
import { ChartsService } from './charts';
import { Panel } from './panel.model';
import { StoreService } from './store';
import { TerminalService } from './terminal';
import { UiService } from './ui';
import { copyText } from './util';
import { WindowFrame } from './window-frame';

export interface HostAddrs {
  /** <hostname>.local:port */
  nameAddr: string;
  /** <ip>:port */
  ipAddr: string;
}

/**
 * App-wide behaviour that is not about one feature: the host addresses in the
 * header, the theme, keyboard shortcuts and clearing drop highlights when a
 * drag ends anywhere.
 */
@Injectable({ providedIn: 'root' })
export class AppShellService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private terminal = inject(TerminalService);
  private charts = inject(ChartsService);
  private frame = inject(WindowFrame);

  readonly host = signal<HostAddrs>({ nameAddr: '', ipAddr: '' });
  /** the address chip just copied ('name' | 'ip' | '') */
  readonly copied = signal('');

  constructor() {
    // the desktop window's border in the same theme
    this.frame.setTheme(this.ui.theme());
    this.installKeyboard();
  }

  async loadHost(): Promise<void> {
    const port = location.port || (location.protocol === 'https:' ? '443' : '80');
    let ip = location.hostname, mdns = '', mdnsPort = port;
    try {
      const d = await getJson('/api/host');
      ip = d.ip || location.hostname;
      mdns = d.mdns_host || '';
      mdnsPort = d.mdns_port || port;
    } catch { /* keep fallbacks */ }
    this.host.set({ nameAddr: mdns ? `${mdns}:${mdnsPort}` : '', ipAddr: `${ip}:${port}` });
  }

  async copyAddr(which: 'name' | 'ip'): Promise<void> {
    const h = this.host();
    const text = which === 'name' ? h.nameAddr : h.ipAddr;
    if (!text) return;
    await copyText(text);
    this.copied.set(which);
    setTimeout(() => { if (this.copied() === which) this.copied.set(''); }, 1200);
  }

  hostTitle(): string {
    const h = this.host();
    return 'Open from another device: ' + [h.nameAddr, h.ipAddr].filter(Boolean).join('  ·  ') + ' (click to copy)';
  }

  // ── Theme (class "theme-light" on <html>) ──
  toggleTheme(): void {
    const t = this.ui.theme() === 'light' ? 'dark' : 'light';
    this.ui.theme.set(t);
    this.terminal.applyTheme();
    // uPlot paints axes on a canvas: rebuild the visible charts (after the new colors apply)
    for (const p of this.store.panels()) {
      const f = p.activeFilter();
      if (f && f.chart.on()) this.charts.mount(p, f);
    }
    this.frame.setTheme(t);
  }

  /** a drag ended somewhere (dropped elsewhere, Esc, left the window): clear every drop highlight */
  clearDrops(): void {
    for (const p of this.store.panels()) {
      p.panelDrag.set(false);
      p.elfDrag.set(false);
      p.dragKey.set(null);
      p.dragOver.set(false);
    }
  }

  clearPanelDrops(): void {
    for (const p of this.store.panels()) p.panelDrag.set(false);
  }

  /** the console the keyboard shortcuts act on */
  private keyPanel(): Panel | undefined {
    return this.store.panelById(this.ui.isMobile() ? this.ui.activeTab() : this.ui.focusedPanel()) || this.store.panels()[0];
  }

  // Capture-phase listeners (host bindings can't do capture): xterm swallows
  // Ctrl+F when focused, and Enter / Space must reach role="button" first.
  private installKeyboard(): void {
    // Enter / Space activate the custom role="button" controls (native buttons already do)
    document.addEventListener('keydown', e => {
      if (e.key !== 'Enter' && e.key !== ' ') return;
      const t = e.target as HTMLElement;
      if (!t || t.getAttribute('role') !== 'button' || t.tagName === 'BUTTON') return;
      e.preventDefault();
      e.stopPropagation();
      t.click();
    }, true);
    // Ctrl+F search / F3 next, Ctrl +/−/0 font, Esc clears chart cursors — on
    // the last used console.
    window.addEventListener('keydown', e => {
      const p = this.keyPanel();
      if (!p) return;
      const target = e.target as HTMLElement;
      const ctrl = (e.ctrlKey || e.metaKey) && !e.altKey;
      if (ctrl && ['+', '=', '-', '_', '0'].includes(e.key)) {
        if (target.closest && target.closest('input, textarea, select')) return;
        e.preventDefault();   // console font instead of the webview's page zoom
        if (e.key === '0') this.terminal.resetFontSize(p);
        else this.terminal.setFontSize(p, p.fontSize() + (e.key === '-' || e.key === '_' ? -1 : 1));
        return;
      }
      if (ctrl && e.key.toLowerCase() === 'f') {
        e.preventDefault();
        this.terminal.openSearch(p);
      } else if (e.key === 'Escape' && !p.search.open()) {
        const ch = p.activeFilter()?.chart;
        if (ch && ch.on() && (ch.marks().a || ch.marks().b)) this.charts.clearMarks(ch);
      } else if (e.key === 'F3' && p.search.open()) {
        e.preventDefault();
        this.terminal.searchStep(p, e.shiftKey ? -1 : 1);
      }
    }, true);
  }
}
