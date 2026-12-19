import { ChangeDetectionStrategy, Component, ElementRef, inject, input, viewChild } from '@angular/core';
import { CrashService } from '../../../core/crash';
import { Panel } from '../../../core/panel.model';

/** The firmware .elf used to decode this console's crashes. */
@Component({
  selector: 'app-elf-settings',
  templateUrl: './elf-settings.html',
  styleUrl: '../settings-section.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class ElfSettings {
  readonly panel = input.required<Panel>();

  protected readonly crash = inject(CrashService);
  private readonly fileInput = viewChild.required<ElementRef<HTMLInputElement>>('fileInput');

  /** desktop app: native dialog (the .elf is used from where it is); browser: upload a copy */
  protected async pick(): Promise<void> {
    if (!(await this.crash.pickNative(this.panel()))) this.fileInput().nativeElement.click();
  }

  protected async onFile(e: Event): Promise<void> {
    const input = e.target as HTMLInputElement;
    const file = input.files?.[0];
    input.value = '';
    if (file) await this.crash.send(this.panel(), file);
  }

  protected dragOver(e: DragEvent): void {
    e.preventDefault();
    this.panel().elfDrag.set(true);
  }

  protected drop(e: DragEvent): void {
    e.preventDefault();
    e.stopPropagation();
    this.crash.drop(e, this.panel());
  }
}
