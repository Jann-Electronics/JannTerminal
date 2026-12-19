import { Injectable, computed, effect, inject, signal } from '@angular/core';
import { authHooks, getJson, postJson } from './api';
import { ConfirmService } from './confirm';
import { UiService } from './ui';

export interface AccessStatus {
  /** a PIN is set */
  required: boolean;
  /** this device may use the app */
  ok: boolean;
  /** this machine (never asked) */
  local: boolean;
  /** signed in with the PIN */
  session: boolean;
}

export interface DeviceInfo {
  id: number;
  /** a page (browser tab or desktop window); else an API client */
  page: boolean;
  kind: 'phone' | 'browser' | 'cli' | 'api';
  label: string;
  ip: string;
  local: boolean;
  session: number | null;
  since: number;
  last: number;
  watching: string | null;
}

export interface SessionInfo {
  id: number;
  created: number;
  ip: string;
  device: string;
}

export interface DevicesData {
  now: number;
  required: boolean;
  devices: DeviceInfo[];
  sessions: SessionInfo[];
}

export const PIN_MIN = 4;
export const PIN_MAX = 32;
const POLL_MS = 2000;

/**
 * Access from the network: the optional PIN, this device's session, and the
 * devices connected now. The server decides (this machine never needs the
 * PIN); a page without a session shows the PIN screen instead of the app.
 */
@Injectable({ providedIn: 'root' })
export class AccessService {
  private ui = inject(UiService);
  private confirm = inject(ConfirmService);

  readonly status = signal<AccessStatus | null>(null);
  /** the PIN screen is up */
  readonly locked = computed(() => { const s = this.status(); return !!s && s.required && !s.ok; });
  readonly loginError = signal('');
  readonly busy = signal(false);
  /** this page's id in the device list (the server's `welcome`) */
  readonly myId = signal(0);

  readonly data = signal<DevicesData | null>(null);
  readonly isOpen = computed(() => this.ui.appDrawer() === 'access');
  readonly newPin = signal('');
  readonly pinError = signal('');
  private timer: ReturnType<typeof setInterval> | undefined;

  constructor() {
    authHooks.denied = () => { void this.check(); };
    effect(() => {
      clearInterval(this.timer);
      if (this.isOpen()) this.timer = setInterval(() => this.refresh(), POLL_MS);
    });
  }

  /** May this device use the app? (false: the PIN screen shows). A server that can't be reached counts as yes. */
  async check(): Promise<boolean> {
    try {
      const s = await getJson<AccessStatus>('/api/auth');
      this.status.set(s);
      return !(s.required && !s.ok);
    } catch {
      return true;
    }
  }

  /** the server ended this device's session (a new PIN, signed out from another device) */
  signedOut(): void {
    void this.check();
  }

  async login(pin: string): Promise<void> {
    if (this.busy()) return;
    this.busy.set(true);
    this.loginError.set('');
    try {
      const d = await postJson('/api/auth/login', { pin });
      if (d.ok) { location.reload(); return; }
      this.loginError.set(d.msg || 'wrong PIN');
    } catch (e) {
      this.loginError.set(`The app can't be reached (${e})`);
    } finally {
      this.busy.set(false);
    }
  }

  // ── the Access panel ──

  toggle(): void {
    if (this.isOpen()) { this.close(); return; }
    this.newPin.set('');
    this.pinError.set('');
    void this.check();
    void this.refresh();
    this.ui.openAppDrawer('access');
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
      const d = await getJson<DevicesData>('/api/devices');
      if (d && Array.isArray(d.devices)) this.data.set(d);
    } catch { /* server away: keep the last list */ }
  }

  pinProblem(pin: string): string {
    const n = [...pin.trim()].length;
    return n < PIN_MIN || n > PIN_MAX ? `The PIN has ${PIN_MIN} to ${PIN_MAX} characters.` : '';
  }

  async setPin(): Promise<void> {
    const pin = this.newPin().trim();
    const problem = this.pinProblem(pin);
    this.pinError.set(problem);
    if (problem) return;
    const change = !!this.status()?.required;
    const ok = await this.confirm.ask({
      title: change ? 'Change the PIN' : 'Protect with a PIN',
      message: (change ? 'Every other device is signed out and needs the new PIN. ' : 'Other devices on the network need the PIN to open the app (once on each). ')
        + 'This computer never asks for it.',
      ok: change ? 'CHANGE PIN' : 'SET PIN',
    });
    if (!ok) return;
    const d = await postJson('/api/auth/pin', { pin });
    if (!d.ok) { this.pinError.set(d.msg); return; }
    this.newPin.set('');
    this.ui.showToast(change ? 'PIN changed' : 'PIN set: other devices need it now');
    await this.check();
    await this.refresh();
  }

  async removePin(): Promise<void> {
    const ok = await this.confirm.ask({
      title: 'Remove the PIN',
      message: 'Anyone on the network can open the app again, and flash the boards.',
      ok: 'REMOVE', danger: true,
    });
    if (!ok) return;
    await postJson('/api/auth/pin', { pin: '' });
    this.ui.showToast('PIN removed');
    await this.check();
    await this.refresh();
  }

  /** this device signs out (the PIN screen shows) */
  async signOut(): Promise<void> {
    await postJson('/api/auth/logout', {});
    location.reload();
  }

  async forget(s: SessionInfo): Promise<void> {
    const ok = await this.confirm.ask({ title: 'Sign the device out', message: `${s.device} (${s.ip}) needs the PIN again.`, ok: 'SIGN OUT', danger: true });
    if (!ok) return;
    await postJson('/api/auth/forget', { session: s.id });
    await this.refresh();
  }

  async forgetOthers(): Promise<void> {
    const ok = await this.confirm.ask({ title: 'Sign out every other device', message: 'Every other device needs the PIN again. This one stays.', ok: 'SIGN OUT', danger: true });
    if (!ok) return;
    await postJson('/api/auth/forget', { all: true });
    await this.refresh();
  }
}
