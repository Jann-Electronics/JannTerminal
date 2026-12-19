import { Injectable, inject } from '@angular/core';
import { ConnectionService } from './connection';
import { Panel, QuickCmd, QuickForm } from './panel.model';
import { SetupSyncService } from './setup-sync';
import { StoreService } from './store';
import { plural } from './util';

/** Quick commands: one-click buttons per console (click sends; edit mode / hold / right click edits). */
@Injectable({ providedIn: 'root' })
export class QuickService {
  private store = inject(StoreService);
  private conn = inject(ConnectionService);
  private sync = inject(SetupSyncService);
  private uid = 0;
  private holdT: ReturnType<typeof setTimeout> | undefined;
  private held = false;

  constructor() {
    this.store.onCreate(p => this.load(p));
    this.sync.register({
      key: 'quick', label: 'Quick commands', order: 30,
      count: p => plural(p.quickCmds().length, 'command'),
      countData: d => plural((d.cmds || []).length, 'command'),
      get: p => this.toData(p),
      set: (p, d) => {
        p.quickCmds.set(this.fromData(d.cmds));
        p.quickOpen.set(!!d.open || p.quickCmds().length > 0);
        p.quickForm.set(null);
        this.persist(p);
      },
    });
  }

  private key(p: Panel): string { return `quickCmds.${p.idx}`; }

  private toData(p: Panel) {
    return { open: p.quickOpen(), cmds: p.quickCmds().map(({ label, cmd }) => ({ label, cmd })) };
  }

  private fromData(cmds: any): QuickCmd[] {
    return (Array.isArray(cmds) ? cmds : []).map((q: any) => ({ id: ++this.uid, label: q.label || '', cmd: q.cmd || '' }));
  }

  persist(p: Panel): void {
    try { localStorage.setItem(this.key(p), JSON.stringify(this.toData(p))); } catch { /* storage off */ }
    this.sync.push(p, 'quick');
  }

  private load(p: Panel): void {
    try {
      const d = JSON.parse(localStorage.getItem(this.key(p)) || 'null');
      if (!d) return;
      p.quickCmds.set(this.fromData(d.cmds));
      p.quickOpen.set(!!d.open);
    } catch { /* corrupt json */ }
  }

  toggleBar(p: Panel): void {
    p.quickOpen.update(v => !v);
    if (!p.quickOpen()) p.quickForm.set(null);
    this.persist(p);
  }

  /** "+": a new command, prefilled with what is typed in the input */
  newCmd(p: Panel): void {
    p.quickForm.set(new QuickForm(undefined, '', p.cmd().trim()));
  }

  edit(p: Panel, q: QuickCmd): void {
    p.quickForm.set(new QuickForm(q.id, q.label, q.cmd));
  }

  save(p: Panel): void {
    const f = p.quickForm();
    if (!f || !f.cmd().trim()) return;
    const label = f.label().trim(), cmd = f.cmd().trim();
    if (f.id) p.quickCmds.update(list => list.map(q => (q.id === f.id ? { ...q, label, cmd } : q)));
    else p.quickCmds.update(list => [...list, { id: ++this.uid, label, cmd }]);
    p.quickForm.set(null);
    this.persist(p);
  }

  remove(p: Panel, q: QuickCmd): void {
    p.quickCmds.update(list => list.filter(x => x.id !== q.id));
    if (p.quickForm()?.id === q.id) p.quickForm.set(null);
    if (!p.quickCmds().length) p.quickEdit.set(false);
    this.persist(p);
  }

  toggleEdit(p: Panel): void {
    p.quickEdit.update(v => !v);
    if (!p.quickEdit()) p.quickForm.set(null);
  }

  /** normal: click sends; edit mode: edits */
  click(p: Panel, q: QuickCmd): void {
    if (this.held) { this.held = false; return; }   // the hold already opened the editor
    if (p.quickEdit()) this.edit(p, q);
    else this.conn.sendOne(p, q.cmd);
  }

  /** touch: press and hold edits (mouse uses right click) */
  press(p: Panel, q: QuickCmd, e: PointerEvent): void {
    if (e.pointerType === 'mouse') return;
    this.held = false;
    clearTimeout(this.holdT);
    this.holdT = setTimeout(() => {
      this.held = true;
      p.quickEdit.set(true);
      this.edit(p, q);
      navigator.vibrate?.(15);
    }, 500);
  }

  release(): void { clearTimeout(this.holdT); }
}
