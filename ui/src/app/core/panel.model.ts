// Data model of a console (panel) and its parts.
//
// Everything a template shows is a signal, so the app runs without zone.js
// and only the views reading a changed value are refreshed. The serial
// stream (buffer, sockets, xterm, counters) stays in plain fields: it changes
// for every line and is published to the UI once per frame (uiTick).
import { WritableSignal, computed, signal } from '@angular/core';
import type { Terminal } from '@xterm/xterm';
import type { FitAddon } from '@xterm/addon-fit';
import type { SearchAddon } from '@xterm/addon-search';
import { ChartState } from './chart.model';

export interface LineEntry {
  raw: string;
  ts: string;
  t: number;
  plain: string;
}

/** The match options shared by filters, highlights and CSV recordings. */
export interface MatchFields {
  pattern: string;
  regex: boolean;
  caseSensitive: boolean;
  wholeWord: boolean;
}

/**
 * A filter = a sub-console (tab) with its own chart. Immutable: an edit
 * replaces the object (same id, same chart), which also refreshes the
 * compiled-regex cache keyed by it.
 */
export interface Filter extends MatchFields {
  readonly id: number;
  readonly label: string;
  readonly hideInAll: boolean;
  readonly chart: ChartState;
}

export interface Highlight extends MatchFields {
  readonly id: number;
  readonly fg: string | null;
  readonly bg: string | null;
  readonly scope: 'line' | 'match';
  readonly on: boolean;
}

// ── Command sequences (shared setup; the server runs them) ──
export type SeqStepKind = 'send' | 'wait' | 'until';

export interface SeqStep {
  kind: SeqStepKind;
  /** send: the command (the console's line ending is added) */
  cmd?: string;
  /** wait: how long */
  ms?: number;
  /** until: the text (or regex) a line must have, and how long to wait for it */
  pattern?: string;
  regex?: boolean;
  case?: boolean;
  timeout?: number;
}

export interface SeqDef {
  name: string;
  /** passes; 0 = until stopped */
  repeat: number;
  stopOnFail: boolean;
  steps: SeqStep[];
}

/** a console's run on the server: in progress, or the last one (times in the server's clock) */
export interface SeqRun {
  name: string;
  running: boolean;
  pass: number;
  repeat: number;
  fails: number;
  step: number;
  steps: number;
  label: string;
  started: number;
  ended: number;
  /** "done", "stopped" or why it ended */
  result: string;
}

export interface QuickCmd {
  readonly id: number;
  readonly label: string;
  readonly cmd: string;
}

export interface CustomAlert {
  readonly text: string;
  readonly sound: string;
}

export interface Alerts {
  on: boolean;
  sound: boolean;
  builtin: Record<string, boolean>;
  sounds: Record<string, string>;
  silenceSec: number;
  custom: CustomAlert[];
}

export interface CrashFrame {
  kind: string;
  addr: string;
  func: string | null;
  file: string | null;
  line: number;
}

export interface CrashReport {
  id: number;
  time: string;
  port: string;
  reason: string;
  fault_addr: string | null;
  corrupted: boolean;
  frames: CrashFrame[];
  elf: string | null;
  elf_status: string | null;
  elf_match: boolean | null;
  text: string;
  /** serial: caught live; coredump: read from the flash; log: found in an opened log file */
  source?: 'serial' | 'coredump' | 'log';
}

/** a build folder picked for FULL FLASH */
export interface BuildInfo {
  name: string;
  /** null: remembered from an earlier session, not read yet (it is on the next FLASH) */
  kind: 'esp-idf' | 'platformio' | null;
  elf: string | null;
  chip: string | null;
  notes: string[];
  /** re-read from the disk on every FLASH (a folder handle) */
  live: boolean;
}

export interface CsvRec {
  id: number;
  pattern: string;
  regex: boolean;
  case: boolean;
  word: boolean;
  path: string;
}

export interface ElfInfo {
  name: string;
  status: string;
  error?: string;
}

export interface SerialCfg {
  bytesize: number;
  parity: string;
  stopbits: number;
  flow: string;
}

