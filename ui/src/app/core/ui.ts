import { DOCUMENT, EnvironmentInjector, Injectable, afterNextRender, computed, effect, inject, signal } from '@angular/core';
import { StoreService } from './store';

export type AppDrawer = 'workspace' | 'data' | 'bench' | 'access' | 'mcp';
export type ViewMode = 'single' | 'grid';
export type Theme = 'dark' | 'light';

export interface PortInfo { device: string; description: string; }
export interface CrashView { open: boolean; panelIdx: number; index: number; }

function stored<T extends string>(key: string, fallback: T, valid: readonly T[]): T {
  try {
    const v = localStorage.getItem(key) as T | null;
    return v && valid.includes(v) ? v : fallback;
  } catch {
    return fallback;
  }
}

/**
 * App-wide UI state (not tied to one console): window size, view mode,
 * theme, the selected console and the app-level overlays.
 *
 * The app is zoneless: state lives in signals and only the views reading a
 * changed signal are refreshed.
 */
@Injectable({ providedIn: 'root' })
export class UiService {
  private document = inject(DOCUMENT);
  private injector = inject(EnvironmentInjector);
  private store = inject(StoreService);

  readonly winW = signal(window.innerWidth);
  readonly isMobile = computed(() => this.winW() <= 768);
  readonly viewMode = signal<ViewMode>(stored('viewMode', 'grid', ['single', 'grid']));
  readonly theme = signal<Theme>(stored('theme', 'dark', ['dark', 'light']));
  /** id of the selected console */
  readonly activeTab = signal(0);
  /** last console the pointer was in (keyboard shortcuts act on it) */
  readonly focusedPanel = signal(0);
  /** app-level panel */
  readonly appDrawer = signal<AppDrawer | null>(null);
  /** ms clock for uptimes, refreshed every second */
  readonly nowTick = signal(Date.now());
  readonly toast = signal({ visible: false, msg: '' });
  /** crash report modal: which console and which of its reports */
  readonly crashView = signal<CrashView>({ open: false, panelIdx: 0, index: 0 });
  /** port picker modal */
  readonly portModalOpen = signal(false);
  readonly portTarget = signal(0);
  readonly ports = signal<PortInfo[]>([]);
  /** side by side on a large screen: no tabs, each console shows its name */
  readonly gridTitles = computed(() => !this.isMobile() && this.viewMode() === 'grid');

  private toastT: ReturnType<typeof setTimeout> | undefined;

  constructor() {
    effect(() => {
      const t = this.theme();
      this.document.documentElement.classList.toggle('theme-light', t === 'light');
      try { localStorage.setItem('theme', t); } catch { /* storage off */ }
    });
    effect(() => {
      const m = this.viewMode();
      try { localStorage.setItem('viewMode', m); } catch { /* storage off */ }
    });
    window.addEventListener('resize', () => this.winW.set(window.innerWidth));
    setInterval(() => this.nowTick.set(Date.now()), 1000);
  }

  /** Run `fn` once the DOM reflects the current state. */
  afterRender(fn: () => void): void {
    afterNextRender(fn, { injector: this.injector });
  }

  showToast(msg: string): void {
    this.toast.set({ visible: true, msg });
    clearTimeout(this.toastT);
    this.toastT = setTimeout(() => this.toast.update(t => ({ ...t, visible: false })), 2500);
  }

  /** open an app-level panel: closes whatever is open over the consoles */
  openAppDrawer(key: AppDrawer): void {
    for (const p of this.store.panels()) { p.setDrawer(null); p.sideOpen.set(false); }
    this.appDrawer.set(key);
  }

  /** small windows: ‹ goes back to the menu of the console on screen */
  backToMenu(): void {
    this.appDrawer.set(null);
    const p = this.store.panelById(this.activeTab()) || this.store.panels()[0];
    p?.sideOpen.set(true);
  }

  closeCrash(): void {
    this.crashView.update(v => ({ ...v, open: false }));
  }

  cssVar(name: string): string {
    return getComputedStyle(this.document.documentElement).getPropertyValue(name).trim();
  }
}
