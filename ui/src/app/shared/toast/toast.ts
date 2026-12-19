import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { UiService } from '../../core/ui';

/** Short notices at the bottom of the window. */
@Component({
  selector: 'app-toast',
  template: `
    @if (ui.toast().visible) {
      <div class="toast" role="status">{{ ui.toast().msg }}</div>
    }
  `,
  styleUrl: './toast.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class Toast {
  protected readonly ui = inject(UiService);
}
