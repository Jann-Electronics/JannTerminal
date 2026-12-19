import { Injectable, computed, effect, inject, signal } from '@angular/core';
import { getJson, post } from './api';
import { AppShellService } from './app-shell';
import { ConfirmService } from './confirm';
import { DesktopService } from './desktop';
import { LayoutService } from './layout';
import { StoreService } from './store';
import { UiService } from './ui';
import { fileStamp, humanStamp, nowTs, pad2 } from './util';

export interface BenchStats {
  /** epoch ms (server clock): connected, or the counters reset */
  since: number;
  boots: number;
  last_boot: number;
  recent: { t: number; reason: string }[];
  /** boots by reset reason */
  reasons: Record<string, number>;
  crashes: number;
  brownouts: number;
  reconnects: number;
  lines: number;
  last_line: { t: number; text: string } | null;
}

export interface BenchBoard {
  slot: number;
  name: string;
  port: string | null;
  chip: string | null;
  connected: boolean;
  reconnecting: boolean;
  /** null: no board in this console */
  stats: BenchStats | null;
}

export interface BenchData {
  /** the server's clock when it answered */
  now: number;
  boards: BenchBoard[];
}

/** while the panel is open, the numbers are read again this often */
const POLL_MS = 2000;

/** "2:03:04", "1 d 2:03:04", "3:04" */
export function fmtDuration(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  const d = Math.floor(s / 86400), h = Math.floor((s % 86400) / 3600), m = Math.floor((s % 3600) / 60), sec = s % 60;
  const hms = h || d ? `${h}:${pad2(m)}:${pad2(sec)}` : `${m}:${pad2(sec)}`;
  return d ? `${d} d ${hms}` : hms;
}

/** "now", "12 s ago", "5 min ago", "2 h ago" */
export function fmtAge(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 2) return 'now';
  if (s < 60) return `${s} s ago`;
  if (s < 3600) return `${Math.floor(s / 60)} min ago`;
  if (s < 86400) return `${Math.floor(s / 3600)} h ago`;
  return `${Math.floor(s / 86400)} d ago`;
}

/** "POWERON ×1 · SW_CPU_RESET ×2", most frequent first */
export function fmtReasons(r: Record<string, number>): string {
  return Object.entries(r).sort((a, b) => b[1] - a[1]).map(([k, n]) => `${k} ×${n}`).join(' · ');
}

/**
 * Bench summary: every console's board in one place (uptime, resets by
 * reason, crashes, brownouts, reconnects, the last line). The server counts
 * them, so every viewer sees the same numbers; this page reads them while the
 * panel is open, and writes them as a Markdown report.
 */
