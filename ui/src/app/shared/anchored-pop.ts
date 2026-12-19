import { Directive, ElementRef, afterNextRender, inject, signal } from '@angular/core';

const MARGIN = 8;

/**
 * A console popover (VIEW, EXPORT, SERIES) placed against the window, under
 * the button right before it (flipped up when there is no room): never
 * clipped by the console it belongs to.
 */
@Directive({
  selector: '[appAnchoredPop]',
  host: {
    '[style.top.px]': 'top()',
    '[style.left.px]': 'left()',
    '[style.right]': '"auto"',
    '[style.visibility]': 'placed() ? "visible" : "hidden"',
  },
})
export class AnchoredPop {
  private el = inject<ElementRef<HTMLElement>>(ElementRef);

  protected readonly top = signal<number | null>(null);
  protected readonly left = signal<number | null>(null);
  protected readonly placed = signal(false);

  constructor() {
    afterNextRender(() => this.place());
  }

  private place(): void {
    const pop = this.el.nativeElement;
    const anchor = pop.previousElementSibling as HTMLElement | null;
    if (!anchor) return;
    const btn = anchor.getBoundingClientRect();
    const w = pop.offsetWidth, h = pop.offsetHeight;
    let top = btn.bottom + 4;
    if (top + h > window.innerHeight - MARGIN) top = Math.max(MARGIN, btn.top - h - 4);   // flip up
    this.top.set(top);
    this.left.set(Math.min(Math.max(MARGIN, btn.left), window.innerWidth - w - MARGIN));
    this.placed.set(true);
  }
}
