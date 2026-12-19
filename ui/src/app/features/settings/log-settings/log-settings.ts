import { ChangeDetectionStrategy, Component, inject, input } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ConnectionService } from '../../../core/connection';
import { Panel } from '../../../core/panel.model';
import { BUFFER_CHOICES, StoreService } from '../../../core/store';
import { SessionLogService } from '../../../core/session-log';

/** Session log: save everything this console shows to a file, with or without colors; open a saved one; how many lines are kept. */
@Component({
  selector: 'app-log-settings',
  imports: [FormsModule],
  templateUrl: './log-settings.html',
  styleUrl: '../settings-section.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class LogSettings {
  readonly panel = input.required<Panel>();

  protected readonly log = inject(SessionLogService);
  protected readonly conn = inject(ConnectionService);
  protected readonly store = inject(StoreService);
  protected readonly choices = BUFFER_CHOICES;

  protected label(n: number): string {
    return n >= 1000 ? `${n / 1000}K` : String(n);
  }
}
