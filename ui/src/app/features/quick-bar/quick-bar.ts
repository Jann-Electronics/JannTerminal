import { ChangeDetectionStrategy, Component, inject, input } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Panel } from '../../core/panel.model';
import { QuickService } from '../../core/quick';
import { Autofocus } from '../../shared/autofocus';

/** Quick commands: one click sends; the pencil enters edit mode; + adds one. */
@Component({
  selector: 'app-quick-bar',
  imports: [FormsModule, Autofocus],
  templateUrl: './quick-bar.html',
  styleUrl: './quick-bar.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class QuickBar {
  readonly panel = input.required<Panel>();

  protected readonly quick = inject(QuickService);
}
