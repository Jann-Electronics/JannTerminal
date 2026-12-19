import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { ConnectionService } from '../../core/connection';
import { StoreService } from '../../core/store';
import { UiService } from '../../core/ui';

/** Port picker: the serial ports (rescanned while open); a click connects. */
@Component({
  selector: 'app-port-modal',
  templateUrl: './port-modal.html',
  styleUrl: './port-modal.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PortModal {
  protected readonly ui = inject(UiService);
  protected readonly conn = inject(ConnectionService);
  protected readonly store = inject(StoreService);

  protected onBackdrop(e: MouseEvent): void {
    if (e.target === e.currentTarget) this.conn.closePortSelect();
  }
}
