import { ChangeDetectionStrategy, Component, inject, input } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { HighlightsService } from '../../../core/highlights';
import { Panel } from '../../../core/panel.model';
import { Autofocus } from '../../../shared/autofocus';

/** Highlight rules: the list and the form to add / edit one. */
@Component({
  selector: 'app-color-settings',
  imports: [FormsModule, Autofocus],
  templateUrl: './color-settings.html',
  styleUrl: '../settings-section.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ColorSettings {
  readonly panel = input.required<Panel>();

  protected readonly highlights = inject(HighlightsService);
}
