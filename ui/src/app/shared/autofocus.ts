import { Directive, ElementRef, Injector, afterNextRender, booleanAttribute, effect, inject, input } from '@angular/core';

/**
 * Focus the element when it appears (inline editors, forms that just opened).
 * Bind a value to focus it again whenever the value changes:
 * `[appAutofocus]="search.focusReq()"`.
 */
@Directive({ selector: '[appAutofocus]' })
export class Autofocus {
  private el = inject<ElementRef<HTMLInputElement>>(ElementRef);
  private injector = inject(Injector);

  readonly appAutofocus = input<unknown>();
  /** also select the text */
  readonly autofocusSelect = input(false, { transform: booleanAttribute });

  constructor() {
    effect(() => {
      this.appAutofocus();
      afterNextRender(() => {
        const el = this.el.nativeElement;
        el.focus();
        if (this.autofocusSelect()) el.select?.();
      }, { injector: this.injector });
    });
  }
}
