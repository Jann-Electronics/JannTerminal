import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { PresetsService } from '../../core/presets';

/** The "+" chooser: an empty console or one set up from a preset. */
@Component({
  selector: 'app-add-menu',
  templateUrl: './add-menu.html',
  styleUrl: './add-menu.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AddMenu {
  protected readonly presets = inject(PresetsService);
}
