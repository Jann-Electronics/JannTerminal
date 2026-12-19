/**
 * A firmware build folder, read for a full flash: which .bin goes at which
 * address, and the .elf of that same build (for crash decoding).
 *
 * - ESP-IDF: `flasher_args.json` in the build folder (the project folder works
 *   too: its `build/` is used). The .elf name comes from
 *   `project_description.json`, else from the app's .bin.
 * - PlatformIO: `.pio/build/<env>/` (the project folder works too: the env with
 *   the newest firmware.bin). `idedata.json`, when there, gives the addresses;
 *   otherwise the bootloader address stays automatic (the detected chip's).
 *
 * The folder is read through `BuildFs`, so the same code works with a folder
 * handle (re-read on every FLASH) and with a plain file list.
 */

/** read access to the picked folder (paths relative to it, with "/") */
export interface BuildFs {
  /** the file's text, or null when it is not there */
  text(path: string): Promise<string | null>;
  /** the names of the folders inside one ('' = the picked folder) */
  dirs(path: string): Promise<string[]>;
  /** when the file was written (ms), or null when it is not there */
  modified(path: string): Promise<number | null>;
}

export interface BuildSlot {
  /** relative to the picked folder */
  path: string;
  /** '' = automatic (only the bootloader) */
  addr: string;
}

export interface BuildLayout {
  kind: 'esp-idf' | 'platformio';
  /** flash slot key (bootloader, partitions, otadata, app, filesystem) → file and address */
  slots: Record<string, BuildSlot>;
  /** the .elf, relative to the picked folder */
  elf: string | null;
  /** the chip the build is for, when the folder says */
  chip: string | null;
  /** what to tell the user (files that could not be found…) */
  notes: string[];
}

const join = (...parts: string[]) => parts.filter(Boolean).join('/').replace(/\/+/g, '/');

/** "0x10000" from 65536, "0x10000", "65536" */
function hexAddr(v: unknown): string {
  const n = typeof v === 'number' ? v : typeof v === 'string' ? Number(v.trim()) : NaN;
  return Number.isFinite(n) && n >= 0 ? '0x' + n.toString(16) : '';
}

function parse(text: string | null): any {
  if (!text) return null;
  try { return JSON.parse(text); } catch { return null; }
}

/** What the folder is and how to flash it; null when it is not a build folder we know */
export async function readBuild(fs: BuildFs): Promise<BuildLayout | null> {
  return (await readIdf(fs, '')) ?? (await readIdf(fs, 'build')) ?? (await readPio(fs));
}

async function readIdf(fs: BuildFs, base: string): Promise<BuildLayout | null> {
  const args = parse(await fs.text(join(base, 'flasher_args.json')));
  if (!args || typeof args !== 'object') return null;
  const slots: Record<string, BuildSlot> = {};
  const used = new Set<string>();
  const take = (slot: string, entry: any) => {
    if (!entry || typeof entry.file !== 'string') return;
    slots[slot] = { path: join(base, entry.file), addr: hexAddr(entry.offset) };
    used.add(entry.file);
  };
  take('bootloader', args.bootloader);
  take('partitions', args['partition-table']);
  take('otadata', args.otadata);
  take('app', args.app);
  // anything else flashed with the project (a SPIFFS / LittleFS / FAT image): the filesystem slot
  const notes: string[] = [];
  const extra = Object.entries(args.flash_files || {}).filter(([, f]) => typeof f === 'string' && !used.has(f as string));
  if (extra.length) {
    const [addr, file] = extra[0];
    slots['filesystem'] = { path: join(base, file as string), addr: hexAddr(addr) };
    if (extra.length > 1) notes.push(`Only one extra image fits: ${extra.slice(1).map(([, f]) => f).join(', ')} not flashed.`);
  }
  if (!slots['app']) return null;
  const desc = parse(await fs.text(join(base, 'project_description.json')));
  const elfName = typeof desc?.app_elf === 'string' ? desc.app_elf : slots['app'].path.replace(/\.bin$/i, '.elf').split('/').pop()!;
  const elf = join(base, elfName);
  const hasElf = (await fs.modified(elf)) != null;
  if (!hasElf) notes.push(`No ${elfName} in the build folder: crashes won't be decoded.`);
  const chip = typeof args.extra_esptool_args?.chip === 'string' ? args.extra_esptool_args.chip : null;
  return { kind: 'esp-idf', slots, elf: hasElf ? elf : null, chip, notes };
}

