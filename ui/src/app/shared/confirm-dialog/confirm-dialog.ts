import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { ConfirmService } from '../../core/confirm';
import { Autofocus } from '../autofocus';

/** The question of ConfirmService: Enter / ACCEPT confirms, Esc / CANCEL / outside click cancels. */
@Component({
  selector: 'app-confirm-dialog',
  imports: [Autofocus],
  templateUrl: './confirm-dialog.html',
  styleUrl: './confirm-dialog.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ConfirmDialog {
  protected readonly confirm = inject(ConfirmService);

  protected onBackdrop(e: MouseEvent): void {
    if (e.target === e.currentTarget) this.confirm.answer(false);
  }
}
