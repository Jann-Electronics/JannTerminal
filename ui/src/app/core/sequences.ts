import { Injectable, inject } from '@angular/core';
import { enc, post } from './api';
import { ConfirmService } from './confirm';
import { Panel, SeqDef, SeqStep, SeqStepKind } from './panel.model';
import { SetupSyncService } from './setup-sync';
import { UiService } from './ui';
import { plural } from './util';

/** the server's limits (sequence.rs) */
const MAX_STEPS = 50;
const MAX_MS = 3_600_000;

/** a new step of each kind */
const NEW_STEP: Record<SeqStepKind, SeqStep> = {
  send: { kind: 'send', cmd: '' },
  wait: { kind: 'wait', ms: 1000 },
  until: { kind: 'until', pattern: '', regex: false, case: false, timeout: 5000 },
};

/** "1 s", "500 ms" */
export function msLabel(ms: number): string {
  return ms % 1000 === 0 ? `${ms / 1000} s` : `${ms} ms`;
}

/** one step in a few words */
export function stepLabel(s: SeqStep): string {
  if (s.kind === 'send') return `send ${s.cmd || '(empty line)'}`;
  if (s.kind === 'wait') return `wait ${msLabel(s.ms || 0)}`;
  return `wait for "${s.pattern}" (${msLabel(s.timeout || 0)})`;
}

/** only the fields of its kind (what is saved and shared) */
function cleanStep(s: any): SeqStep {
  const kind: SeqStepKind = s?.kind === 'wait' || s?.kind === 'until' ? s.kind : 'send';
  if (kind === 'send') return { kind, cmd: String(s.cmd ?? '') };
  if (kind === 'wait') return { kind, ms: Math.round(Number(s.ms) || 0) };
  return { kind, pattern: String(s.pattern ?? ''), regex: !!s.regex, case: !!s.case, timeout: Math.round(Number(s.timeout) || 0) };
}

function cleanDef(d: any): SeqDef {
  return {
    name: String(d?.name ?? '').trim(),
    repeat: Math.max(0, Math.round(Number(d?.repeat ?? 1) || 0)),
    stopOnFail: d?.stopOnFail !== false,
    steps: (Array.isArray(d?.steps) ? d.steps : []).map(cleanStep),
  };
}

/**
 * Command sequences: steps (send, wait, wait for a line) repeated N times or
 * until stopped. They are part of the console's shared setup (so presets and
 * workspaces carry them); the server runs them, so a run goes on with every
 * page closed and every viewer sees its progress (Panel.seqRun, from the state).
 */
@Injectable({ providedIn: 'root' })
export class SequencesService {
  private sync = inject(SetupSyncService);
  private ui = inject(UiService);
  private confirm = inject(ConfirmService);

  constructor() {
    this.sync.register({
      key: 'seq', label: 'Command sequences', order: 35,
      count: p => plural(p.sequences().length, 'sequence'),
      countData: d => plural((d.list || []).length, 'sequence'),
      get: p => ({ list: p.sequences() }),
      set: (p, d) => {
        p.sequences.set((Array.isArray(d.list) ? d.list : []).map(cleanDef));
        p.seqEdit.set(null);
      },
    });
  }

  private persist(p: Panel): void {
    this.sync.push(p, 'seq');
  }

  // ── the editor (a copy; nothing changes until SAVE) ──

  newSeq(p: Panel): void {
    const names = new Set(p.sequences().map(q => q.name));
    let n = names.size + 1;
    while (names.has(`Sequence ${n}`)) n++;
    p.seqEdit.set({ index: -1, def: { name: `Sequence ${n}`, repeat: 1, stopOnFail: true, steps: [{ ...NEW_STEP.send }, { ...NEW_STEP.until }] } });
  }

  edit(p: Panel, i: number): void {
    const q = p.sequences()[i];
    if (q) p.seqEdit.set({ index: i, def: cleanDef(q) });
  }

  cancel(p: Panel): void {
    p.seqEdit.set(null);
  }

  patch(p: Panel, change: Partial<SeqDef>): void {
    p.seqEdit.update(e => (e ? { ...e, def: { ...e.def, ...change } } : e));
  }