@Injectable({ providedIn: 'root' })
export class BenchService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private layout = inject(LayoutService);
  private desktop = inject(DesktopService);
  private confirm = inject(ConfirmService);
  private shell = inject(AppShellService);

  readonly data = signal<BenchData | null>(null);
  /** server clock − this device's clock, from the last answer */
  private readonly skew = signal(0);
  readonly isOpen = computed(() => this.ui.appDrawer() === 'bench');
  /** the server's clock now, ticking every second */
  readonly now = computed(() => this.ui.nowTick() + this.skew());

  private timer: ReturnType<typeof setInterval> | undefined;

  constructor() {
    effect(() => {
      clearInterval(this.timer);
      if (this.isOpen()) this.timer = setInterval(() => this.refresh(), POLL_MS);
    });
  }

  /** header / menu button: open or close the app-level panel */
  toggle(): void {
    if (this.isOpen()) { this.close(); return; }
    this.refresh();
    this.ui.openAppDrawer('bench');
  }

  close(): void {
    this.ui.appDrawer.set(null);
  }

  /** small windows: ‹ goes back to the menu of the console on screen */
  back(): void {
    this.ui.backToMenu();
  }

  async refresh(): Promise<void> {
    try {
      const d = await getJson('/api/bench');
      if (!d || !Array.isArray(d.boards)) return;
      this.skew.set(d.now - Date.now());
      this.data.set(d);
    } catch { /* server away: keep the last numbers */ }
  }

  /** show that console (small windows: the panel closes, so the console is visible) */
  show(b: BenchBoard): void {
    this.layout.selectTab(b.slot);
    if (this.ui.isMobile()) this.close();
  }

  /** up since the last boot, else since connected */
  up(st: BenchStats): number {
    return this.now() - (st.last_boot || st.since);
  }

  async reset(): Promise<void> {
    const ok = await this.confirm.ask({
      title: 'Reset the counters',
      message: 'Boots, crashes, brownouts, reconnects and lines start from zero on every board, for every viewer. The consoles and their crash lists are not touched.',
      ok: 'RESET',
      danger: true,
    });
    if (!ok) return;
    await post('/api/bench/reset');
    this.refresh();
  }

  async exportReport(): Promise<void> {
    await this.refresh();
    const file = `bench_${fileStamp()}.md`;
    const path = await this.desktop.saveText(file, this.report(), 'Markdown report (*.md)', 'text/markdown;charset=utf-8');
    this.ui.showToast(this.desktop.savedMessage('Report', file, path));
  }

  /** the summary as Markdown: a table of every board, then each one's resets, crashes and last line */
  report(): string {
    const d = this.data();
    const boards = d?.boards || [];
    const now = this.now();
    const local = (t: number) => t - this.skew();
    const time = (t: number) => nowTs(local(t)).slice(0, 8);
    const cell = (s: string) => s.replace(/\|/g, '\\|');
    const host = this.shell.host();
    const out = [
      '# Bench report',
      '',
      `- Generated: ${humanStamp(new Date(local(now)))}`,
    ];
    if (host.nameAddr || host.ipAddr) out.push(`- Server: ${[host.nameAddr, host.ipAddr].filter(Boolean).join(' · ')}`);
    out.push(`- Boards: ${boards.filter(b => b.connected).length} connected of ${boards.filter(b => b.stats).length}`, '');
    out.push('| Board | Port | State | Since | Up | Boots | Crashes | Brownouts | Reconnects | Lines |');
    out.push('|---|---|---|---|---|---:|---:|---:|---:|---:|');
    for (const b of boards) {
      const st = b.stats;
      const state = b.connected ? 'connected' : b.reconnecting ? 'reconnecting' : st ? 'disconnected' : 'no board';
      out.push(`| ${cell(b.name)} | ${b.port || '—'} | ${state} | ${st ? time(st.since) : '—'} | ${st && b.connected ? fmtDuration(this.up(st)) : '—'}`
        + ` | ${st?.boots ?? '—'} | ${st?.crashes ?? '—'} | ${st?.brownouts ?? '—'} | ${st?.reconnects ?? '—'} | ${st?.lines ?? '—'} |`);
    }
    for (const b of boards) {
      const st = b.stats;
      if (!st) continue;
      out.push('', `## ${b.name}${b.port ? ` (${b.port})` : ''}`, '');
      out.push(`- Counting since: ${humanStamp(new Date(local(st.since)))}`);
      out.push(`- Resets: ${fmtReasons(st.reasons) || 'none'}`);
      if (st.recent.length) out.push(`- Last resets: ${st.recent.map(r => `${time(r.t)} ${r.reason}`).join(', ')}`);
      const crashes = this.store.panelById(b.slot)?.crashes() || [];
      if (crashes.length) {
        out.push('- Crash reports kept in the console:');
        for (const c of crashes) {
          const f = c.frames.find(fr => fr.func);
          const at = f ? ` at ${f.func}${f.file ? ` (${f.file}:${f.line})` : ''}` : '';
          out.push(`  - ${c.time} ${c.reason}${at}${c.source === 'coredump' ? ' (core dump)' : ''}`);
        }
      }
      if (st.last_line) out.push(`- Last line (${fmtAge(now - st.last_line.t)}): \`${st.last_line.text.replace(/`/g, "'")}\``);
    }
    return out.join('\n') + '\n';
  }
}
