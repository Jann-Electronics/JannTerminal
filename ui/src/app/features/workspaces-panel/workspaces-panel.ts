import { ChangeDetectionStrategy, Component, ElementRef, inject, viewChild } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { StoreService } from '../../core/store';
import { UiService } from '../../core/ui';
import { WorkspacesService } from '../../core/workspaces';

/** Workspaces: an app-level panel (it covers every console). */
@Component({
  selector: 'app-workspaces-panel',
  imports: [FormsModule],
  templateUrl: './workspaces-panel.html',
  styleUrl: './workspaces-panel.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class WorkspacesPanel {
  protected readonly ui = inject(UiService);
  protected readonly ws = inject(WorkspacesService);
  protected readonly store = inject(StoreService);
  private readonly fileInput = viewChild<ElementRef<HTMLInputElement>>('fileInput');

  protected pickFile(): void {
    const el = this.fileInput()?.nativeElement;
    if (el) { el.value = ''; el.click(); }
  }

  protected onFile(e: Event): void {
    const file = (e.target as HTMLInputElement).files?.[0];
    if (file) this.ws.readFile(file);
  }

  protected close(): void {
    this.ui.appDrawer.set(null);
  }
}
