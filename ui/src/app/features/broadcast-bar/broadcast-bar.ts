import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { BroadcastService } from '../../core/broadcast';
import { StoreService } from '../../core/store';
import { Autofocus } from '../../shared/autofocus';

/** One input for several consoles: pick the targets, type once. */
@Component({
  selector: 'app-broadcast-bar',
  imports: [FormsModule, Autofocus],
  templateUrl: './broadcast-bar.html',
  styleUrl: './broadcast-bar.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'bc-panel', '(keydown.escape)': 'bc.toggle()' },
})
export class BroadcastBar {
  protected readonly bc = inject(BroadcastService);
  protected readonly store = inject(StoreService);
}
