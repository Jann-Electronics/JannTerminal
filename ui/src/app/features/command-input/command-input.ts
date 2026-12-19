import { ChangeDetectionStrategy, Component, inject, input } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ConnectionService } from '../../core/connection';
import { Panel } from '../../core/panel.model';
import { QuickService } from '../../core/quick';

/** The command input of a console: Enter sends, ↑ / ↓ browse the history. */
@Component({
  selector: 'app-command-input',
  imports: [FormsModule],
  templateUrl: './command-input.html',
  styleUrl: './command-input.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'input-bar' },
})
export class CommandInput {
  readonly panel = input.required<Panel>();

  protected readonly conn = inject(ConnectionService);
  protected readonly quick = inject(QuickService);
}
