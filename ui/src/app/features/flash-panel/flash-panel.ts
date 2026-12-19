import { ChangeDetectionStrategy, Component, ElementRef, afterRenderEffect, computed, inject, input, viewChild } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ChipsService } from '../../core/chips';
import { FlashService, OP_BUSY, OP_RESULT } from '../../core/flash';
import { Panel } from '../../core/panel.model';
import { StoreService } from '../../core/store';
import { fmtAddr, fmtBytes } from '../../core/util';

/** Flash firmware over the console: one .bin or a full image, with esptool's live output, also on other consoles
 *  at once (ALSO FLASH). TOOLS reads the partition table, backs up the flash or one partition, and erases them. */
@Component({
  selector: 'app-flash-panel',
  imports: [FormsModule],
  templateUrl: './flash-panel.html',
  styleUrl: './flash-panel.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'flash-overlay' },
})
export class FlashPanel {
  readonly panel = input.required<Panel>();

  protected readonly flash = inject(FlashService);
  protected readonly chips = inject(ChipsService);
  protected readonly opResult = OP_RESULT;
  protected readonly opBusy = OP_BUSY;
  protected readonly fmtAddr = fmtAddr;
  protected readonly fmtBytes = fmtBytes;
  private readonly log = viewChild<ElementRef<HTMLElement>>('log');
  private readonly store = inject(StoreService);
  /** the console whose FLASH NOW is flashing this one (batch) */
  protected readonly batchSource = computed(() => {
    const from = this.panel().batchFrom();
    return from == null ? null : this.store.panelById(from);
  });

  constructor() {
    // follow esptool's output
    afterRenderEffect(() => {
      this.panel().flashLog();
      const el = this.log()?.nativeElement;
      if (el) el.scrollTop = el.scrollHeight;
    });
  }

  /** a drop zone was clicked: the browser's picker (remembers the file) or the plain file input */
  protected pick(key: string, input: HTMLInputElement): void {
    if (this.flash.fsAccess) this.flash.pickWithHandle(this.panel(), key);
    else input.click();
  }

  protected dragTo(e: DragEvent, key: string | null): void {
    e.preventDefault();
    const p = this.panel();
    if (key) p.dragKey.set(key); else p.dragOver.set(true);
  }

  protected dragLeave(key: string | null): void {
    const p = this.panel();
    if (!key) p.dragOver.set(false);
    else if (p.dragKey() === key) p.dragKey.set(null);
  }

  protected drop(e: DragEvent, key: string): void {
    e.preventDefault();
    this.flash.onDrop(e, this.panel(), key);
  }
}