export interface PanelStats {
  counts: Record<string, { sig: string; n: number }>;
  raf: number;
  lines: number;
  bytes: number;
  pending: number;
  lastPaintT: number;
  lastLineT: number;
  silenceFired: boolean;
  wsRetryT?: ReturnType<typeof setTimeout>;
  wsTries?: number;
  wsLost?: boolean;
}

export type DrawerKey = 'serial' | 'log' | 'seq' | 'alerts' | 'hl' | 'elf' | 'profile' | 'filter' | null;
export type FlashMode = 'single' | 'full' | 'tools';
/** an opened log file: its name, its lines, and how many of them the console keeps */
export interface LogFileInfo { name: string; total: number; shown: number }

/** a console flashed with another one's firmware, as the first one follows it */
export interface BatchEntry { id: number; state: 'busy' | 'ok' | 'err' }

/** a job on the board's flash (server: FlashOp::kind) */
export type FlashOpKind = 'write' | 'erase' | 'read' | 'partitions' | 'coredump';

/** one entry of the board's partition table (server: partitions.rs) */
export interface Partition {
  label: string;
  /** "app", "data" or a number */
  kind: string;
  /** "nvs", "ota_0", "coredump"… */
  subtype: string;
  offset: number;
  size: number;
  encrypted: boolean;
}

/** the last region read from the board, kept on the server until saved */
export interface FlashReadInfo { name: string; offset: number; size: number; }

export function defaultAlerts(): Alerts {
  return {
    on: false, sound: true,
    builtin: { crash: true, brownout: true, reboot: false, silence: false },
    sounds: { crash: 'critical', brownout: 'warning', reboot: 'info', silence: 'warning' },
    silenceSec: 10, custom: [],
  };
}

// ── Forms (each field a signal: `[(ngModel)]` binds them directly) ──
export class FilterForm {
  readonly pattern = signal('');
  readonly regex = signal(false);
  readonly caseSensitive = signal(false);
  readonly wholeWord = signal(false);
  readonly hideInAll = signal(false);

  reset(from?: Partial<MatchFields & { hideInAll: boolean }>): void {
    this.pattern.set(from?.pattern ?? '');
    this.regex.set(!!from?.regex);
    this.caseSensitive.set(!!from?.caseSensitive);
    this.wholeWord.set(!!from?.wholeWord);
    this.hideInAll.set(!!from?.hideInAll);
  }
}

export class HighlightForm {
  readonly pattern = signal('');
  readonly regex = signal(false);
  readonly caseSensitive = signal(false);
  readonly wholeWord = signal(false);
  readonly useFg = signal(true);
  readonly fg = signal('#ffb020');
  readonly useBg = signal(false);
  readonly bg = signal('#3a2a00');
  readonly scope = signal<'line' | 'match'>('line');

  /** the rule being edited (none = a new one) */
  constructor(readonly id?: number) {}
}

export class QuickForm {
  readonly label: WritableSignal<string>;
  readonly cmd: WritableSignal<string>;

  /** the command being edited (none = a new one) */
  constructor(readonly id?: number, label = '', cmd = '') {
    this.label = signal(label);
    this.cmd = signal(cmd);
  }
}

export class SearchState {
  readonly open = signal(false);
  readonly term = signal('');
  readonly caseSensitive = signal(false);
  readonly wholeWord = signal(false);
  readonly regex = signal(false);
  readonly index = signal(-1);
  readonly count = signal(0);
  /** bumped to (re)focus the search input */
  readonly focusReq = signal(0);
}

const FLASH_SLOTS = { bootloader: null, partitions: null, otadata: null, app: null, filesystem: null, custom: null };

/** The connection profile of an open port (server `LinkState`) */
export interface LinkState {
  id: string;
  name: string;
  /** proposed from the USB identity */
  auto: boolean;
  /** not the first interface of a USB device with several CDCs */
  secondary: boolean;
  reset: boolean;
  boot: boolean;
  autobaud: boolean;
}

