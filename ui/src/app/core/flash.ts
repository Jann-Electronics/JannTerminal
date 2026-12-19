import { Injectable, inject } from '@angular/core';
import { BASE, enc, getJson, post, postForm } from './api';
import { BuildLayout, dirHandleFs, fileListFs, readBuild } from './build-folder';
import { ChipsService, FlashSlot } from './chips';
import { ConfirmService } from './confirm';
import { DesktopService } from './desktop';
import { BatchEntry, BuildInfo, FlashOpKind, FlashReadInfo, Panel, Partition } from './panel.model';
import { StoreService } from './store';
import { UiService } from './ui';
import { downloadUrl, fmtAddr, fmtBytes } from './util';

/** what the end of each kind of job says in the log and under it */
const OP_DONE: Record<FlashOpKind, string> = {
  write: 'FLASH + VERIFY COMPLETE',
  erase: 'ERASE COMPLETE',
  read: 'READ COMPLETE — SAVE IT BELOW',
  partitions: 'PARTITION TABLE READ',
  coredump: 'CORE DUMP READ',
};
export const OP_RESULT: Record<FlashOpKind, string> = {
  write: 'FLASH SUCCESSFUL',
  erase: 'ERASE SUCCESSFUL',
  read: 'READ SUCCESSFUL',
  partitions: 'PARTITION TABLE READ',
  coredump: 'CORE DUMP READ',
};
/** the panel title while another viewer runs the job */
export const OP_BUSY: Record<FlashOpKind, string> = {
  write: 'FLASHING IN PROGRESS',
  erase: 'ERASING IN PROGRESS',
  read: 'READING FLASH',
  partitions: 'READING PARTITION TABLE',
  coredump: 'READING CORE DUMP',
};

/** what erasing a partition loses, in the confirmation */
function eraseWarning(part: Partition, board: string): string {
  if (part.subtype === 'nvs') return `The saved settings on ${board} (NVS: preferences, Wi-Fi credentials, calibration) are lost. The firmware stays; the board starts with its defaults.`;
  if (part.subtype === 'coredump') return `The core dump stored on ${board} is lost.`;
  if (part.subtype === 'ota') return `${board} forgets which OTA slot to boot and starts from the first app partition.`;
  if (part.kind === 'app') return `The firmware in ${part.label} is erased: ${board} can't boot from it until it is flashed again.`;
  if (['spiffs', 'littlefs', 'fat'].includes(part.subtype)) return `Every file in ${part.label} on ${board} is lost.`;
  return `${fmtBytes(part.size)} at ${fmtAddr(part.offset)} on ${board} are erased.`;
}

const ALL_SLOTS = ['bootloader', 'partitions', 'otadata', 'app', 'filesystem', 'custom'];
// IndexedDB keys older versions used (read once as a fallback when restoring)
const LEGACY_KEYS: Record<string, string[]> = { app: ['single-app', 'flashFile'], filesystem: ['single-filesystem'], custom: ['single-custom'] };

/**
 * Flashing with esptool on the server. Picked .bin files are remembered:
 * as a FileSystemFileHandle in IndexedDB where the browser allows it (re-read
 * from disk on every FLASH: rebuild, press FLASH, done), else as the File.
 */
@Injectable({ providedIn: 'root' })
export class FlashService {
  private chips = inject(ChipsService);
  private confirm = inject(ConfirmService);
  private desktop = inject(DesktopService);
  private store = inject(StoreService);
  private ui = inject(UiService);
  /** the browser can hand out file handles (File System Access API) */
  readonly fsAccess = typeof (window as any).showOpenFilePicker === 'function';

  constructor() {
    // console ids are reused: a new console must not come with the .bin files of a closed one
    this.store.onDispose(p => {
      const keys = [...ALL_SLOTS, ...Object.values(LEGACY_KEYS).flat()];
      this.idb('readwrite', s => { for (const k of keys) s.delete(this.handleKey(p, k)); });
    });
  }