  private setSteps(p: Panel, fn: (steps: SeqStep[]) => SeqStep[]): void {
    p.seqEdit.update(e => (e ? { ...e, def: { ...e.def, steps: fn(e.def.steps) } } : e));
  }

  /** a field of one step; a new kind starts from that kind's defaults (keeping the text) */
  patchStep(p: Panel, i: number, change: Partial<SeqStep>): void {
    this.setSteps(p, steps => steps.map((s, k) => {
      if (k !== i) return s;
      if (change.kind && change.kind !== s.kind) {
        const text = s.kind === 'send' ? s.cmd : s.kind === 'until' ? s.pattern : '';
        const next: SeqStep = { ...NEW_STEP[change.kind] };
        if (next.kind === 'send') next.cmd = text || '';
        if (next.kind === 'until') next.pattern = text || '';
        return next;
      }
      return { ...s, ...change };
    }));
  }

  addStep(p: Panel, kind: SeqStepKind): void {
    this.setSteps(p, steps => (steps.length >= MAX_STEPS ? steps : [...steps, { ...NEW_STEP[kind] }]));
  }

  moveStep(p: Panel, i: number, d: number): void {
    this.setSteps(p, steps => {
      const j = i + d;
      if (j < 0 || j >= steps.length) return steps;
      const out = [...steps];
      [out[i], out[j]] = [out[j], out[i]];
      return out;
    });
  }

  removeStep(p: Panel, i: number): void {
    this.setSteps(p, steps => steps.filter((_, k) => k !== i));
  }

  /** what keeps the draft from being saved ('' = fine) */
  error(p: Panel): string {
    const e = p.seqEdit();
    if (!e) return '';
    const d = e.def;
    const name = d.name.trim();
    if (!name) return 'Give it a name.';
    if (p.sequences().some((q, i) => i !== e.index && q.name === name)) return 'Another sequence has that name.';
    if (!d.steps.length) return 'Add at least one step.';
    if (!Number.isFinite(d.repeat) || d.repeat < 0) return 'Repeat: 0 (until stopped) or more.';
    for (const [i, s] of d.steps.entries()) {
      const n = `Step ${i + 1}`;
      if (s.kind === 'wait' && !((s.ms || 0) >= 1 && (s.ms || 0) <= MAX_MS)) return `${n}: wait 1 ms to 1 h.`;
      if (s.kind === 'until') {
        if (!s.pattern) return `${n}: the text to wait for is empty.`;
        if (!((s.timeout || 0) >= 1 && (s.timeout || 0) <= MAX_MS)) return `${n}: a timeout of 1 ms to 1 h.`;
        if (s.regex) {
          try { new RegExp(s.pattern); } catch { return `${n}: not a valid regular expression.`; }
        }
      }
    }
    return '';
  }

  save(p: Panel): void {
    const e = p.seqEdit();
    if (!e || this.error(p)) return;
    const def = cleanDef(e.def);
    p.sequences.update(list => (e.index < 0 ? [...list, def] : list.map((q, i) => (i === e.index ? def : q))));
    p.seqEdit.set(null);
    this.persist(p);
  }

  async remove(p: Panel, i: number): Promise<void> {
    const q = p.sequences()[i];
    if (!q) return;
    const ok = await this.confirm.ask({ title: 'Delete the sequence', message: `"${q.name}" is deleted for every viewer.`, ok: 'DELETE', danger: true });
    if (!ok) return;
    p.sequences.update(list => list.filter((_, k) => k !== i));
    this.persist(p);
  }

  // ── running (on the server) ──

  async run(p: Panel, name: string): Promise<void> {
    const d = await post(`/api/slots/${p.idx}/seq/run?name=${enc(name)}`);
    if (!d.ok) this.ui.showToast(`Sequence not started: ${d.msg}`);
  }

  async stop(p: Panel): Promise<void> {
    const d = await post(`/api/slots/${p.idx}/seq/stop`);
    if (!d.ok) this.ui.showToast(d.msg);
  }

  summary(q: SeqDef): string {
    return q.steps.map(stepLabel).join(' → ');
  }
}
