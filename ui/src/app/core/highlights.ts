import { Injectable, inject } from '@angular/core';
import { Highlight, HighlightForm, Panel } from './panel.model';
import { SetupSyncService } from './setup-sync';
import { StoreService } from './store';
import { TerminalService } from './terminal';
import { plural } from './util';

export interface PreviewStyle { color: string; background: string; }

/** Highlight rules: color lines or matches in every tab (no tab is created). */
@Injectable({ providedIn: 'root' })
export class HighlightsService {
  private store = inject(StoreService);
  private terminal = inject(TerminalService);
  private sync = inject(SetupSyncService);
  private uid = 0;

  constructor() {
    this.store.onCreate(p => this.load(p));
    this.sync.register({
      key: 'highlights', label: 'Highlight rules (colors)', order: 20,
      count: p => plural(p.highlights().length, 'rule'),
      countData: d => plural(d.length, 'rule'),
      get: p => this.toData(p),
      set: (p, d) => {
        p.highlights.set(this.fromData(d));
        p.hlForm.set(null);
        this.save(p);
      },
    });
  }

  private key(p: Panel): string { return `highlights.${p.idx}`; }

  private toData(p: Panel): Omit<Highlight, 'id'>[] {
    return p.highlights().map(({ id, ...h }) => ({ ...h }));
  }

  private fromData(d: any[]): Highlight[] {
    return d.map(h => ({ ...h, id: ++this.uid }));
  }

  save(p: Panel): void {
    try { localStorage.setItem(this.key(p), JSON.stringify(this.toData(p))); } catch { /* storage off */ }
    this.sync.push(p, 'highlights');
  }

  private load(p: Panel): void {
    try {
      const d = JSON.parse(localStorage.getItem(this.key(p)) || 'null');
      if (Array.isArray(d)) p.highlights.set(this.fromData(d));
    } catch { /* corrupt json */ }
  }

  /** the rules changed: keep, share and repaint */
  private changed(p: Panel): void {
    this.save(p);
    this.terminal.renderActiveConsole(p);
  }

  newRule(p: Panel): void { p.hlForm.set(new HighlightForm()); }

  edit(p: Panel, h: Highlight): void {
    const f = new HighlightForm(h.id);
    f.pattern.set(h.pattern);
    f.regex.set(!!h.regex);
    f.caseSensitive.set(!!h.caseSensitive);
    f.wholeWord.set(!!h.wholeWord);
    f.useFg.set(!!h.fg);
    f.fg.set(h.fg || '#ffb020');
    f.useBg.set(!!h.bg);
    f.bg.set(h.bg || '#3a2a00');
    f.scope.set(h.scope || 'line');
    p.hlForm.set(f);
  }

  saveForm(p: Panel): void {
    const f = p.hlForm();
    if (!f || !f.pattern().trim()) return;
    const rule = {
      pattern: f.pattern().trim(), regex: f.regex(), caseSensitive: f.caseSensitive(), wholeWord: f.wholeWord() && !f.regex(),
      fg: f.useFg() ? f.fg() : null, bg: f.useBg() ? f.bg() : null, scope: f.scope(),
    };
    if (f.id) p.highlights.update(list => list.map(h => (h.id === f.id ? { ...h, ...rule } : h)));
    else p.highlights.update(list => [...list, { id: ++this.uid, ...rule, on: true }]);
    p.hlForm.set(null);
    this.changed(p);
  }

  toggle(p: Panel, h: Highlight): void {
    p.highlights.update(list => list.map(x => (x.id === h.id ? { ...x, on: !x.on } : x)));
    this.changed(p);
  }

  remove(p: Panel, h: Highlight): void {
    p.highlights.update(list => list.filter(x => x.id !== h.id));
    if (p.hlForm()?.id === h.id) p.hlForm.set(null);
    this.changed(p);
  }

  /** preview of a saved rule */
  ruleStyle(h: Highlight): PreviewStyle {
    return { color: h.fg || 'var(--text)', background: h.bg || 'transparent' };
  }

  /** preview of the rule being edited */
  formStyle(f: HighlightForm): PreviewStyle {
    return { color: (f.useFg() && f.fg()) || 'var(--text)', background: (f.useBg() && f.bg()) || 'transparent' };
  }
}