  // ── IndexedDB ──
  private idbOpen(): Promise<IDBDatabase> {
    return new Promise((resolve, reject) => {
      const req = indexedDB.open('jann-flash', 1);
      req.onupgradeneeded = () => req.result.createObjectStore('handles');
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
  }

  private async idb(mode: IDBTransactionMode, fn: (s: IDBObjectStore) => IDBRequest | void): Promise<any> {
    try {
      const db = await this.idbOpen();
      return await new Promise((resolve, reject) => {
        const tx = db.transaction('handles', mode);
        const r = fn(tx.objectStore('handles'));
        tx.oncomplete = () => resolve(r ? (r as IDBRequest).result ?? null : null);
        tx.onerror = () => reject(tx.error);
      });
    } catch (e) {
      console.warn('[JANN] idb', e);
      return null;
    }
  }

  private handleKey(p: Panel, key: string): string { return `panel-${p.idx}-${key}`; }

  /** "flashFile" = the SINGLE zone, which maps to its target's slot */
  slotOf(p: Panel, key: string): string { return key === 'flashFile' ? p.singleTarget() : key; }

  private setSlot(p: Panel, slot: string, file: File | null, handle: any, name: string): void {
    p.fullFiles.update(m => ({ ...m, [slot]: file }));
    p.fullHandles.update(m => ({ ...m, [slot]: handle }));
    p.fullFileNames.update(m => ({ ...m, [slot]: name }));
  }

  private remember(p: Panel, key: string, file: File | null, handle: any): void {
    const slot = this.slotOf(p, key);
    this.setSlot(p, slot, file, handle, (file && file.name) || (handle && handle.name) || '');
    p.flashResult.set(null);
    const k = this.handleKey(p, slot);
    if (handle) this.idb('readwrite', s => { s.put(handle, k); });
    else this.idb('readwrite', s => { s.delete(k); });
  }

  // ── a build folder for FULL FLASH ──

  /** FROM BUILD FOLDER…: a folder handle where the browser gives one (read again on every FLASH), else a file list */
  async pickBuild(p: Panel): Promise<void> {
    const w = window as any;
    if (typeof w.showDirectoryPicker === 'function') {
      let dir: any;
      try { dir = await w.showDirectoryPicker({ id: 'jann-build', mode: 'read' }); } catch { return; }   // cancelled
      await this.useBuildDir(p, dir, true);
      return;
    }
    const input = document.createElement('input');
    input.type = 'file';
    input.webkitdirectory = true;
    input.onchange = () => {
      const files = [...(input.files || [])];
      if (files.length) void this.useBuildFiles(p, files);
    };
    input.click();
  }

  /** the folder as a handle: the slots keep file handles, so FLASH reads what was just built */
  private async useBuildDir(p: Panel, dir: any, announce: boolean): Promise<boolean> {
    const { fs, handle } = dirHandleFs(dir);
    const b = await readBuild(fs);
    if (!b) {
      if (announce) this.ui.showToast(`${dir.name}: not a build folder (no flasher_args.json from ESP-IDF, no firmware.bin from PlatformIO)`);
      return false;
    }
    const missing = await this.applyBuild(p, b, async path => {
      const h = await handle(path);
      return h ? { file: await h.getFile(), handle: h } : null;
    });
    p.buildDir.set(dir);
    p.buildInfo.set(this.buildInfo(dir.name, b, missing, true));
    this.idb('readwrite', s => { s.put(dir, this.handleKey(p, 'build')); });
    await this.sendBuildElf(p, b.elf ? await handle(b.elf).then(h => h?.getFile() ?? null) : null, announce);
    if (announce) this.ui.showToast(`${dir.name}: ${b.kind === 'esp-idf' ? 'ESP-IDF' : 'PlatformIO'} build loaded`);
    return true;
  }

  /** the folder as a plain file list (no handles: pick it again after a rebuild) */
  private async useBuildFiles(p: Panel, files: File[]): Promise<void> {
    const { fs, file } = fileListFs(files);
    const name = ((files[0] as any).webkitRelativePath || '').split('/')[0] || 'build';
    const b = await readBuild(fs);
    if (!b) { this.ui.showToast(`${name}: not a build folder (no flasher_args.json from ESP-IDF, no firmware.bin from PlatformIO)`); return; }
    const missing = await this.applyBuild(p, b, async path => { const f = file(path); return f ? { file: f, handle: null } : null; });
    p.buildDir.set(null);
    p.buildInfo.set(this.buildInfo(name, b, missing, false));
    this.idb('readwrite', s => { s.delete(this.handleKey(p, 'build')); });
    await this.sendBuildElf(p, b.elf ? file(b.elf) : null, true);
    this.ui.showToast(`${name}: ${b.kind === 'esp-idf' ? 'ESP-IDF' : 'PlatformIO'} build loaded`);
  }

  /** every FULL FLASH slot from the build (slots it does not have are emptied); returns the files not found */
  private async applyBuild(p: Panel, b: BuildLayout, open: (path: string) => Promise<{ file: File; handle: any } | null>): Promise<string[]> {
    const missing: string[] = [];
    for (const slot of ['bootloader', 'partitions', 'otadata', 'app', 'filesystem']) {
      const s = b.slots[slot];
      const got = s ? await open(s.path) : null;
      if (s && !got) missing.push(s.path);
      this.remember(p, slot, got?.file ?? null, got?.handle ?? null);
      // '' keeps the automatic bootloader address; another slot without one keeps what it had
      if (s && (s.addr || slot === 'bootloader')) this.setAddr(p, slot, s.addr);
    }
    p.flashMode.set('full');
    return missing;
  }

  private buildInfo(name: string, b: BuildLayout, missing: string[], live: boolean): BuildInfo {
    const notes = [...b.notes, ...missing.map(m => `Not found: ${m}`)];
    if (!live) notes.push('This browser reads the folder once: pick it again after a rebuild.');
    return { name, kind: b.kind, elf: b.elf ? b.elf.split('/').pop()! : null, chip: b.chip, notes, live };
  }

  /** the build's .elf goes to the console (crash decoding), when it changed */
  private async sendBuildElf(p: Panel, elf: File | null, announce: boolean): Promise<void> {
    if (!elf || !this.chips.can(p, 'elf') || elf.lastModified === p.buildElfT) return;
    const fd = new FormData();
    fd.append('file', elf);
    try {
      const d = await postForm(`/api/slots/${p.idx}/elf`, fd);
      if (d.ok) p.buildElfT = elf.lastModified;
      else if (announce) this.ui.showToast(`ELF not loaded: ${d.msg}`);
    } catch { /* the flash goes on; decoding keeps the .elf it had */ }
  }

  /** ✕ on the build, or a slot picked by hand: the slots stay, the folder is no longer read */
  dropBuild(p: Panel): void {
    if (!p.buildInfo() && !p.buildDir()) return;
    p.buildDir.set(null);
    p.buildInfo.set(null);
    this.idb('readwrite', s => { s.delete(this.handleKey(p, 'build')); });
  }

  /** a folder remembered from an earlier session (reading it needs a gesture: it is on the next FLASH) */
  private async restoreBuild(p: Panel): Promise<void> {
    if (p.buildDir() || p.buildInfo()) return;
    const dir = await this.idb('readonly', s => s.get(this.handleKey(p, 'build')));
    if (!dir) return;
    p.buildDir.set(dir);
    p.buildInfo.set({ name: dir.name, kind: null, elf: null, chip: null, notes: [], live: true });
  }

  /** FLASH from a build folder: read it again (what was just built) before taking the files */
  private async refreshBuild(p: Panel): Promise<boolean> {
    const dir = p.buildDir();
    if (!dir) return true;
    try {
      let perm = await dir.queryPermission({ mode: 'read' });
      if (perm !== 'granted') perm = await dir.requestPermission({ mode: 'read' });
      if (perm !== 'granted') { this.appendLog(p, 'No permission to read the build folder: using the files picked before.\n'); return true; }
    } catch { return true; }
    const ok = await this.useBuildDir(p, dir, false);
    if (!ok) this.appendLog(p, `${dir.name} is no longer a build folder: using the files picked before.\n`);
    return true;
  }

  /** ✕: forget the file of a slot in both modes */
  clearFile(p: Panel, key: string): void {
    const slot = this.slotOf(p, key);
    this.remember(p, slot, null, null);
    for (const k of LEGACY_KEYS[slot] || []) this.idb('readwrite', s => { s.delete(this.handleKey(p, k)); });
  }

  /** names of the handles saved in an earlier session (reading needs a gesture) */
  private async restoreHandles(p: Panel): Promise<void> {
    if (!this.fsAccess) return;
    const taken = (slot: string) => !!(p.fullHandles()[slot] || p.fullFiles()[slot]);
    for (const slot of ALL_SLOTS) {
      if (taken(slot)) continue;
      let h = await this.idb('readonly', s => s.get(this.handleKey(p, slot)));
      for (const k of LEGACY_KEYS[slot] || []) {
        if (h) break;
        h = await this.idb('readonly', s => s.get(this.handleKey(p, k)));
      }
      if (!h || taken(slot)) continue;
      this.setSlot(p, slot, null, h, h.name);
    }
  }

  /** a fresh File for a slot: re-read through its handle when there is one */
  private async resolveFile(p: Panel, key: string): Promise<File | null> {
    const slot = this.slotOf(p, key);
    const handle = p.fullHandles()[slot];
    const cached = p.fullFiles()[slot];
    if (!handle) return cached;
    try {
      let perm = await handle.queryPermission({ mode: 'read' });
      if (perm !== 'granted') perm = await handle.requestPermission({ mode: 'read' });
      if (perm !== 'granted') return cached;
      return await handle.getFile();
    } catch (e) {
      this.appendLog(p, `Could not re-read ${handle.name}: ${e}\n`);
      return cached;
    }
  }

  hasFile(p: Panel, key: string): boolean {
    const slot = this.slotOf(p, key);
    return !!(p.fullFiles()[slot] || p.fullHandles()[slot]);
  }

  canFlash(p: Panel): boolean {
    // the progress and the result come through the board's stream
    if (!p.connected()) return false;
    if (p.flashMode() === 'single') return this.hasFile(p, 'flashFile');
    return this.hasFile(p, 'bootloader') && this.hasFile(p, 'partitions') && this.hasFile(p, 'app');
  }

  // ── Panel ──
  open(p: Panel): void {
    p.showFlash.set(true);
    p.flashLog.set('');
    p.flashResult.set(null);
    p.batchFrom.set(null);
    p.batchRun.set([]);
    this.restoreHandles(p);
    this.restoreBuild(p);
    this.restoreTools(p);
  }

  /** the partition table and the read the server still holds (read earlier, maybe from another device) */
  private async restoreTools(p: Panel): Promise<void> {
    if (!p.port()) return;
    try {
      const st = await getJson(`/api/ports/${p.port()}/flash/status`);
      if (st.partitions) p.partitions.set(st.partitions);
      p.flashRead.set(st.read || null);
    } catch { /* the panel works without them */ }
  }

  /** a flash in progress can't be cancelled: the panel stays until it ends */
  close(p: Panel): void {
    if (p.flashing()) return;
    p.showFlash.set(false);
  }

  /** ⚡ toggles; it does not close mid-flash */
  toggle(p: Panel): void {
    if (p.showFlash()) {
      if (p.flashing()) return;
      this.close(p);
    } else {
      this.open(p);
    }
  }

  /** another viewer is flashing this board: read-only overlay */
  openObserver(p: Panel, op: FlashOpKind = 'write'): void {
    p.flashOp.set(op);
    p.flashObserver.set(true);
    p.showFlash.set(true);
    p.flashLog.set('');
    p.flashResult.set(null);
  }

  closeObserver(p: Panel): void {
    if (!p.flashObserver()) return;
    p.flashObserver.set(false);
    p.showFlash.set(false);
  }

  selectSingleTarget(p: Panel, t: FlashSlot): void {
    p.singleTarget.set(t.key);
    if (t.addr) p.singleAddr.set(t.addr);
    p.flashResult.set(null);
  }

  setAddr(p: Panel, slot: string, addr: string): void {
    p.fullAddrs.update(m => ({ ...m, [slot]: addr }));
  }

  /** the browser's file picker with a handle (remembered); call only when fsAccess */
  async pickWithHandle(p: Panel, key: string): Promise<void> {
    this.dropBuild(p);
    try {
      const [handle] = await (window as any).showOpenFilePicker({
        types: [{ description: 'Firmware', accept: { 'application/octet-stream': ['.bin'] } }],
        multiple: false,
      });
      this.remember(p, key, await handle.getFile(), handle);
    } catch { /* cancelled */ }
  }

  /** a plain <input type=file> picked one */
  onFileChange(e: Event, p: Panel, key: string): void {
    this.dropBuild(p);
    const input = e.target as HTMLInputElement;
    this.remember(p, key, (input.files && input.files[0]) || null, null);
  }

  async onDrop(e: DragEvent, p: Panel, key: string): Promise<void> {
    p.dragOver.set(false);
    p.dragKey.set(null);
    const item = e.dataTransfer!.items && e.dataTransfer!.items[0];
    const f = e.dataTransfer!.files[0];
    if (!f || !f.name.endsWith('.bin')) return;
    this.dropBuild(p);
    // Chromium hands out a handle for dropped files too: keep it (stays live across rebuilds)
    let handle = null;
    if (item && typeof (item as any).getAsFileSystemHandle === 'function') {
      try {
        const h = await (item as any).getAsFileSystemHandle();
        if (h && h.kind === 'file') handle = h;
      } catch { /* plain File */ }
    }
    this.remember(p, key, f, handle);
  }

  /** esptool output, escaped, with the key words colored */
  appendLog(p: Panel, line: string): void {
    const colored = line
      .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;')
      .replace(/(Hash of data verified\.?|PASSED|SUCCESS|100%)/g, '<span class="ok">$1</span>')
      .replace(/(error|Error|FAILED|failed)/g, '<span class="err">$1</span>')
      .replace(/(Writing|Erasing|Reading|Compressed|Detected|Chip is|Flash params)/g, '<span class="warn">$1</span>');
    p.flashLog.update(log => log + colored);
  }

  /** the server reported the end of a job; a read or a partition table comes with it, for every viewer */
  done(p: Panel, msg: { success: boolean; code: number; op?: FlashOpKind; partitions?: Partition[]; read?: FlashReadInfo; coredump?: 'found' | 'none' | 'error' }): void {
    const op = msg.op || 'write';
    p.flashOp.set(op);
    // p.flashing stays: the server is still reopening the port, and its state (flash_end) unlocks the console.
    // Unlocking here let a click land while the server was busy ("already flashing").
    p.amFlashing.set(false);
    p.flashResult.set(msg.success);
    this.batchEnded(p, msg.success);
    if (msg.partitions) p.partitions.set(msg.partitions);
    if (msg.read) p.flashRead.set(msg.read);
    if (op === 'coredump') {
      p.coredumpFound.set(msg.success ? msg.coredump || null : null);
      // nothing will come to open: the report only follows a core dump that was found
      if (msg.coredump !== 'found') p.wantCoredump = false;
    }
    this.appendLog(p, msg.success ? `\n✓ ${OP_DONE[op]}\n` : `\n✗ FAILED (exit code ${msg.code})\n`);
  }

  /** the flash ended but its result never reached this page (stream lost meanwhile): ask the server */
  async recover(p: Panel): Promise<void> {
    await new Promise(r => setTimeout(r, 800));   // the result may just be on its way
    if (!p.amFlashing()) return;
    try {
      const st = await getJson(`/api/ports/${p.port()}/flash/status`);
      if (!p.amFlashing() || st.running) return;
      p.flashLog.set('');
      for (const line of st.output || []) this.appendLog(p, line);
      this.done(p, { success: !!st.success, code: st.success ? 0 : 2, op: st.op || undefined, partitions: st.partitions || undefined, read: st.read || undefined });
    } catch {
      p.flashing.set(false);
      p.amFlashing.set(false);
    }
  }

  // ── Tools: partition table, backups, erasing ──

  /** the tools reset the board through the console's port, like a flash */
  toolsReady(p: Panel): boolean {
    return p.connected() && !p.flashing();
  }

  /** start a tool job on the server; its output and result come through the board's stream like a flash */
  private async runTool(p: Panel, op: FlashOpKind, path: string): Promise<void> {
    if (!this.toolsReady(p)) return;
    p.flashOp.set(op);
    p.flashing.set(true);
    p.amFlashing.set(true);
    p.flashResult.set(null);
    p.flashLog.set('');
    const sep = path.includes('?') ? '&' : '?';
    try {
      const data = await post(`/api/ports/${p.port()}/flash/${path}${sep}baud=${p.flashBaud()}&chip=${p.chip()}`);
      if (!data.ok) throw new Error(data.msg);
    } catch (err) {
      this.appendLog(p, `Server error: ${err instanceof Error ? err.message : err}\n`);
      p.flashing.set(false);
      p.amFlashing.set(false);
    }
  }

  readPartitions(p: Panel): Promise<void> {
    return this.runTool(p, 'partitions', 'partitions');
  }

  /** back up one partition (kept on the server until saved) */
  readPartition(p: Panel, part: Partition): Promise<void> {
    const name = `${p.name()}-${part.label}`;
    return this.runTool(p, 'read', `read?offset=${fmtAddr(part.offset)}&size=${fmtAddr(part.size)}&name=${enc(name)}`);
  }

  /** read the coredump partition: a core dump found becomes a crash report, decoded with the console's .elf,
   *  which opens here; the partition is kept to save as a .bin */
  readCoreDump(p: Panel): Promise<void> {
    if (!this.toolsReady(p)) return Promise.resolve();
    p.wantCoredump = true;
    p.coredumpFound.set(null);
    return this.runTool(p, 'coredump', `coredump?name=${enc(`${p.name()}-coredump`)}`);
  }

  /** back up the whole flash, as detected on the chip */
  readAll(p: Panel): Promise<void> {
    return this.runTool(p, 'read', `read?offset=0x0&name=${enc(`${p.name()}-flash`)}`);
  }

  async erasePartition(p: Panel, part: Partition): Promise<void> {
    if (!this.toolsReady(p)) return;
    const ok = await this.confirm.ask({
      title: `Erase ${part.label}?`,
      message: `${eraseWarning(part, p.name())} The board is reset into its bootloader to erase it, then restarted.`,
      ok: 'ERASE',
      danger: true,
    });
    if (!ok) return;
    await this.runTool(p, 'erase', `erase?offset=${fmtAddr(part.offset)}&size=${fmtAddr(part.size)}&label=${enc(part.label)}`);
  }

  async eraseAll(p: Panel): Promise<void> {
    if (!this.toolsReady(p)) return;
    const ok = await this.confirm.ask({
      title: 'Erase the entire flash?',
      message: `Everything on ${p.name()}'s flash is erased: bootloader, firmware, saved settings and files. It won't boot until you flash it again. Back it up first if you may need it.`,
      ok: 'ERASE FLASH',
      danger: true,
    });
    if (!ok) return;
    await this.runTool(p, 'erase', 'erase?what=all');
  }

  /** the last read as a .bin: "Save as" in the desktop window (the server writes it), a download elsewhere */
  async saveRead(p: Panel): Promise<void> {
    const r = p.flashRead();
    if (!r) return;
    const api = this.desktop.api;
    if (!api) {
      downloadUrl(r.name, `${BASE}/api/ports/${p.port()}/flash/read/data`);
      this.ui.showToast(this.desktop.savedMessage('Backup', r.name, null));
      return;
    }
    const path = await api.pick_save_path(r.name, 'Binary files (*.bin)');
    if (!path) return;
    try {
      const res = await post(`/api/ports/${p.port()}/flash/read/save?path=${enc(path)}`);
      this.ui.showToast(res.ok ? this.desktop.savedMessage('Backup', r.name, res.path) : `Backup not saved: ${res.msg}`);
    } catch (err) {
      this.ui.showToast(`Backup not saved: ${err}`);
    }
  }

  // ── Batch: the same firmware on several boards ──

  /** the other consoles that can get this one's firmware: on a port and set to the same chip */
  batchCandidates(p: Panel): Panel[] {
    return this.store.panels().filter(q => q !== p && !!q.port() && q.chip() === p.chip());
  }

  /** a candidate can be flashed now: connected (the result comes through its stream) and idle */
  batchReady(q: Panel): boolean {
    return q.connected() && !q.flashing();
  }

  /** the picked consoles that still exist, can still be flashed with this one's files, and are ready */
  batchTargets(p: Panel): Panel[] {
    const picked = new Set(p.batchWith());
    return this.batchCandidates(p).filter(q => picked.has(q.idx) && this.batchReady(q));
  }

  toggleBatch(p: Panel, q: Panel): void {
    p.batchWith.update(ids => ids.includes(q.idx) ? ids.filter(i => i !== q.idx) : [...ids, q.idx]);
  }

  /** ALL picks every candidate; when all are picked, none */
  toggleBatchAll(p: Panel): void {
    const ids = this.batchCandidates(p).map(q => q.idx);
    const all = ids.every(i => p.batchWith().includes(i));
    p.batchWith.set(all ? [] : ids);
  }

  /** the consoles the last batch flashed that still exist, with how it went */
  batchRunPanels(p: Panel): { q: Panel; state: BatchEntry['state'] }[] {
    return p.batchRun().flatMap(e => {
      const q = this.store.panelById(e.id);
      return q ? [{ q, state: e.state }] : [];
    });
  }

  /** a console of a batch ended: the console that started it lists the result */
  private batchEnded(q: Panel, ok: boolean): void {
    const from = q.batchFrom();
    const src = from == null ? null : this.store.panelById(from);
    src?.batchRun.update(list => list.map(e => e.id === q.idx ? { ...e, state: ok ? 'ok' : 'err' } : e));
  }

  /** this machine starts a flash on a console: its panel shows the progress (not the observer overlay) */
  private begin(q: Panel, from: Panel | null): void {
    q.flashOp.set('write');
    q.flashing.set(true);
    q.amFlashing.set(true);
    q.flashResult.set(null);
    q.flashLog.set('');
    q.batchFrom.set(from ? from.idx : null);
    if (from) {
      q.flashObserver.set(false);
      q.showFlash.set(true);
    }
  }

  private fail(q: Panel, msg: string): void {
    this.appendLog(q, msg);
    this.batchEnded(q, false);
    q.flashing.set(false);
    q.amFlashing.set(false);
    q.batchFrom.set(null);
    q.flashResult.set(false);   // the batch list under the first console shows it too
  }

  /** FLASH NOW: this console's files, with its addresses and baud, on it and on the consoles picked for the
   *  batch. Every board flashes in parallel on the server and reports through its own stream. */
  async start(p: Panel): Promise<void> {
    if (!this.canFlash(p) || p.flashing()) return;
    const others = this.batchTargets(p);
    this.begin(p, null);
    p.batchRun.set(others.map(q => ({ id: q.idx, state: 'busy' })));
    for (const q of others) this.begin(q, p);
    const failAll = (msg: string) => { for (const q of [p, ...others]) this.fail(q, msg); };
    if (p.flashMode() === 'full' && p.buildDir()) await this.refreshBuild(p);
    const form = new FormData();
    let query: string;
    if (p.flashMode() === 'single') {
      const file = await this.resolveFile(p, 'flashFile');   // re-read: the firmware just rebuilt
      if (!file) return failAll('Could not read the .bin — pick it again.\n');
      form.append('file', file);
      query = `&mode=single&single_addr=${enc((p.singleAddr() || '0x10000').trim())}`;
    } else {
      const slots = this.chips.flashSlots(p);
      for (const slot of slots) {
        const file = await this.resolveFile(p, slot.key);
        if (file) form.append(slot.key, file);
      }
      if (slots.some(x => x.required && !form.has(x.key))) return failAll('Could not read the required .bin files — pick them again.\n');
      const a = p.fullAddrs();
      query = '&mode=full'
        + ['bootloader', 'partitions', 'otadata', 'app', 'filesystem'].map(k => `&${k}_addr=${enc((a[k] || '').trim())}`).join('');
    }
    if (others.length) this.appendLog(p, `Batch: also flashing ${others.map(q => q.name()).join(', ')}\n`);
    await Promise.all([p, ...others].map(async q => {
      try {
        const res = await fetch(`${BASE}/api/ports/${q.port()}/flash?baud=${p.flashBaud()}&chip=${q.chip()}${query}`, { method: 'POST', body: form });
        const data = await res.json();
        if (!data.ok) this.fail(q, `Server error: ${data.msg}\n`);
      } catch (err) {
        this.fail(q, `Request error: ${err}\n`);
      }
    }));
  }
}
