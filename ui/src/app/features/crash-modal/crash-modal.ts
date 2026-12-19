import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { CrashService } from '../../core/crash';
import { UiService } from '../../core/ui';

/** A crash report: reason, decoded stack and the raw output; ‹ › browse the console's reports. */
@Component({
  selector: 'app-crash-modal',
  templateUrl: './crash-modal.html',
  styleUrl: './crash-modal.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class CrashModal {
  protected readonly ui = inject(UiService);
  protected readonly crash = inject(CrashService);

  protected onBackdrop(e: MouseEvent): void {
    if (e.target === e.currentTarget) this.ui.closeCrash();
  }
}