export class Panel {
  // ── Board and connection ──
  readonly port = signal<string | null>(null);
  readonly connected = signal(false);
  readonly flashing = signal(false);
  readonly reconnecting = signal(false);
  /** a saved log file shown instead of a board (read-only, never connected) */
  readonly logFile = signal<LogFileInfo | null>(null);
  readonly baud = signal(115200);
  readonly serialCfg = signal<SerialCfg>({ bytesize: 8, parity: 'N', stopbits: 1, flow: 'none' });
  readonly lineEnding = signal('\r\n');
  readonly lines = signal<{ dtr: boolean; rts: boolean } | null>(null);
  /** connection profile asked for: 'auto' (from the USB identity) or a profile id */
  readonly linkChoice = signal('auto');
  /** the profile the open port got (null: not connected) */
  readonly link = signal<LinkState | null>(null);
  readonly label = signal('');
  readonly editingLabel = signal(false);
  /** shown name: the label, or B1, B2… */
  readonly name = computed(() => this.label() || `B${this.idx + 1}`);
  readonly chip = signal('esp32');
  /** path of the session log being saved ('' = off) */
  readonly recording = signal('');
  readonly elf = signal<ElfInfo | null>(null);
  readonly csvRecs = signal<CsvRec[]>([]);
  readonly crashes = signal<CrashReport[]>([]);
  /** boots since connected, counted by the server (the same for every viewer) */
  readonly boots = signal(0);
  /** the last resets, newest first: "14:05:09 SW_CPU_RESET" */
  readonly bootReasons = signal<string[]>([]);
  /** this device's clock: the last boot, and when the server started counting (connected) */
  readonly lastBootT = signal(0);
  readonly upSince = signal(0);
  /** this page attached to the board's stream */
  readonly connT = signal(0);
  readonly rate = signal({ lps: 0, bps: 0 });

  // ── What is open over the console ──
  /** settings drawer section open (null = closed); set it with setDrawer */
  readonly drawer = signal<DrawerKey>(null);
  /** side menu (small windows) */
  readonly sideOpen = signal(false);
  readonly viewOpen = signal(false);
  readonly exportOpen = signal(false);
  readonly seriesOpen = signal(false);
  readonly showHistory = signal(false);
  /** small windows: console or chart */
  readonly mobileView = signal<'console' | 'chart'>('chart');

  // ── View ──
  readonly showTs = signal(false);
  /** time column shows +ms since the previous line */
  readonly tsDelta = signal(false);
  readonly ansi = signal(true);
  readonly showEcho = signal(true);
  readonly autoScroll = signal(true);
  readonly consolePaused = signal(false);
  readonly fontSize = signal(0);
  readonly search = new SearchState();

  // ── Alerts ──
  readonly alerts = signal<Alerts>(defaultAlerts());
  readonly alertNew = signal('');
  readonly alertNewSound = signal('warning');
  readonly alertCounts = signal<Record<string, number>>({});
  readonly alertUnseen = signal(0);
  readonly alertRing = signal(false);

  // ── Highlights / quick commands / command input ──
  readonly highlights = signal<Highlight[]>([]);
  readonly hlForm = signal<HighlightForm | null>(null);
  readonly quickCmds = signal<QuickCmd[]>([]);
  readonly quickEdit = signal(false);
  readonly quickOpen = signal(false);
  readonly quickForm = signal<QuickForm | null>(null);
  /** this page asked the server to find the speed (autobaud) */
  readonly autobauding = signal(false);
  readonly sequences = signal<SeqDef[]>([]);
  readonly seqRun = signal<SeqRun | null>(null);
  /** the sequence being edited (a copy) and its place in the list (-1 = new) */
  readonly seqEdit = signal<{ index: number; def: SeqDef } | null>(null);
  readonly cmd = signal('');
  readonly cmdHistory = signal<string[]>([]);
  cmdHistoryIdx = -1;

  // ── Filters (sub-consoles) and charts ──
  readonly filters = signal<Filter[]>([]);
  /** null = "ALL" */
  readonly activeFilterId = signal<number | null>(null);
  readonly activeFilter = computed(() => {
    const id = this.activeFilterId();
    return id == null ? null : this.filters().find(f => f.id === id) || null;
  });
  readonly activeChartOn = computed(() => !!this.activeFilter()?.chart.on());
  readonly showFilterForm = signal(false);
  readonly editingFilterId = signal<number | null>(null);
  readonly newFilter = new FilterForm();
  readonly chartExpanded = signal(false);
  /** chart width, % of the console area (per device) */
  readonly chartW = signal(46);

