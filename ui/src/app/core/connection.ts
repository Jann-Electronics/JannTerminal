import { ConfirmService } from './confirm';
import { Injectable, effect, inject } from '@angular/core';
import { WS_BASE, enc, getJson, post } from './api';
import { AccessService } from './access';
import { AlertsService } from './alerts';
import { ChartsService } from './charts';
import { CrashService } from './crash';
import { FlashService } from './flash';
import { LayoutService } from './layout';
import { LineEntry, Panel } from './panel.model';
import { hideSig, visibleInAll } from './panel-logic';
import { SequencesService } from './sequences';
import { SetupSyncService } from './setup-sync';
import { StoreService } from './store';
import { TerminalService } from './terminal';
import { PortInfo, UiService } from './ui';
import { lineMatches, nowTs, ruleSig, stripAnsi } from './util';

/**
 * The live link with the server: the console list and connection state
 * (/ws/state), each board's stream (/ws/{port}), the line pipeline and the
 * actions on ports (connect, send, clear…).
 *
 * Lines never touch change detection one by one: they go to the buffer and
 * xterm, and the counts / charts are published once per frame (scheduleUi).
 */
@Injectable({ providedIn: 'root' })
export class ConnectionService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private terminal = inject(TerminalService);
  private charts = inject(ChartsService);
  private alerts = inject(AlertsService);
  private crash = inject(CrashService);
  private flash = inject(FlashService);
  private sync = inject(SetupSyncService);
  /** registers its setup section before the shared setup is loaded */
  private seqs = inject(SequencesService);
  private layout = inject(LayoutService);
  private confirm = inject(ConfirmService);
  private access = inject(AccessService);

  private stateWS: WebSocket | null = null;
  private stateWasOpen = false;
  private stateRetryT: ReturnType<typeof setTimeout> | undefined;
  private hiddenAt = 0;
  private pendingSelect: number | null = null;   // a console we just added: select it when it arrives
  private portPollT: ReturnType<typeof setInterval> | undefined;

  constructor() {
    effect(() => { this.ui.activeTab(); this.sendView(); });
    this.store.onDispose(p => {
      if (p.ws) { const ws = p.ws; p.ws = null; try { ws.close(); } catch { /* closed */ } }
      clearTimeout(p.stats.wsRetryT);
      // this browser's cached setup of that id (the server dropped its copy)
      for (const k of ['smartConsole.filters', 'highlights', 'quickCmds', 'alerts', 'serialCfg', 'fontSize']) {
        try { localStorage.removeItem(`${k}.${p.idx}`); } catch { /* storage off */ }
      }
    });
    // Back from the background (phone app switch / screen off) or the network
    // came back: sockets that look open may be dead; reopen them. The console
    // resumes with only the missed lines (?since), no duplicates.
    document.addEventListener('visibilitychange', () => {
      if (document.hidden) { this.hiddenAt = Date.now(); return; }
      this.revive(!!this.hiddenAt && Date.now() - this.hiddenAt > 15000);
    });
    window.addEventListener('online', () => this.revive(true));
    window.addEventListener('pageshow', e => { if (e.persisted) this.revive(true); });
    // once per second: throughput, silence alert
    setInterval(() => {
      for (const p of this.store.panels()) {
        this.alerts.checkSilence(p);
        const st = p.stats;
        const r = p.rate();
        if (r.lps !== st.lines || r.bps !== st.bytes) p.rate.set({ lps: st.lines, bps: st.bytes });
        st.lines = 0;
        st.bytes = 0;
      }
    }, 1000);
  }

  /** first state + live channel (called once the app is on screen) */
  start(): void {
    this.syncFromBackend();
    this.connectStateWS();
  }

  // ── Console list / state ──
  /**
   * Apply a state snapshot (initial REST or live WS). Idempotent: it acts on
   * transitions only, so it can run on every update without reopening streams.
   */
  applyState(slots: any[]): void {
    if (!Array.isArray(slots)) return;
    const ids: number[] = slots.map(s => s.slot);
    for (const p of this.store.panels()) if (!ids.includes(p.idx)) this.store.dispose(p);
    const created: number[] = [];
    for (const id of ids) if (!this.store.panelById(id)) { this.store.create(id); created.push(id); }
    this.store.order(ids);
    if (this.pendingSelect != null && ids.includes(this.pendingSelect)) { this.ui.activeTab.set(this.pendingSelect); this.pendingSelect = null; }
    if (!ids.includes(this.ui.activeTab())) this.ui.activeTab.set(ids[0]);
    if (!ids.includes(this.ui.focusedPanel())) this.ui.focusedPanel.set(this.ui.activeTab());
    if (created.length) setTimeout(() => this.sync.loadShared(created), 0);   // only the new ones
    this.layout.refitAll();
    for (const s of slots) {
      const p = this.store.panelById(s.slot);
      if (!p) continue;
      if (!p.editingLabel() && typeof s.label === 'string') p.label.set(s.label);
      p.flashing.set(!!s.flashing);
      const run = s.seq || null;
      if (JSON.stringify(run) !== JSON.stringify(p.seqRun())) p.seqRun.set(run);
      if (this.applyLog(p, s)) continue;
      p.reconnecting.set(!!s.reconnecting);
      p.recording.set(s.recording || '');
      p.elf.set(s.elf || null);
      p.csvRecs.set(s.csv || []);
      p.lines.set(s.lines || null);
      if (JSON.stringify(s.link || null) !== JSON.stringify(p.link())) p.link.set(s.link || null);
      // the live speed (it changes with autobaud, from any viewer)
      if (s.connected && s.baud && s.baud !== p.baud()) p.baud.set(s.baud);
      this.applyStats(p, s.stats);
      if (s.cfg && p.connected()) p.serialCfg.update(c => ({ ...c, ...s.cfg }));
      // flashing: the serial is closed but it is NOT a disconnection
      if (s.flashing) {
        if (s.port) p.port.set(s.port);
        continue;
      }
      const wantConnected = !!(s.port && s.connected);
      if (wantConnected && !p.connected() && !p.connecting) {
        // connected by the backend (another viewer, a replug): hook into the stream
        p.port.set(s.port);
        if (s.baud) p.baud.set(s.baud);
        // fresh attach: clean console; reattach after a replug keeps what is shown
        if (!(p.lastSeq >= 0)) {
          this.resetBuffer(p);
          p.term?.clear();
        }
        p.connected.set(true);
        this.setupWS(p);
      } else if (!wantConnected && p.connected()) {
        p.connected.set(false);
        if (p.ws) { p.ws.close(); p.ws = null; }
        if (s.port) p.port.set(s.port);
      } else if (s.port) {
        p.port.set(s.port);
      }
    }
  }

  /** an opened log file in this console (or no longer): its stream, like a board's. True: nothing else to do. */
  private applyLog(p: Panel, s: any): boolean {
    const was = p.logFile();
    const log = s.log || null;
    if (!log) {
      if (!was) return false;
      // closed, or a board took the console
      p.logFile.set(null);
      if (p.ws) { p.ws.close(); p.ws = null; }
      this.clearLocal(p);
      p.crashes.set([]);
      p.lastSeq = -1;
      p.port.set(s.port || null);
      return false;
    }
    if (!was || was.name !== log.name || was.total !== log.total || was.shown !== log.shown) p.logFile.set(log);
    if (p.connected()) p.connected.set(false);
    if (!was || p.port() !== s.port) {
      // a new file: start clean, then the whole buffer comes through the stream
      p.port.set(s.port);
      if (p.ws) { p.ws.close(); p.ws = null; }
      this.clearLocal(p);
      p.crashes.set([]);
      p.lastSeq = -1;
      p.stats.wsLost = false;
      this.setupWS(p);
    }
    return true;
  }

  /** this page keeps a stream on the console: a board connected, or an opened log file */
  private streams(p: Panel): boolean {
    return p.connected() || !!p.logFile();
  }

  private async syncFromBackend(): Promise<void> {
    try {
      const data = await getJson('/api/state');
      if (data) { this.applyServer(data); this.applyState(data.slots); }
    } catch { /* backend not there yet */ }
  }

  private connectStateWS(): void {
    let ws: WebSocket;
    try { ws = new WebSocket(`${WS_BASE}/ws/state`); } catch { setTimeout(() => this.connectStateWS(), 2000); return; }
    this.stateWS = ws;
    ws.onopen = () => {
      if (this.stateWasOpen) this.sync.loadShared();   // pick up changes made while away
      this.stateWasOpen = true;
      this.sendView();
    };
    ws.onmessage = e => {
      let msg: any;
      try { msg = JSON.parse(e.data); } catch { return; }
      this.onStateMessage(msg);
    };
    ws.onclose = () => {
      this.stateWS = null;
      clearTimeout(this.stateRetryT);
      // signed out (the PIN screen is up): no retries, the page reloads once signed in
      this.stateRetryT = setTimeout(() => { if (!this.access.locked()) this.connectStateWS(); }, 2000);
    };
    ws.onerror = () => { try { ws.close(); } catch { /* closed */ } };
  }

  /** the device list shows which console this page is looking at */
  private sendView(): void {
    const ws = this.stateWS;
    if (ws && ws.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: 'view', slot: this.ui.activeTab() }));
  }

  private onStateMessage(msg: any): void {
    if (msg.type === 'welcome') { this.access.myId.set(msg.id); return; }
    if (msg.type === 'signed_out') { this.access.signedOut(); return; }
    if (msg.type === 'setup') {
      const sp = this.store.panelById(msg.slot);
      if (msg.origin !== this.sync.clientId && sp) this.sync.apply(sp, msg.sections);
      return;
    }
    if (msg.type !== 'state') return;
    // console notice BEFORE applying the state (which clears p.connected)
    const ev = msg.event;
    const p = ev && ev.slot != null ? this.store.panelById(ev.slot) : null;
    if (p) {
      if (ev.kind === 'disconnected') {
        if (p.connected() && !p.selfDisconnect) this.ingestLine(p, `\x1b[31m[!] Disconnected (${ev.reason || 'remote'})\x1b[0m\r\n`);
        p.selfDisconnect = false;
      } else if (ev.kind === 'reconnecting') {
        if (!p.selfDisconnect) this.ingestLine(p, `\x1b[33m[~] Connection lost (${ev.reason || 'remote'}) — reconnecting…\x1b[0m\r\n`);
        p.selfDisconnect = false;
      } else if (ev.kind === 'reconnected') {
        this.ingestLine(p, '\x1b[32m[✓] Reconnected\x1b[0m\r\n');
      } else if (ev.kind === 'flash_start' && !p.amFlashing()) {
        // another viewer started a flash job on this board (flashing, erasing, reading): read-only progress
        this.flash.openObserver(p, ev.op);
        if (!p.ws && p.port()) this.setupWS(p);
      } else if (ev.kind === 'flash_end') {
        if (p.amFlashing()) this.flash.recover(p);   // normally flash_done came first and cleared it
        else this.flash.closeObserver(p);
      }
    }
    this.applyServer(msg);
    this.applyState(msg.slots);
  }

  /** what every state snapshot carries besides the consoles: the server's clock and lines per console */
  private applyServer(d: any): void {
    if (Number.isFinite(d.now)) this.store.skew = d.now - Date.now();
    this.applyBuffer(d.buffer);
  }

  /** boots and uptime, counted by the server, in this device's clock */
  private applyStats(p: Panel, st: any): void {
    const local = (t: number) => (t ? t - this.store.skew : 0);
    p.boots.set(st?.boots || 0);
    p.lastBootT.set(local(st?.last_boot || 0));
    p.upSince.set(local(st?.since || 0));
    const recent: string[] = (st?.recent || []).map((r: any) => `${nowTs(local(r.t)).slice(0, 8)} ${r.reason}`);
    if (recent.join('|') !== p.bootReasons().join('|')) p.bootReasons.set(recent);
  }

  /** the server's lines per console: fewer drops the oldest lines here too (the counts are recomputed) */
  private applyBuffer(n: unknown): void {
    if (typeof n !== 'number' || n <= 0 || n === this.store.bufferMax()) return;
    this.store.bufferMax.set(n);
    for (const p of this.store.panels()) {
      const extra = p.lineBuffer.length - n;
      if (extra <= 0) continue;
      p.lineBuffer.splice(0, extra);
      p.stats.counts = {};
      this.scheduleUi(p);
    }
  }

  /** lines kept per console, for every console and viewer */
  async setBufferLines(n: number): Promise<void> {
    const d = await post(`/api/settings?buffer=${n}`);
    if (!d.ok) this.ui.showToast(`Error: ${d.msg}`);
  }

  private revive(force: boolean): void {
    if (!this.stateWS || this.stateWS.readyState > 1 || force) {
      if (this.stateWS) { try { this.stateWS.onclose = null; this.stateWS.close(); } catch { /* closed */ } this.stateWS = null; }
      clearTimeout(this.stateRetryT);
      this.connectStateWS();
    }
    for (const p of this.store.panels()) {
      if (!this.streams(p) || !p.port()) continue;
      if (!p.ws || p.ws.readyState > 1 || force) {
        if (p.ws) { const old = p.ws; p.ws = null; try { old.close(); } catch { /* closed */ } }
        p.stats.wsLost = true;
        clearTimeout(p.stats.wsRetryT);
        p.stats.wsTries = 0;
        this.setupWS(p);
      }
    }
  }

  // ── Port stream ──
  setupWS(p: Panel): void {
    p.ws?.close();
    // ?since = last line painted here: a reattach gets only the new lines
    const since = Number.isFinite(p.lastSeq) ? p.lastSeq : -1;
    const ws = new WebSocket(`${WS_BASE}/ws/${p.port()}?since=${since}`);
    p.ws = ws;
    ws.onopen = () => {
      const st = p.stats;
      st.lastLineT = Date.now();
      st.silenceFired = false;
      const log = p.logFile();
      if (st.wsLost) this.ingestLine(p, '\x1b[32m[✓] Connection resumed\x1b[0m\r\n');
      else if (log) {
        const part = log.shown < log.total ? `the last ${log.shown} of ${log.total} lines` : `${log.total} lines`;
        this.ingestLine(p, `\x1b[36m[+] Log file ${log.name} — ${part}\x1b[0m\r\n`);
      } else {
        p.connT.set(Date.now());
        this.ingestLine(p, `\x1b[32m[+] Connected to /dev/${p.port()} @ ${p.baud()}\x1b[0m\r\n`);
      }
      st.wsLost = false;
      st.wsTries = 0;
    };
    ws.onmessage = e => {
      const msg = JSON.parse(e.data);
      if (msg.type === 'line' || msg.type === 'history') {
        // the hot path: no signal writes per line, scheduleUi publishes once per frame
        if (Number.isFinite(msg.seq)) p.lastSeq = msg.seq;
        // host arrival time: replayed history keeps its real timing (Δt, chart slopes)
        this.ingestLine(p, msg.raw ?? msg.line + '\r\n', Number.isFinite(msg.t) ? msg.t : Date.now());
        if (msg.type === 'line') {
          p.stats.lastLineT = Date.now();
          p.stats.silenceFired = false;
          if (p.alerts().on) this.alerts.check(p, msg.line ?? msg.raw);
        }
        return;
      }
      this.onPortMessage(p, msg);
    };
    ws.onclose = () => {
      if (ws !== p.ws) return;   // replaced or closed on purpose
      p.ws = null;
      if (!this.streams(p)) return;
      // unexpected close (app switch, sleep, Wi-Fi hiccup): retry
      if (!p.stats.wsLost) this.ingestLine(p, '\x1b[33m[~] Connection lost — reconnecting…\x1b[0m\r\n');
      p.stats.wsLost = true;
      this.scheduleWsRetry(p);
    };
  }

  private onPortMessage(p: Panel, msg: any): void {
    switch (msg.type) {
      case 'cleared':
        this.clearLocal(p);   // someone cleared this console
        break;
      case 'echo':
        // a command from another viewer (ours is echoed locally)
        if (msg.origin !== this.sync.clientId && p.showEcho()) {
          this.ingestLine(p, `\x1b[33m> ${msg.cmd}\x1b[0m\x1b[2m  (${msg.from || 'remote'})\x1b[0m\r\n`);
        }
        break;
      case 'crash':
        this.crash.add(p, msg.report, !msg.replay);
        break;
      case 'flash_output':
        this.flash.appendLog(p, msg.line);
        break;
      case 'flash_done':
        this.flash.done(p, msg);
        break;
      case 'reconnected':
        this.ingestLine(p, '\x1b[32m[+] Serial reconnected after flash\x1b[0m\r\n');
        break;
      case 'disconnected':
        // the backend saw the USB unplugged (prints only if still connected here)
        if (p.connected()) {
          this.ingestLine(p, `\x1b[31m[!] Device disconnected (${msg.reason || 'unplugged'})\x1b[0m\r\n`);
          this.ui.showToast(`Disconnected: ${p.port()} (device removed)`);
        }
        p.connected.set(false);
        p.selfDisconnect = true;
        if (p.ws) { p.ws.close(); p.ws = null; }
        break;
    }
  }

  /** retries: 1 s, 2 s, 4 s … up to 10 s */
  private scheduleWsRetry(p: Panel): void {
    const st = p.stats;
    clearTimeout(st.wsRetryT);
    const n = st.wsTries || 0;
    st.wsTries = n + 1;
    st.wsRetryT = setTimeout(() => {
      if (this.streams(p) && !p.ws && p.port() && !this.access.locked()) this.setupWS(p);
    }, Math.min(10000, 1000 * 2 ** n));
  }

  // ── Line pipeline ──
  /**
   * EVERY serial line enters here: buffered (with its time and plain text),
   * counted, painted if it belongs to the active tab, fed to the charts.
   */
  ingestLine(p: Panel, raw: string, t = Date.now()): void {
    const entry: LineEntry = { raw, ts: nowTs(t), t, plain: stripAnsi(raw) };
    const st = p.stats;
    st.lines++;
    st.bytes += raw.length;
    const buf = p.lineBuffer;
    buf.push(entry);
    const evicted = buf.length > this.store.bufferMax() ? buf.shift() : null;
    const filters = p.filters();
    // keep the cached counts up to date incrementally
    const counts = st.counts;
    for (const flt of filters) {
      const c = counts[flt.id];
      if (!c || c.sig !== ruleSig(flt)) continue;   // recomputed lazily
      if (lineMatches(entry.plain, flt)) c.n++;
      if (evicted && lineMatches(evicted.plain, flt)) c.n--;
    }
    const shownInAll = visibleInAll(p, entry.plain);
    const ca = counts['__all'];
    if (ca && ca.sig === hideSig(p)) {
      if (shownInAll) ca.n++;
      if (evicted && visibleInAll(p, evicted.plain)) ca.n--;
    }
    this.scheduleUi(p);
    const f = p.activeFilter();
    if (p.consolePaused()) st.pending++;   // shown on the resume button
    else if (f ? lineMatches(entry.plain, f) : shownInAll) this.terminal.paintLine(p, entry);
    for (const flt of filters) {
      if (flt.chart.on() && lineMatches(entry.plain, flt)) this.charts.feed(flt, entry.plain, entry.t);
    }
  }

  /** one UI refresh per frame (counts, charts, rate), however many lines came */
  private scheduleUi(p: Panel): void {
    const st = p.stats;
    if (st.raf) return;
    st.raf = requestAnimationFrame(() => {
      st.raf = 0;
      p.uiTick.update(n => n + 1);
      this.charts.flush(p);
    });
  }

  resetBuffer(p: Panel): void {
    p.lineBuffer = [];
    p.stats.counts = {};
    p.uiTick.update(n => n + 1);
  }

  clearLocal(p: Panel): void {
    this.resetBuffer(p);
    p.term?.clear();
    // charts are fed from the buffer: they start blank too
    for (const f of p.filters()) {
      f.chart.sampleHz.set(0);
      f.chart.avgDt = 0;
      this.charts.reseed(p, f);
    }
  }

  clearPanel(p: Panel): void {
    this.clearLocal(p);
    post(`/api/ports/${p.port()}/clear`).catch(() => {});
  }

  // ── Connect / disconnect ──
  async connect(p: Panel): Promise<void> {
    const c = p.serialCfg();
    // the state broadcast for this connect can arrive before the reply: without
    // the flag, applyState would open a second stream (two "Connected" lines)
    p.connecting = true;
    let d: any;
    try {
      d = await post(`/api/ports/${p.port()}/connect?baud=${p.baud()}&slot=${p.idx}&bytesize=${c.bytesize}&parity=${c.parity}&stopbits=${c.stopbits}&flow=${c.flow}&link=${encodeURIComponent(p.linkChoice())}`);
    } finally {
      p.connecting = false;
    }
    if (!d.ok) { this.ui.showToast(`Error: ${d.msg}`); return; }
    this.resetBuffer(p);
    p.lastSeq = -1;
    p.term?.clear();
    p.connected.set(true);
    this.setupWS(p);
    this.ui.showToast(`Connected: /dev/${p.port()}`);
  }

  async disconnect(p: Panel): Promise<void> {
    if (p.ws) { p.ws.close(); p.ws = null; }
    p.connected.set(false);
    p.reconnecting.set(false);
    p.lastSeq = -1;
    this.ingestLine(p, '\x1b[31m[!] Disconnected\x1b[0m\r\n');
    p.selfDisconnect = true;   // don't duplicate the /ws/state notice
    await post(`/api/ports/${p.port()}/disconnect`);
    this.ui.showToast(`Disconnected: /dev/${p.port()}`);
  }

  /** CONN / DISC: whichever applies now */
  toggleConnection(p: Panel): void {
    if (p.logFile()) this.closeLog(p);
    else if (p.connected() || p.reconnecting()) this.disconnect(p);
    else this.openPortSelect(p.idx);
  }

  // ── Port picker ──
  async scanPorts(): Promise<void> {
    const ports: PortInfo[] = await getJson('/api/ports/scan');
    // replace the list only when it changed (no flicker while polling)
    const key = (l: PortInfo[]) => l.map(x => x.device + '|' + x.description).join(',');
    if (key(ports) !== key(this.ui.ports())) this.ui.ports.set(ports);
  }

  async openPortSelect(idx: number): Promise<void> {
    this.ui.portTarget.set(idx);
    this.ui.ports.set([]);
    await this.scanPorts().catch(() => {});
    this.ui.portModalOpen.set(true);
    // rescan while open: plugged boards show up on their own
    clearInterval(this.portPollT);
    this.portPollT = setInterval(() => {
      if (!this.ui.portModalOpen()) { clearInterval(this.portPollT); return; }
      this.scanPorts().catch(() => {});
    }, 1000);
  }

  closePortSelect(): void {
    this.ui.portModalOpen.set(false);
    clearInterval(this.portPollT);
  }

  /** the OTHER console holding this port (connected or reconnecting), or null */
  portOwner(device: string): Panel | null {
    const id = device.replace('/dev/', '');
    const target = this.ui.portTarget();
    return this.store.panels().find(p => p.idx !== target && p.port() === id && (p.connected() || p.reconnecting())) || null;
  }

  /** clicking a port connects right away, unless another console owns it */
  async pickPort(device: string): Promise<void> {
    if (this.portOwner(device)) return;
    const p = this.store.panelById(this.ui.portTarget());
    if (!p) return;
    p.port.set(device.replace('/dev/', ''));
    this.closePortSelect();
    await this.connect(p);
  }

  // ── Consoles ──
  /** a new console (from a preset); its id, or null when it could not be added */
  async addConsole(preset = ''): Promise<number | null> {
    try {
      const d = await post(`/api/consoles${preset ? `?preset=${enc(preset)}` : ''}`);
      if (!d.ok) { this.ui.showToast(d.msg || 'Could not add a console'); return null; }
      // the state may arrive before this response: select it either way
      if (this.store.panelById(d.id)) this.layout.selectTab(d.id);
      else this.pendingSelect = d.id;
      return d.id;
    } catch {
      this.ui.showToast('Could not add a console');
      return null;
    }
  }

  /** stop showing an opened log file: the console is empty again, for every viewer */
  async closeLog(p: Panel): Promise<void> {
    try {
      const d = await post(`/api/ports/${p.port()}/disconnect`);
      if (!d.ok) this.ui.showToast(`Error: ${d.msg}`);
    } catch {
      this.ui.showToast('Could not close the log');
    }
  }

  async closeConsole(p: Panel): Promise<void> {
    const busy = p.connected() || p.reconnecting();
    if (busy && !(await this.confirm.ask({ title: 'Close console', message: `Disconnect ${p.name()} (${p.port()}) and close it?`, ok: 'CLOSE', danger: true }))) return;
    try {
      const d = await post(`/api/consoles/${p.idx}/close`);
      if (!d.ok) this.ui.showToast(d.msg || 'Could not close the console');
    } catch {
      this.ui.showToast('Could not close the console');
    }
  }

  /** confirm the name: every viewer sees it */
  commitLabel(p: Panel): void {
    if (!p.editingLabel()) return;   // Enter then blur: once
    p.editingLabel.set(false);
    post(`/api/slots/${p.idx}/label?label=${enc(p.label().trim())}`).catch(() => {});
  }

  // ── Commands ──
  sendOne(p: Panel, cmd: string): void {
    if (!p.connected() || !cmd.trim()) return;
    if (p.ws && p.ws.readyState === WebSocket.OPEN) {
      p.ws.send(JSON.stringify({ type: 'cmd', cmd, lineEnding: p.lineEnding(), origin: this.sync.clientId }));
    }
    if (p.showEcho()) this.ingestLine(p, `\x1b[33m> ${cmd}\x1b[0m\r\n`);
    if (p.cmdHistory()[0] !== cmd) p.cmdHistory.update(h => [cmd, ...h].slice(0, 50));
    p.cmdHistoryIdx = -1;
  }

  sendCmd(p: Panel): void {
    const cmd = p.cmd();
    if (!p.connected() || !cmd.trim()) return;
    this.sendOne(p, cmd);
    p.cmd.set('');
  }

  historyUp(p: Panel): void {
    const h = p.cmdHistory();
    if (!h.length) return;
    p.cmdHistoryIdx = Math.min(p.cmdHistoryIdx + 1, h.length - 1);
    p.cmd.set(h[p.cmdHistoryIdx]);
  }

  historyDown(p: Panel): void {
    if (p.cmdHistoryIdx <= 0) { p.cmdHistoryIdx = -1; p.cmd.set(''); return; }
    p.cmdHistoryIdx--;
    p.cmd.set(p.cmdHistory()[p.cmdHistoryIdx]);
  }

  selectHistory(p: Panel, cmd: string): void {
    p.cmd.set(cmd);
    p.cmdHistoryIdx = p.cmdHistory().indexOf(cmd);
    p.showHistory.set(false);
  }
}
