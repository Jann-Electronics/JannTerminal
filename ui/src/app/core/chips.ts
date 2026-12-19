import { Injectable, inject, signal } from '@angular/core';
import { getJson } from './api';
import { Panel } from './panel.model';
import { SetupSyncService } from './setup-sync';

export interface FlashSlot { key: string; addr: string | null; label: string; required?: boolean; }
export interface ChipInfo {
  id: string;
  name: string;
  family: string;
  caps: Record<string, boolean>;
  boot_re: string | null;
  boot_hint: string;
  flash: { slots: FlashSlot[]; single: FlashSlot[]; bauds: number[]; baud: number } | null;
}

// Until the catalog arrives, everything shows (the ESP32 behaviour).
const CHIP_FALLBACK: ChipInfo = {
  id: 'esp32', name: 'ESP32 (auto)', family: 'esp32', boot_re: '^rst:0x[0-9a-f]+ \\(([^)]+)\\)', boot_hint: 'rst:',
  caps: { flash: true, crash: true, elf: true, boots: true }, flash: null,
};

/** A connection profile: what DTR / RTS mean on how the board is plugged in (`link.rs`). */
export interface LinkProfile { id: string; name: string; }

export const FULL_SLOTS: FlashSlot[] = [
  // no address: the flasher detects the chip and knows where its bootloader goes
  { key: 'bootloader', addr: null, label: 'bootloader.bin', required: true },
  { key: 'partitions', addr: '0x8000', label: 'partitions.bin', required: true },
  { key: 'otadata', addr: '0xe000', label: 'ota_data_initial.bin (optional)' },
  { key: 'app', addr: '0x10000', label: 'firmware.bin', required: true },
  { key: 'filesystem', addr: '0xc90000', label: 'littlefs.bin / spiffs.bin (optional)' },
];
const FLASH_BAUDS = [115200, 460800, 921600];
export const SINGLE_TARGETS: FlashSlot[] = [
  { key: 'app', label: 'FIRMWARE', addr: '0x10000' },
  { key: 'filesystem', label: 'FILESYSTEM', addr: '0xc90000' },
  { key: 'custom', label: 'CUSTOM', addr: null },
];

/** Chip profiles from the server: what each board supports and its flash layout. */
@Injectable({ providedIn: 'root' })
export class ChipsService {
  private sync = inject(SetupSyncService);

  readonly list = signal<ChipInfo[]>([CHIP_FALLBACK]);
  readonly links = signal<LinkProfile[]>([]);
  private byId = signal<Record<string, ChipInfo>>({ esp32: CHIP_FALLBACK });
  private def = signal('esp32');
  private bootReCache: Record<string, RegExp> = {};

  constructor() {
    this.sync.register({
      key: 'chip', label: 'Chip (flashing, crash, boots, reset)', order: 60,
      count: p => this.chipOf(p).name,
      countData: d => (this.byId()[d.id] || { name: d.id }).name,
      get: p => ({ id: p.chip() }),
      set: (p, d) => { if (d && d.id) this.setChip(p, d.id); },
    });
  }

  async load(): Promise<void> {
    try {
      const d = await getJson('/api/chips');
      this.list.set(d.chips);
      this.byId.set(Object.fromEntries(d.chips.map((c: ChipInfo) => [c.id, c])));
      this.def.set(d.default);
      this.links.set(d.links || []);
    } catch { /* keep the fallback */ }
  }

  /** setups saved when every ESP32 variant had its own profile (esp32s3, esp32c3…): the family's */
  private norm(id: string): string {
    return typeof id === 'string' && id.startsWith('esp32') ? 'esp32' : id;
  }

  chipOf(p: Panel): ChipInfo {
    const byId = this.byId();
    return byId[this.norm(p.chip())] || byId[this.def()] || CHIP_FALLBACK;
  }

  can(p: Panel, cap: string): boolean {
    return !!this.chipOf(p).caps[cap];
  }

  bootRe(p: Panel): RegExp | null {
    const c = this.chipOf(p);
    if (!c.boot_re) return null;
    return this.bootReCache[c.id] || (this.bootReCache[c.id] = new RegExp(c.boot_re, 'i'));
  }

  flashSlots(p: Panel): FlashSlot[] {
    return this.chipOf(p).flash?.slots ?? FULL_SLOTS;
  }

  flashSingle(p: Panel): FlashSlot[] {
    return this.chipOf(p).flash?.single ?? SINGLE_TARGETS;
  }

  flashBauds(p: Panel): number[] {
    return this.chipOf(p).flash?.bauds ?? FLASH_BAUDS;
  }

  /** Pick what the board is. The flash addresses the user typed stay as they are. */
  setChip(p: Panel, id: string): void {
    id = this.norm(id);
    if (!this.byId()[id] && this.list().length > 1) return;
    p.chip.set(id);
    const f = this.chipOf(p).flash;
    if (f && !f.bauds.includes(Number(p.flashBaud()))) p.flashBaud.set(f.baud);
    if (!this.can(p, 'flash') && p.showFlash() && !p.flashing()) p.showFlash.set(false);
    if (p.drawer() === 'elf' && !this.can(p, 'elf')) p.setDrawer('serial');
    this.sync.push(p, 'chip');
  }
}
