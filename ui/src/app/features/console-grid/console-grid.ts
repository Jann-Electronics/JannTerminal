import { ChangeDetectionStrategy, Component, DOCUMENT, DestroyRef, ElementRef, afterNextRender, inject } from '@angular/core';
import { ConsolePanel } from '../console-panel/console-panel';
import { Gutter, LayoutService } from '../../core/layout';
import { StoreService } from '../../core/store';

const MIN_COL_PX = 420;   // a console header needs about this much
const MIN_ROW_PX = 160;

/** The consoles: one at a time or a resizable grid (drag the borders between them). */
@Component({
  selector: 'app-console-grid',
  imports: [ConsolePanel],
  templateUrl: './console-grid.html',
  styleUrl: './console-grid.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'grid', '[style]': 'layout.gridStyle()' },
})
export class ConsoleGrid {
  protected readonly layout = inject(LayoutService);
  protected readonly store = inject(StoreService);
  private readonly document = inject(DOCUMENT);

  constructor() {
    // the grid's top moves when the bars above it change (title bar, tabs, broadcast):
    // its height changes with it, so watching its size is enough
    const el = inject<ElementRef<HTMLElement>>(ElementRef).nativeElement;
    const ro = new ResizeObserver(() => this.layout.consolesTop.set(Math.round(el.getBoundingClientRect().top)));
    afterNextRender(() => ro.observe(el));
    inject(DestroyRef).onDestroy(() => ro.disconnect());
  }

  /** drag a border: the two consoles around it share the space */
  protected startResize(e: PointerEvent, g: Gutter): void {
    e.preventDefault();
    const el = e.currentTarget as HTMLElement;
    const grid = el.parentElement!.getBoundingClientRect();
    const sizes = g.dir === 'col' ? this.layout.sizes().cols : this.layout.sizes().rows;
    const total = sizes.reduce((x, y) => x + y, 0);
    const before = sizes.slice(0, g.i).reduce((x, y) => x + y, 0);
    const pair = sizes[g.i] + sizes[g.i + 1];
    const span = g.dir === 'col' ? grid.width : grid.height;
    const min = total * Math.min(0.45, (g.dir === 'col' ? MIN_COL_PX : MIN_ROW_PX) / span);
    const bodyClass = g.dir === 'col' ? 'resizing-col' : 'resizing-row';
    el.setPointerCapture(e.pointerId);
    el.classList.add('dragging');
    this.document.body.classList.add(bodyClass);
    let fitT = 0;
    const move = (ev: PointerEvent) => {
      const frac = g.dir === 'col' ? (ev.clientX - grid.left) / grid.width : (ev.clientY - grid.top) / grid.height;
      const a = Math.min(pair - min, Math.max(min, frac * total - before));
      this.layout.setGutterPair(g, a, pair - a);
      if (Date.now() - fitT > 120) { fitT = Date.now(); this.layout.refitAll(); }
    };
    const up = () => {
      el.classList.remove('dragging');
      this.document.body.classList.remove(bodyClass);
      el.removeEventListener('pointermove', move);
      el.removeEventListener('pointerup', up);
      el.removeEventListener('pointercancel', up);
      this.layout.saveSizes();
      this.layout.refitAll();
    };
    el.addEventListener('pointermove', move);
    el.addEventListener('pointerup', up);
    el.addEventListener('pointercancel', up);
  }
}
