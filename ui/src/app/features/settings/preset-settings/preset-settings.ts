import { ChangeDetectionStrategy, Component, ElementRef, inject, input, viewChild } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { Panel } from '../../../core/panel.model';
import { PresetsService } from '../../../core/presets';

/** Presets: save this console's setup, apply / export / delete saved ones, import a file. */
@Component({
  selector: 'app-preset-settings',
  imports: [FormsModule],
  templateUrl: './preset-settings.html',
  styleUrl: '../settings-section.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PresetSettings {
  readonly panel = input.required<Panel>();

  protected readonly presets = inject(PresetsService);
  private readonly fileInput = viewChild.required<ElementRef<HTMLInputElement>>('fileInput');

  protected pickFile(): void {
    const el = this.fileInput().nativeElement;
    el.value = '';
    el.click();
  }

  protected onFile(e: Event): void {
    const file = (e.target as HTMLInputElement).files?.[0];
    if (file) this.presets.importFile(file);
  }
}
