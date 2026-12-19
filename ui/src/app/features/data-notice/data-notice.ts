import { ChangeDetectionStrategy, Component, computed, inject } from '@angular/core';
import { AppDataService } from '../../core/app-data';
import { StoreService } from '../../core/store';
import { UiService } from '../../core/ui';

/** First run of the desktop app: where it keeps its data. Informs once, blocks nothing. */
@Component({
  selector: 'app-data-notice',
  template: `
    @if (shown()) {
      <div class="data-notice" role="status">
        <svg class="icon dn-icon"><use href="#ic-folder" /></svg>
        <div class="dn-text">
          <div class="dn-title">Your settings stay on this PC</div>
          <div class="dn-msg">JANN Terminal has no installer. It keeps its settings in your user's app data folder; see or delete them anytime in App data.</div>
          <div class="dn-btns">
            <button class="ctrl-btn active" (click)="data.open()">SHOW APP DATA</button>
            <button class="ctrl-btn" (click)="data.dismissNotice()">GOT IT</button>
          </div>
        </div>
      </div>
    }
  `,
  styleUrl: './data-notice.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class DataNotice {
  protected readonly data = inject(AppDataService);
  private readonly ui = inject(UiService);
  private readonly store = inject(StoreService);

  /** small windows: out of the way while the side column is open (it comes back when it closes) */
  protected readonly shown = computed(() => this.data.notice()
    && !(this.ui.isMobile() && (this.ui.appDrawer() || this.store.panels().some(p => p.sideOpen() || p.drawer()))));
}