  // ── Flashing ──
  readonly showFlash = signal(false);
  /** this machine is the one flashing */
  readonly amFlashing = signal(false);
  /** read-only overlay (another viewer is flashing) */
  readonly flashObserver = signal(false);
  readonly flashMode = signal<FlashMode>('single');
  readonly singleTarget = signal('app');
  readonly singleAddr = signal('0x10000');
  // One file store for both modes (SINGLE's FIRMWARE / FILESYSTEM are the
  // same "app" / "filesystem" slots as FULL FLASH). "custom" is SINGLE-only.
  readonly fullFiles = signal<Record<string, File | null>>({ ...FLASH_SLOTS });
  readonly fullHandles = signal<Record<string, any>>({ ...FLASH_SLOTS });
  readonly fullFileNames = signal<Record<string, string>>({ bootloader: '', partitions: '', otadata: '', app: '', filesystem: '', custom: '' });
  /** bootloader '' = auto (the detected chip's address) */
  readonly fullAddrs = signal<Record<string, string>>({ bootloader: '', partitions: '0x8000', otadata: '0xe000', app: '0x10000', filesystem: '0xc90000' });
  readonly flashBaud = signal(921600);
  /** FULL FLASH from a build folder: its handle (re-read on every FLASH; null with a plain file list) and what it is */
  readonly buildDir = signal<any>(null);
  readonly buildInfo = signal<BuildInfo | null>(null);
  /** when the build's .elf last sent to the server was written (not sent again while unchanged) */
  buildElfT = 0;
  readonly flashLog = signal('');
  readonly flashResult = signal<boolean | null>(null);
  /** what the running (or last) job does: titles and result texts */
  readonly flashOp = signal<FlashOpKind>('write');
  /** the board's partition table, once read (shared: every viewer of the board gets it) */
  readonly partitions = signal<Partition[] | null>(null);
  /** the last region read, ready to save */
  readonly flashRead = signal<FlashReadInfo | null>(null);
  /** what the last core dump read found */
  readonly coredumpFound = signal<'found' | 'none' | 'error' | null>(null);
  /** batch: the other consoles (ids) picked to get the same firmware on the next FLASH NOW (this device only) */
  readonly batchWith = signal<number[]>([]);
  /** batch: the other consoles the last FLASH NOW started on, followed under it */
  readonly batchRun = signal<BatchEntry[]>([]);
  /** batch: the console whose FLASH NOW flashes this one, while it lasts */
  readonly batchFrom = signal<number | null>(null);

  // ── Drag and drop highlights ──
  /** full-flash slot under a dragged file */
  readonly dragKey = signal<string | null>(null);
  readonly dragOver = signal(false);
  readonly elfDrag = signal(false);
  readonly panelDrag = signal(false);

  // ── The stream (plain: changes per line, published once per frame) ──
  /** bumped once per frame while lines arrive: counts re-read */
  readonly uiTick = signal(0);
  ws: WebSocket | null = null;
  term: Terminal | null = null;
  fit: FitAddon | null = null;
  searchAddon: SearchAddon | null = null;
  lineBuffer: LineEntry[] = [];
  stats: PanelStats = { counts: {}, raf: 0, lines: 0, bytes: 0, pending: 0, lastPaintT: 0, lastLineT: 0, silenceFired: false };
  lastSeq = -1;
  /** we closed it (don't print the server's notice too) */
  selfDisconnect = false;
  /** this viewer asked for the core dump: its report opens here when it arrives */
  wantCoredump = false;
  /** our connect request is in flight: connect() attaches the stream, not applyState */
  connecting = false;

  constructor(readonly idx: number) {}

  /**
   * Open a settings section (null = close). Leaving the filter form that
   * lives in the side column discards it, so it doesn't come back as the
   * row above the console.
   */
  setDrawer(key: DrawerKey): void {
    if (this.drawer() === 'filter' && key !== 'filter') {
      this.showFilterForm.set(false);
      this.editingFilterId.set(null);
    }
    this.drawer.set(key);
  }

  /** close the console popovers (VIEW, EXPORT, SERIES) */
  closePops(): void {
    this.viewOpen.set(false);
    this.exportOpen.set(false);
    this.seriesOpen.set(false);
  }
}
