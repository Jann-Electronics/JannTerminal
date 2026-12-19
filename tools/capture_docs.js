// Documentation screenshots + GIF frame sequences.
// 1) npm run demo   2) node tools/capture_docs.js [desk,window,light,mobile,gifs]
// 3) python tools/make_gifs.py     (PNG go straight to docs/images, GIF frames to tools/.frames)
const puppeteer = require("puppeteer-core");
const fs = require("fs");
const path = require("path");
const OUT = path.join(__dirname, "..", "docs", "images");
const FR = path.join(__dirname, ".frames");
fs.mkdirSync(OUT, { recursive: true });
fs.mkdirSync(FR, { recursive: true });
const wait = ms => new Promise(r => setTimeout(r, ms));
const BASE = "http://127.0.0.1:8799";
const ONLY = process.argv[2] ? process.argv[2].split(",") : null;
const want = k => !ONLY || ONLY.includes(k);

(async () => {
  const b = await puppeteer.launch({
    executablePath: process.env.CHROME_PATH || "C:/Program Files/Google/Chrome/Application/chrome.exe",
    headless: "new", args: ["--disable-gpu", "--hide-scrollbars"],
  });
  const errs = [];

  // `desktop`: the page thinks it runs in the desktop window (title bar, App data, MCP), with made-up answers
  async function page(w = 1440, h = 860, mobile = false, theme = "dark", desktop = false) {
    const ctx = await b.createBrowserContext();
    const pg = await ctx.newPage();
    pg.on("pageerror", e => errs.push(e.message));
    pg.on("dialog", d => d.accept());
    await pg.emulate({
      viewport: { width: w, height: h, deviceScaleFactor: mobile ? 2 : 1, isMobile: mobile, hasTouch: mobile },
      userAgent: mobile ? "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 Chrome/126 Mobile Safari/537.36"
                        : "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/126 Safari/537.36",
    });
    await pg.evaluateOnNewDocument(t => { try { localStorage.setItem("theme", t); } catch (e) {} }, theme);
    if (desktop) await pg.evaluateOnNewDocument(() => {
      const exe = "C:\\Tools\\JANN-Terminal.exe", home = "C:\\Users\\you";
      const answers = {
        window_frame: true, window_maximized: false, app_data_notice: true,
        app_data_info: { logs: home + "\\Desktop", folders: [
          { kind: "data", path: home + "\\AppData\\Local\\JANN Terminal", bytes: 18_400_000 },
          { kind: "webview", path: home + "\\AppData\\Local\\com.jannelectronics.terminal", bytes: 42_700_000 }] },
        claude_status: { exe, url: null, http: "http://192.168.1.50:8081/mcp",
          code: { registered: true, command: exe + " --mcp", up_to_date: true, cli: "claude" },
          desktop: { registered: false, command: null, up_to_date: false, installed: true, config: null } },
      };
      window.isTauri = true;
      window.__TAURI_INTERNALS__ = { invoke: async cmd => answers[cmd] ?? null };
    });
    await pg.evaluateOnNewDocument(() => {
      window.__jannShim = () => {
        const c = window.__jann;
        return {
          // the app's state is in signals: read with x(), write with x.set(v)
          get panels() { return c.store.panels(); }, get theme() { return c.ui.theme(); },
          closeCrash: () => c.ui.closeCrash(), setAppDrawer: v => c.ui.appDrawer.set(v),
          get presets() { return c.presets; }, get ws() { return c.workspaces; }, get bc() { return c.broadcast; },
          addFilter: (p, pattern, extra = {}) => { c.filters.startNew(p); p.newFilter.reset({ pattern, ...extra }); c.filters.submit(p); },
          addQuick: (p, label, cmd) => { c.quick.newCmd(p); const f = p.quickForm(); f.label.set(label); f.cmd.set(cmd); c.quick.save(p); },
          addHl: (p, rule) => { c.highlights.newRule(p); const f = p.hlForm(); for (const [k, v] of Object.entries(rule)) f[k].set(v); c.highlights.saveForm(p); },
          alertsOn: p => c.alerts.update(p, { on: true }),
          selectConsole: (p, id) => c.filters.select(p, id), submitFilter: p => c.filters.submit(p), removeFilter: (p, id) => c.filters.remove(p, id),
          startNewFilter: p => c.filters.startNew(p), closeFilterForm: p => c.filters.closeForm(p),
          toggleFilterChart: (p, f) => c.filters.toggleChart(p, f), toggleChartSeries: (f, n) => c.filters.toggleSeries(c.store.panels().find(p => p.filters().some(x => x.chart === f.chart)), f, n),
          toggleChartPause: (p, f) => c.charts.togglePause(p, f), clearChartMarks: ch => c.charts.clearMarks(ch),
          setViewMode: m => c.layout.setViewMode(m), onTabClick: id => c.layout.selectTab(id),
          openDrawer: (p, k) => c.panelUi.openDrawer(p, k), toggleSideMenu: p => c.panelUi.toggleSideMenu(p),
          toggleBroadcast: () => c.broadcast.toggle(), toggleTheme: () => c.shell.toggleTheme(), toggleFlash: p => c.flash.toggle(p),
          toggleConsolePause: p => c.view.toggleConsolePause(p), toggleAutoScroll: p => c.view.toggleAutoScroll(p), setTsMode: (p, m) => c.view.setTsMode(p, m),
          toggleSearch: p => c.terminal.toggleSearch(p), closeSearch: p => c.terminal.closeSearch(p),
          saveQuick: p => c.quick.save(p), persistQuick: p => c.quick.persist(p), editQuick: (p, q) => c.quick.edit(p, q),
          addAlertPattern: p => c.alerts.addPattern(p),
          savePreset: p => c.presets.save(p), openWorkspaces: () => c.workspaces.toggle(), saveWorkspace: () => c.workspaces.save(),
          addConsole: (pr) => c.conn.addConsole(pr), closeConsole: p => c.conn.closeConsole(p),
          openPortSelect: id => c.conn.openPortSelect(id), closePortSelect: () => c.conn.closePortSelect(),
        };
      };
    });
    await pg.goto(BASE + "/", { waitUntil: "networkidle2" });
    await wait(2500);
    const S = code => pg.evaluate(new Function(`const st = window.__jannShim(); return (async()=>{${code}})();`));
    if (theme === "light") await S(`if (st.theme !== "light") st.toggleTheme()`);
    if (theme === "dark") await S(`if (st.theme === "light") st.toggleTheme()`);
    // the chart series with another scale stay hidden in the shots
    await S(`for (const p of st.panels) for (const f of p.filters()) if (f.chart.on())
      for (const n of ["Raw", "press"]) if (f.chart.seriesNames().includes(n) && !f.chart.isHidden(n)) st.toggleChartSeries(f, n);`).catch(() => {});
    await wait(300);
    return { pg, S };
  }
  // no shot with a toast over it, nor with a flash job still running
  const noToast = pg => pg.waitForFunction(() => !document.querySelector(".toast"), { timeout: 15000 });
  const flashDone = pg => pg.waitForFunction(() => !window.__jann.store.panels().some(p => p.flashing()), { timeout: 60000 });
  const shot = async (pg, name, clip) => { await noToast(pg); await pg.screenshot({ path: path.join(OUT, name + ".png"), clip }); };
  const shotTmp = async (pg, name) => { await noToast(pg); await pg.screenshot({ path: path.join(FR, name + ".png") }); };
  const rect = (pg, sel, pad = 0, nth = 0) => pg.evaluate((sel, pad, nth) => {
    const e = document.querySelectorAll(sel)[nth]; if (!e) return null;
    const r = e.getBoundingClientRect();
    return { x: Math.max(0, r.x - pad), y: Math.max(0, r.y - pad), width: r.width + 2 * pad, height: r.height + 2 * pad };
  }, sel, pad, nth);
  const union = (...rs) => {
    const x = Math.min(...rs.map(r => r.x)), y = Math.min(...rs.map(r => r.y));
    return { x, y, width: Math.max(...rs.map(r => r.x + r.width)) - x, height: Math.max(...rs.map(r => r.y + r.height)) - y };
  };
  // an app panel, cut under its last element
  const drawer = async pg => {
    const r = await rect(pg, ".app-drawer");
    const last = await pg.evaluate(() => [...document.querySelectorAll(".app-drawer .drawer-body > *")].pop().getBoundingClientRect().bottom);
    return { ...r, height: Math.min(r.height, last + 14 - r.y) };
  };
  // frame recorder for GIFs
  function recorder(pg, name, every = 110) {
    const dir = path.join(FR, name); fs.rmSync(dir, { recursive: true, force: true }); fs.mkdirSync(dir, { recursive: true });
    let on = true, n = 0; const times = [];
    const loop = (async () => {
      while (on) {
        const t = Date.now();
        await pg.screenshot({ path: path.join(dir, String(n).padStart(4, "0") + ".png") });
        times.push(Date.now()); n++;
        const left = every - (Date.now() - t); if (left > 0) await wait(left);
      }
    })();
    return async () => { on = false; await loop; fs.writeFileSync(path.join(dir, "times.json"), JSON.stringify(times)); };
  }
  const demo = (what, port) => fetch(`${BASE}/__demo/${what}?port=${port}`, { method: "POST" });

  // ── shared setup (server side: every page sees it) ──
  {
    const { pg, S } = await page();
    await S(`
      const [m, e] = st.panels;
      const add = (p, pattern, extra = {}) => st.addFilter(p, pattern, extra);
      add(m, "IMotor"); add(m, "pid"); st.selectConsole(m, null);
      add(e, "env"); add(e, "imu"); add(e, "ble"); st.selectConsole(e, null);
      for (const [label, cmd] of [["status","sys -status"],["motor on","motor -pp 20"],["motor off","motor -pp 0"],["reboot","sys -reboot"]]) st.addQuick(m, label, cmd);
      m.quickOpen.set(true); st.persistQuick(m);
      for (const [label, cmd] of [["read","env -read"],["calib","imu -calib"]]) st.addQuick(e, label, cmd);
      st.addHl(m, {pattern:"mqtt", useFg:true, fg:"#ffb020", useBg:true, bg:"#3a2a00", scope:"line"});
      st.addHl(m, {pattern:"rpm=\\\\d+", regex:true, useFg:true, fg:"#000000", useBg:true, bg:"#00d4aa", scope:"match"});
      st.alertsOn(e); e.alertNew.set("adv start failed"); e.alertNewSound.set("warning"); st.addAlertPattern(e);
      st.alertsOn(m);
    `);
    await wait(1500);
    // charts on (env: hide press, it has another scale)
    await S(`const [m, e] = st.panels;
      st.toggleFilterChart(m, m.filters()[0]);
      st.toggleFilterChart(e, e.filters()[0]);`);
    await wait(1500);
    await S(`const mf = st.panels[0].filters()[0]; if (!mf.chart.isHidden("Raw")) st.toggleChartSeries(mf, "Raw");
      const e = st.panels[1]; const f = e.filters()[0]; if (!f.chart.isHidden("press")) st.toggleChartSeries(f, "press");
      st.selectConsole(st.panels[0], null); st.selectConsole(e, null);`);
    await wait(800);
    await pg.browserContext().close();
  }

  // ── desktop, dark ──
  if (want("desk")) {
    const { pg, S } = await page();
    await S(`st.setViewMode('grid'); st.selectConsole(st.panels[0], st.panels[0].filters()[0].id);`);
    await wait(4000);
    await S(`const f = st.panels[0].filters()[0]; if (f.chart.seriesNames().includes("Raw") && !f.chart.isHidden("Raw")) st.toggleChartSeries(f, "Raw");`);
    await wait(1500);
    await shot(pg, "overview");
    // the tour describes the default view: header, console tabs, console header
    await S(`st.setViewMode('single'); st.onTabClick(st.panels[0].idx);`); await wait(800);
    const ph = await rect(pg, ".panel-header", 0, 0);
    await shot(pg, "header", { x: 0, y: 0, width: 1440, height: ph.y + ph.height });
    await S(`st.setViewMode('grid');`); await wait(800);

    // status bar + quick bar + input of B1
    const sb = await rect(pg, ".statusbar", 0, 0), qb = await rect(pg, ".quick-bar", 0, 0);
    await shot(pg, "commands", union(sb, qb));
    await shot(pg, "statusbar", sb);

    // quick edit mode
    await S(`const m = st.panels[0]; m.quickEdit.set(true); st.editQuick(m, m.quickCmds()[1]);`); await wait(400);
    const qb2 = await rect(pg, ".quick-bar", 0, 0), qf = await rect(pg, ".quick-form", 0, 0);
    await shot(pg, "quick-edit", union(qb2, qf));
    await S(`const m = st.panels[0]; m.quickEdit.set(false); m.quickForm.set(null);`);

    // VIEW popup (B2)
    await S(`const e = st.panels[1]; st.setTsMode(e, 'clock'); e.viewOpen.set(true);`); await wait(600);
    const p2 = await rect(pg, ".panel", 0, 1);
    await shot(pg, "view-menu", { x: p2.x, y: p2.y, width: p2.width, height: 330 });
    await S(`const e = st.panels[1]; e.viewOpen.set(false);`);

    // search (B2)
    await S(`const e = st.panels[1]; st.toggleSearch(e);`); await wait(300);
    await pg.keyboard.type("hum"); await wait(400);
    await S(`const e = st.panels[1]; e.consolePaused() || st.toggleConsolePause(e);`); await wait(400);
    await shot(pg, "search", { x: p2.x, y: p2.y, width: p2.width, height: 420 });
    await S(`const e = st.panels[1]; st.closeSearch(e); st.toggleConsolePause(e); st.setTsMode(e, 'off');`);

    // filter tabs + new filter form (B2)
    await S(`const e = st.panels[1]; st.startNewFilter(e); e.newFilter.pattern.set("temp");`);
    await wait(300);
    await shot(pg, "filters", { x: p2.x, y: p2.y, width: p2.width, height: 240 });
    await S(`const e = st.panels[1]; st.closeFilterForm(e);`);

    // port picker on a third (empty) console
    await S(`await st.addConsole();`); await wait(1200);
    await S(`await st.openPortSelect(st.panels[2].idx);`); await wait(800);
    await shot(pg, "port-select", await rect(pg, ".modal", 12));
    await S(`st.closePortSelect();`);
    await wait(300);
    // the connection profile of a board with USB in its firmware (COM11), with the DTR / RTS buttons
    await S(`st.setViewMode('single'); st.onTabClick(st.panels[2].idx);
      const c = window.__jann, p = st.panels[2]; p.port.set("COM11"); await c.conn.connect(p); st.openDrawer(p, 'serial');`); await wait(800);
    await pg.evaluate(() => [...document.querySelectorAll("app-serial-settings .ctrl-btn")].find(b => b.textContent.trim() === "MANUAL").click());
    await wait(400);
    await shot(pg, "connection-profile", await pg.evaluate(() => {
      const e = document.querySelector("app-serial-settings"), d = e.closest(".drawer").getBoundingClientRect();
      const top = e.querySelector(".sep").getBoundingClientRect().bottom, end = [...e.children].pop().getBoundingClientRect().bottom;
      return { x: d.x, y: top + 1, width: d.width, height: end - top + 12 };
    }));
    await S(`const c = window.__jann, p = st.panels[2]; p.setDrawer(null); await c.conn.disconnect(p);`); await wait(400);
    // the + chooser comes later (needs a preset)

    // broadcast
    await S(`st.setViewMode('grid'); st.toggleBroadcast();`); await wait(400);
    await pg.keyboard.type("sys -status"); await wait(200);
    await shot(pg, "broadcast", { x: 0, y: 0, width: 1440, height: 200 });
    await S(`st.bc.cmd.set(""); st.toggleBroadcast(); await st.closeConsole(st.panels[2]);`); await wait(800);

    // flash panel (B1)
    const panel = async i => rect(pg, ".panel", 0, i);
    await S(`const m = st.panels[0]; st.selectConsole(m, null); st.toggleFlash(m); m.flashMode.set('single');`); await wait(500);
    const flashClip = async () => { const o = await rect(pg, ".flash-overlay", 0, 0);
      const rows = await pg.$$eval(".flash-overlay .flash-row", es => es.filter(e => e.offsetParent).map(e => e.getBoundingClientRect().bottom));
      return { ...o, height: Math.max(...rows) - o.y + 16 }; };
    await shot(pg, "flash-single", await flashClip());
    await S(`st.panels[0].flashMode.set('full');`); await wait(300);
    await shot(pg, "flash-full", await flashClip());
    // FROM BUILD FOLDER: an ESP-IDF project in the browser's private file system; its .elf stays out of the server
    await S(`const root = await navigator.storage.getDirectory(), dir = await root.getDirectoryHandle("motor-fw", { create: true });
      const build = await dir.getDirectoryHandle("build", { create: true });
      const put = async (path, data) => { const parts = path.split("/"); let d = build;
        for (const x of parts.slice(0, -1)) d = await d.getDirectoryHandle(x, { create: true });
        const w = await (await d.getFileHandle(parts.pop(), { create: true })).createWritable(); await w.write(data); await w.close(); };
      await put("flasher_args.json", JSON.stringify({ bootloader: { offset: "0x0", file: "bootloader/bootloader.bin" },
        "partition-table": { offset: "0x8000", file: "partition_table/partition-table.bin" }, otadata: { offset: "0xe000", file: "ota_data_initial.bin" },
        app: { offset: "0x10000", file: "motor-fw.bin" },
        flash_files: { "0x0": "bootloader/bootloader.bin", "0x8000": "partition_table/partition-table.bin", "0xe000": "ota_data_initial.bin",
          "0x10000": "motor-fw.bin", "0xc90000": "storage.bin" }, extra_esptool_args: { chip: "esp32s3" } }));
      await put("project_description.json", JSON.stringify({ app_elf: "motor-fw.elf" }));
      for (const [f, n] of [["bootloader/bootloader.bin", 21000], ["partition_table/partition-table.bin", 3072], ["ota_data_initial.bin", 8192],
        ["motor-fw.bin", 900000], ["storage.bin", 400000], ["motor-fw.elf", 64]]) await put(f, new Uint8Array(n));
      window.showDirectoryPicker = async () => dir;
      const real = window.fetch; window.fetch = (u, o) => String(u).endsWith("/elf") ? Promise.resolve(new Response('{"ok":true}')) : real(u, o);
      await window.__jann.flash.pickBuild(st.panels[0]);`); await wait(300);
    await shot(pg, "flash-build", await flashClip());
    // a wide console keeps the output beside the panel
    await S(`st.setViewMode('single'); st.onTabClick(st.panels[0].idx); window.__jann.flash.start(st.panels[0]);`);
    await pg.waitForFunction(() => document.querySelector(".flash-result"), { timeout: 60000 }); await wait(3000);
    await shot(pg, "flash-column");
    await S(`const m = st.panels[0], f = window.__jann.flash; f.dropBuild(m); for (const k of ["bootloader", "partitions", "otadata", "app", "filesystem"]) f.clearFile(m, k);
      st.toggleFlash(m); st.toggleFlash(m); st.setViewMode('grid');`); await wait(600);
    // TOOLS: the demo board's partition table, and the nvs backup ready to save
    await S(`const m = st.panels[0]; m.flashMode.set('tools'); await window.__jann.flash.readPartitions(m);`); await flashDone(pg); await wait(300);
    await S(`const m = st.panels[0]; await window.__jann.flash.readPartition(m, m.partitions()[0]);`); await flashDone(pg); await wait(300);
    await shot(pg, "flash-tools", await flashClip());
    // batch: B1's firmware on B2 too, after it ended
    await S(`const [m, e] = st.panels; m.flashMode.set('single'); m.batchWith.set([e.idx]);
      const f = new File([new Uint8Array(300000)], 'firmware.bin'); m.fullFiles.update(x => ({ ...x, app: f })); m.fullFileNames.update(x => ({ ...x, app: 'firmware.bin' }));
      await window.__jann.flash.start(m);`); await flashDone(pg); await wait(300);
    await shot(pg, "flash-batch", await flashClip());
    await S(`const [m, e] = st.panels; m.batchWith.set([]); m.batchRun.set([]); window.__jann.flash.clearFile(m, 'flashFile'); st.toggleFlash(e); st.toggleFlash(m);`); await wait(300);

    // drawer sections (B1 and B2)
    for (const [i, key, name] of [[0, "serial", "settings-serial"], [1, "alerts", "settings-alerts"], [0, "hl", "settings-colors"],
                                  [0, "elf", "settings-elf"], [0, "log", "settings-log"]]) {
      await S(`st.openDrawer(st.panels[${i}], '${key}');`); await wait(500);
      await shot(pg, name, await panel(i));
      await S(`st.panels[${i}].setDrawer(null);`); await wait(200);
    }

    // command sequences: two saved, one running
    await S(`const s = window.__jann.seqs, m = st.panels[0];
      m.sequences.set([
        { name: "ping loop", repeat: 100, stopOnFail: false, steps: [{ kind: "send", cmd: "ping" }, { kind: "until", pattern: "ping", regex: false, case: false, timeout: 5000 }, { kind: "wait", ms: 1000 }] },
        { name: "reboot check", repeat: 1, stopOnFail: true, steps: [{ kind: "send", cmd: "sys -reboot" }, { kind: "until", pattern: "ready", regex: false, case: false, timeout: 10000 }] }]);
      s['persist'](m);`); await wait(800);
    await S(`await window.__jann.seqs.run(st.panels[0], "ping loop"); st.openDrawer(st.panels[0], 'seq');`); await wait(4500);
    await shot(pg, "sequences", await panel(0));
    await S(`await window.__jann.seqs.stop(st.panels[0]); st.panels[0].setDrawer(null);`); await wait(600);

    // presets: save one, show the library, then the + chooser
    await S(`const m = st.panels[0]; st.openDrawer(m, 'profile'); st.presets.name.set("Motor bench"); await st.savePreset(m);`); await wait(600);
    await S(`const e = st.panels[1]; st.openDrawer(e, 'profile'); st.presets.name.set("Env node"); await st.savePreset(e); st.panels[0].setDrawer(null);`); await wait(600);
    await shot(pg, "settings-presets", await panel(1));
    await S(`st.panels[1].setDrawer(null);`); await wait(200);
    // the "+" with the tabs: one console at a time (in the grid it sits in the header)
    await S(`st.setViewMode('single');`); await wait(600);
    // a large window has the "+" in the header (the tabs have it only in a small one)
    await pg.click(".tab-add, header .ctrl-btn[title=\"Add a console\"]"); await wait(600);
    // the tabs, the + and the whole menu
    const menu = await rect(pg, ".add-menu", 12, 0);
    await shot(pg, "add-console", { x: 0, y: 0, width: 1440, height: menu.y + menu.height });
    await pg.keyboard.press("Escape"); await S(`st.presets.menu.set(null); st.setViewMode('grid');`); await wait(400);

    // a saved log (B1's, with colors) opened back: B1 has a board, so it opens in a new console
    {
      const post = p => fetch(BASE + p, { method: "POST" }).then(r => r.json());
      const rec = await post("/api/slots/0/log/start?name=motor-bench&ansi=1");
      await wait(1500);
      await post("/api/slots/0/log/stop"); await wait(1500);
      const text = require("fs").readFileSync(rec.path, "latin1");
      await pg.evaluate(t => window.__jann.sessionLog.open(window.__jann.store.panels()[0], new File([t], "motor-bench.log")), text);
      await wait(2500);
      await S(`st.setViewMode('single'); st.onTabClick(st.panels[2].idx);`); await wait(1200);
      await shot(pg, "log-open", await panel(2));
      await S(`await st.closeConsole(st.panels[2]); st.setViewMode('grid');`); await wait(800);
    }

    // workspaces
    await S(`st.openWorkspaces(); st.ws.name.set("Motor bench A"); await st.saveWorkspace();`); await wait(700);
    await S(`st.ws.name.set(""); st.setAppDrawer('workspace');`); await wait(300);
    await shot(pg, "workspaces", await rect(pg, ".app-drawer", 0, 0));
    await S(`st.setAppDrawer(null);`);

    // bench: two boots and a crash first, so not every number is zero
    for (const q of ["boot?port=COM5", "boot?port=COM5", "crash?port=COM7"]) { await fetch(`${BASE}/__demo/${q}`, { method: "POST" }); await wait(700); }
    await S(`st.closeCrash(); window.__jann.bench.toggle();`); await wait(2500);
    const bench = await rect(pg, ".app-drawer", 0, 0);
    bench.height = (await rect(pg, ".bench-btns", 0, 0)).y + 46 - bench.y;   // down to the buttons
    await shot(pg, "bench", bench);
    await S(`st.setAppDrawer(null);`);

    // access: a PIN on (this machine never needs it), then the PIN screen another device sees
    const pinBody = pin => ({ method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify({ pin }) });
    await fetch(`${BASE}/api/auth/pin`, pinBody("2468"));
    await S(`window.__jann.access.toggle();`); await wait(2500);
    await shot(pg, "access", await drawer(pg));
    await S(`st.setAppDrawer(null); window.__jann.access.status.set({ required: true, ok: false, local: false, session: false });`); await wait(600);
    await shot(pg, "access-pin", await rect(pg, ".gate-box", 40, 0));
    await S(`window.__jann.access.status.set({ required: false, ok: true, local: true, session: false });`);
    await fetch(`${BASE}/api/auth/pin`, pinBody(""));

    // chart close-up: single view, expanded, A/B cursors, stats
    await S(`st.setViewMode('single'); st.onTabClick(st.panels[0].idx); const m = st.panels[0]; st.selectConsole(m, m.filters()[0].id);`);
    await wait(2500);
    await S(`for (const p of st.panels) for (const f of p.filters()) if (f.chart.on()) for (const n of ["Raw","press"]) if (f.chart.seriesNames().includes(n) && !f.chart.isHidden(n)) st.toggleChartSeries(f, n);`); await wait(800);
    await S(`const m = st.panels[0]; st.toggleChartPause(m, m.filters()[0]);`); await wait(300);
    const cw = await rect(pg, ".chart-wrap", 0, 0);
    // place cursors A and B on the plot area
    const cvs = await pg.evaluate(() => { const e = [...document.querySelectorAll(".chart-wrap .u-over")].find(x => x.offsetParent); const r = e.getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width, h: r.height }; });
    await pg.mouse.click(cvs.x + cvs.w * 0.30, cvs.y + cvs.h * 0.5); await wait(200);
    await pg.mouse.click(cvs.x + cvs.w * 0.72, cvs.y + cvs.h * 0.5); await wait(400);
    await pg.mouse.move(cvs.x + cvs.w * 0.55, cvs.y + cvs.h * 0.4); await wait(300);
    await shot(pg, "chart", await rect(pg, ".chart-panel", 0, 0));
    // trigger row
    await S(`const f = st.panels[0].filters()[0]; f.chart.trig.open.set(true); f.chart.trig.series.set("Current"); f.chart.trig.level.set(0.07);`); await wait(400);
    await shot(pg, "chart-trigger", (r => ({ ...r, height: 150 }))(await rect(pg, ".chart-panel", 0, 0)));
    await S(`const f = st.panels[0].filters()[0]; f.chart.trig.open.set(false); st.clearChartMarks(f.chart); st.toggleChartPause(st.panels[0], f); st.panels[0].exportOpen.set(true);`); await wait(400);
    await shot(pg, "chart-export", (r => ({ x: r.x + r.width - 520, y: r.y, width: 520, height: 210 }))(await rect(pg, ".chart-panel", 0, 0)));
    await S(`st.panels[0].exportOpen.set(false);`);

    // highlight colors in the console (B1 ALL)
    await S(`const m = st.panels[0]; st.selectConsole(m, null);`); await wait(4000);
    await S(`const m = st.panels[0]; if (!m.autoScroll()) st.toggleAutoScroll(m); m.term.scrollToBottom();`); await wait(300);
    await shot(pg, "highlights", (r => ({ ...r, height: Math.min(r.height, 560) }))(await rect(pg, ".panel", 0, 0)));

    // crash modal
    await demo("crash", "COM5"); await wait(2000);
    await shot(pg, "crash", await rect(pg, ".crash-modal", 0, 0));
    // the core dump the crash left on the flash, read from the flash tools: the same modal
    await S(`st.closeCrash(); const m = st.panels[0]; st.toggleFlash(m); m.flashMode.set('tools'); await window.__jann.flash.readCoreDump(m);`);
    await wait(3500);
    await shot(pg, "crash-coredump", await rect(pg, ".crash-modal", 0, 0));
    await S(`st.closeCrash();`); await wait(2000);
    await S(`st.panels[0].flashMode.set('single'); st.toggleFlash(st.panels[0]);`); await wait(300);
    await S(`st.closeCrash();`);
    await pg.browserContext().close();
  }

  // ── the desktop window: its title bar and the panels only it has ──
  if (want("window")) {
    const { pg, S } = await page(1440, 860, false, "dark", true);
    await S(`st.setViewMode('single'); st.onTabClick(st.panels[0].idx);`); await wait(800);
    const bar = await rect(pg, "header");
    await shot(pg, "title-bar", { x: 0, y: 0, width: 1440, height: bar.y + bar.height });
    await shot(pg, "app-data-notice", await rect(pg, ".data-notice", 10));
    await S(`window.__jann.appData.open();`); await wait(600);
    await shot(pg, "app-data", await drawer(pg));
    await S(`st.setAppDrawer(null);`);
    await pg.click('header .ctrl-btn[title^="MCP"]'); await wait(600);
    await shot(pg, "mcp", await drawer(pg));
    await pg.browserContext().close();
  }

  // ── light theme overview ──
  if (want("light")) {
    const { pg, S } = await page(1440, 860, false, "light");
    await S(`st.setViewMode('grid'); st.selectConsole(st.panels[1], st.panels[1].filters()[0].id);`);
    await wait(4000);
    await shot(pg, "overview-light");
    await pg.browserContext().close();
  }

  // ── phone ──
  if (want("mobile")) {
    const { pg, S } = await page(390, 844, true);
    await S(`st.onTabClick(st.panels[0].idx); st.selectConsole(st.panels[0], null);`); await wait(2500);
    await shotTmp(pg, "mobile-console");
    await S(`st.toggleSideMenu(st.panels[0]);`); await wait(600);
    await shotTmp(pg, "mobile-menu");
    await S(`st.panels[0].sideOpen.set(false); const m = st.panels[0]; st.selectConsole(m, m.filters()[0].id); m.mobileView.set('chart');`); await wait(2500);
    await S(`for (const p of st.panels) for (const f of p.filters()) if (f.chart.on()) for (const n of ["Raw","press"]) if (f.chart.seriesNames().includes(n) && !f.chart.isHidden(n)) st.toggleChartSeries(f, n);`); await wait(800);
    await shotTmp(pg, "mobile-chart");
    await S(`const m = st.panels[0]; m.mobileView.set('console'); st.selectConsole(m, null); st.openDrawer(m, 'alerts');`); await wait(500);
    await shotTmp(pg, "mobile-settings");
    await S(`st.panels[0].setDrawer(null);`);

    // GIF: phone menu → section → back
    if (want("gifs")) {
      const stop = recorder(pg, "mobile-menu", 140);
      await wait(700);
      await pg.tap(".sb-menu"); await wait(1000);
      await S(`const m = st.panels[0]; m.sideOpen.set(false); st.openDrawer(m, 'hl');`); await wait(1400);
      await S(`const m = st.panels[0]; m.setDrawer(null); m.sideOpen.set(true);`); await wait(900);
      await pg.tap(".sb-menu"); await wait(900);
      await stop();
    }
    await pg.browserContext().close();
  }

  // ── GIFs (desktop) ──
  if (want("gifs")) {
    // filter → chart
    {
      const { pg, S } = await page(1200, 720);
      await S(`st.setViewMode('single'); st.onTabClick(st.panels[1].idx); const e = st.panels[1];
        const f = e.filters().find(x => x.pattern === 'temp'); if (f) st.removeFilter(e, f.id); st.selectConsole(e, null);`);
      await wait(2500);
      const stop = recorder(pg, "filter-chart");
      await wait(800);
      const add = await pg.$$(".panel .ftab-add"); for (const a of add) if (await a.evaluate(e => !!e.offsetParent)) { await a.click(); break; } await wait(500);
      const inp = await pg.$$(".ftab-form input[type=text]"); for (const i of inp) if (await i.evaluate(e => !!e.offsetParent)) { await i.click(); break; }
      await pg.keyboard.type("env:", { delay: 110 }); await wait(400);
      await pg.keyboard.press("Enter"); await wait(1400);
      const g = await pg.$$(".panel .ftab.active .ftab-graph");
      for (const x of g) if (await x.evaluate(e => !!e.offsetParent)) { await x.click(); break; } await wait(2600);
      const chips = await pg.$$(".chart-series-chip");
      const vis = []; for (const c of chips) if (await c.evaluate(e => !!e.offsetParent)) vis.push(c);
      if (vis[2]) { await vis[2].click(); await wait(1600); }
      await stop();
      await S(`const e = st.panels[1]; const f = e.filters().find(x => x.pattern === 'env:'); if (f) st.removeFilter(e, f.id);`);
      await pg.browserContext().close();
    }
    // broadcast
    {
      const { pg, S } = await page(1200, 720);
      await S(`st.setViewMode('grid'); st.selectConsole(st.panels[0], null); st.selectConsole(st.panels[1], null); st.panels.forEach(p => p.showEcho.set(true));`);
      await fetch(`${BASE}/__demo/pause?port=COM7&on=1`, { method: "POST" });
      await wait(2000);
      const stop = recorder(pg, "broadcast");
      await wait(700);
      await pg.click('header .ctrl-btn [href="#ic-broadcast"]').catch(() => S(`st.toggleBroadcast()`)); await wait(700);
      await pg.keyboard.type("sys -status", { delay: 110 }); await wait(400);
      await pg.keyboard.press("Enter"); await wait(1800);
      await stop();
      await S(`st.toggleBroadcast()`);
      await fetch(`${BASE}/__demo/pause?port=COM7&on=0`, { method: "POST" });
      await pg.browserContext().close();
    }
    // crash
    {
      const { pg, S } = await page(1200, 720);
      await S(`st.setViewMode('single'); st.onTabClick(st.panels[0].idx); st.selectConsole(st.panels[0], null); st.closeCrash();`);
      await wait(2500);
      const stop = recorder(pg, "crash");
      await wait(1200);
      await demo("crash", "COM5"); await wait(2600);
      await stop();
      await pg.browserContext().close();
    }
  }

  console.log(errs.length ? "PAGE ERRORS:\n" + errs.join("\n") : "no page errors");
  await b.close();
})().catch(e => { console.error("FAILED", e.stack); process.exit(1); });
