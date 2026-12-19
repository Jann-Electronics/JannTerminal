import { DOCUMENT, Injectable, effect, inject, signal } from '@angular/core';
import { invoke, isTauri } from '@tauri-apps/api/core';

export type ResizeEdge = 'North' | 'NorthWest' | 'NorthEast';

const EDGE_CMD: Record<ResizeEdge, string> = {
  North: 'top',
  NorthWest: 'topleft',
  NorthEast: 'topright',
};

/**
 * The desktop window's own title bar, over the commands of desktop/src/window.rs. The app's bar calls `barDown` on
 * mousedown and puts `<app-window-controls />` at its end.
 *
 * `custom` is a signal because the answer comes from Rust: on Linux, or when the native caption was asked for, the
 * page doesn't draw it. In a browser there is no window: `custom` is false, except with `?frame` in the URL, which
 * shows the bar to work on it (the buttons do nothing). While the page draws the bar, <html> has the `win-frame`
 * class.
 */
@Injectable({ providedIn: 'root' })
export class WindowFrame {
  private readonly desktop = isTauri();
  /** The page draws the title bar and its buttons */
  readonly custom = signal(!this.desktop && new URLSearchParams(location.search).has('frame'));
  readonly maximized = signal(false);
  private lastDown = 0;

  constructor() {
    const doc = inject(DOCUMENT);
    effect(() => doc.documentElement.classList.toggle('win-frame', this.custom()));
    if (!this.desktop) return;
    void this.call<boolean>('window_frame').then((f) => {
      this.custom.set(!!f);
      if (f) void this.syncMaximized();
    });
    window.addEventListener('resize', () => {
      if (this.custom()) void this.syncMaximized();
    });
  }

  minimize() {
    void this.call('window_cmd', { cmd: 'minimize' });
  }

  toggleMaximize() {
    void this.call('window_cmd', { cmd: this.maximized() ? 'restore' : 'maximize' });
  }

  close() {
    void this.call('window_cmd', { cmd: 'close' });
  }

  /** Resize from the top edge (the system handles the other edges) */
  resize(edge: ResizeEdge) {
    void this.call('window_cmd', { cmd: EDGE_CMD[edge] });
  }

  /** The window border in light or dark, like the page; null: the system's */
  setTheme(mode: 'light' | 'dark' | null) {
    void this.call('window_theme', { theme: mode ?? 'system' });
  }

  /**
   * A click on the bar outside links, buttons and fields moves the window (with Snap); a double click maximizes or
   * restores it. The browser's dblclick never arrives: the system drag takes the second click.
   */
  barDown(e: MouseEvent) {
    if (!this.custom() || e.button !== 0) return;
    if (
      (e.target as HTMLElement).closest(
        'a, button, input, select, textarea, label, [role="menu"], .no-drag',
      )
    ) {
      return;
    }
    e.preventDefault();
    const now = Date.now();
    if (now - this.lastDown < 450) {
      this.lastDown = 0;
      this.toggleMaximize();
      return;
    }
    this.lastDown = now;
    void this.call('window_cmd', { cmd: 'drag' });
  }

  private async syncMaximized() {
    this.maximized.set(!!(await this.call<boolean>('window_maximized')));
  }

  /** A command of desktop/src/window.rs; in a browser, nothing */
  private call<T>(cmd: string, args?: Record<string, unknown>): Promise<T | undefined> {
    if (!this.desktop) return Promise.resolve(undefined);
    return invoke<T>(cmd, args).catch(() => undefined);
  }
}
