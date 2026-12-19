import { Injectable, computed, inject, signal } from '@angular/core';
import { ClaudeInfo, DesktopService } from './desktop';
import { UiService } from './ui';
import { copyText } from './util';

/**
 * MCP: an app-level panel (desktop window only, the commands live in
 * desktop.rs / claude.rs) with what any AI agent needs to use the consoles,
 * and one-click registration in Claude Code and Claude Desktop.
 */
@Injectable({ providedIn: 'root' })
export class McpService {
  private ui = inject(UiService);
  private desktop = inject(DesktopService);

  readonly info = signal<ClaudeInfo | null>(null);
  /** the client being registered */
  readonly busy = signal<'' | 'code' | 'desktop'>('');
  /** the entry any MCP client takes (most launch a command) */
  readonly json = computed(() => {
    const i = this.info();
    if (!i) return '';
    const entry: Record<string, unknown> = { command: i.exe, args: ['--mcp'] };
    if (i.url) entry['env'] = { JANN_URL: i.url };
    return JSON.stringify({ jann: entry }, null, 2);
  });

  get available(): boolean {
    return !!this.desktop.api;
  }

  open(): void {
    if (!this.available) return;
    this.refresh();
    this.ui.openAppDrawer('mcp');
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
    try { this.info.set(await api.claude_status()); } catch { this.info.set(null); }
  }

  async register(target: 'code' | 'desktop'): Promise<void> {
    const api = this.desktop.api;
    if (!api || this.busy()) return;
    this.busy.set(target);
    try {
      this.info.set(await api.claude_register(target));
      this.ui.showToast(target === 'code'
        ? 'Registered in Claude Code: start a new Claude Code session to use it'
        : 'Registered in Claude Desktop: restart Claude Desktop to use it');
    } catch (e) {
      this.ui.showToast(`Not registered: ${e}`);
    } finally {
      this.busy.set('');
    }
  }

  async copy(text: string): Promise<void> {
    await copyText(text);
    this.ui.showToast('Copied');
  }
}
