import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AccessService } from '../../core/access';
import { fmtAge } from '../../core/bench';
import { humanStamp, nowTs } from '../../core/util';

const KINDS: Record<string, string> = { phone: 'PHONE', browser: 'BROWSER', cli: 'MCP / CLI', api: 'API' };

/** Access: the PIN, this device, the devices connected now and the ones signed in. */
@Component({
  selector: 'app-access-panel',
  imports: [FormsModule],
  templateUrl: './access-panel.html',
  styleUrl: './access-panel.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AccessPanel {
  protected readonly access = inject(AccessService);
  protected readonly kinds = KINDS;
  protected readonly age = fmtAge;

  /** server times are epoch ms; shown in this device's clock (the list is read every 2 s) */
  protected time(t: number): string {
    return nowTs(t).slice(0, 5);
  }

  protected date(t: number): string {
    return humanStamp(new Date(t)).slice(0, 16);
  }

  protected connected(session: number): boolean {
    return !!this.access.data()?.devices.some(d => d.session === session);
  }
}