async function readPio(fs: BuildFs): Promise<BuildLayout | null> {
  // the env folder itself, or a project (or its .pio / .pio/build) with envs inside
  let env: string | null = (await fs.modified('firmware.bin')) != null ? '' : null;
  if (env == null) {
    for (const root of ['.pio/build', 'build', '']) {
      const names = await fs.dirs(root);
      let best: { dir: string; t: number } | null = null;
      for (const n of names) {
        const t = await fs.modified(join(root, n, 'firmware.bin'));
        if (t != null && (!best || t > best.t)) best = { dir: join(root, n), t };
      }
      if (best) { env = best.dir; break; }
    }
  }
  if (env == null) return null;
  const at = (f: string) => join(env!, f);
  const exists = async (f: string) => (await fs.modified(at(f))) != null;
  const slots: Record<string, BuildSlot> = { app: { path: at('firmware.bin'), addr: '0x10000' } };
  const notes: string[] = [];
  // idedata.json (written by `pio run -t idedata` and the IDE): the real addresses of the extra images
  const ide = parse(await fs.text(at('idedata.json')));
  const images: { offset: string; path: string }[] = Array.isArray(ide?.extra?.flash_images) ? ide.extra.flash_images : [];
  const offsetOf = (name: string) => {
    const img = images.find(i => typeof i.path === 'string' && i.path.replace(/\\/g, '/').endsWith('/' + name));
    return img ? hexAddr(img.offset) : '';
  };
  if (typeof ide?.extra?.application_offset === 'string') slots['app'].addr = hexAddr(ide.extra.application_offset);
  if (await exists('bootloader.bin')) slots['bootloader'] = { path: at('bootloader.bin'), addr: offsetOf('bootloader.bin') };
  if (await exists('partitions.bin')) slots['partitions'] = { path: at('partitions.bin'), addr: offsetOf('partitions.bin') || '0x8000' };
  for (const fsImg of ['littlefs.bin', 'spiffs.bin', 'fatfs.bin']) {
    if (await exists(fsImg)) { slots['filesystem'] = { path: at(fsImg), addr: '' }; break; }
  }
  if (!slots['bootloader'] || !slots['partitions']) notes.push('No bootloader.bin / partitions.bin in the folder: build the whole project (pio run) first.');
  if (images.some(i => typeof i.path === 'string' && i.path.includes('boot_app0'))) {
    notes.push('boot_app0.bin (otadata) lives in the PlatformIO framework, not in the build: it is not flashed.');
  }
  if (slots['filesystem']) notes.push('Filesystem image found: check its address (the partition table says where).');
  const elf = (await exists('firmware.elf')) ? at('firmware.elf') : null;
  if (!elf) notes.push("No firmware.elf in the build folder: crashes won't be decoded.");
  return { kind: 'platformio', slots, elf, chip: null, notes };
}

/** `BuildFs` over a list of files picked with <input webkitdirectory> (no re-read) */
export function fileListFs(files: File[]): { fs: BuildFs; file: (path: string) => File | null } {
  // webkitRelativePath = "<picked folder>/sub/file": drop the first part
  const byPath = new Map<string, File>();
  for (const f of files) {
    const rel = ((f as any).webkitRelativePath || f.name).split('/').slice(1).join('/') || f.name;
    byPath.set(rel, f);
  }
  const fs: BuildFs = {
    text: async p => (byPath.has(p) ? byPath.get(p)!.text() : null),
    modified: async p => (byPath.has(p) ? byPath.get(p)!.lastModified : null),
    dirs: async p => {
      const prefix = p ? p + '/' : '';
      const out = new Set<string>();
      for (const k of byPath.keys()) {
        if (!k.startsWith(prefix)) continue;
        const rest = k.slice(prefix.length);
        if (rest.includes('/')) out.add(rest.split('/')[0]);
      }
      return [...out];
    },
  };
  return { fs, file: p => byPath.get(p) ?? null };
}

/** `BuildFs` over a folder handle (File System Access API): every read goes to the disk */
export function dirHandleFs(root: any): { fs: BuildFs; handle: (path: string) => Promise<any | null> } {
  const handle = async (path: string): Promise<any | null> => {
    const parts = path.split('/').filter(Boolean);
    let dir = root;
    try {
      for (const part of parts.slice(0, -1)) dir = await dir.getDirectoryHandle(part);
      return await dir.getFileHandle(parts[parts.length - 1]);
    } catch { return null; }
  };
  const fs: BuildFs = {
    text: async p => { const h = await handle(p); return h ? (await h.getFile()).text() : null; },
    modified: async p => { const h = await handle(p); return h ? (await h.getFile()).lastModified : null; },
    dirs: async p => {
      let dir = root;
      try {
        for (const part of p.split('/').filter(Boolean)) dir = await dir.getDirectoryHandle(part);
        const out: string[] = [];
        for await (const [name, h] of dir.entries()) if (h.kind === 'directory') out.push(name);
        return out;
      } catch { return []; }
    },
  };
  return { fs, handle };
}
