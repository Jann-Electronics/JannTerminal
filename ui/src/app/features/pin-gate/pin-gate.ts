import { ChangeDetectionStrategy, Component, ElementRef, afterNextRender, inject, signal, viewChild } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AccessService } from '../../core/access';

/** The PIN screen: shown instead of the app when the server asks this device for the PIN. */
@Component({
  selector: 'app-pin-gate',
  imports: [FormsModule],
  template: `
    <div class="gate">
      <form class="gate-box" (submit)="$event.preventDefault(); submit()">
        <div class="gate-logo">JANN <span>▸</span> TERMINAL</div>
        <svg class="icon gate-icon"><use href="#ic-lock" /></svg>
        <div class="gate-title">This app is protected with a PIN</div>
        <input #pinInput type="password" class="gate-input" name="pin" autocomplete="current-password"
          [ngModel]="pin()" (ngModelChange)="pin.set($event)" placeholder="PIN" [disabled]="access.busy()" />
        @if (access.loginError(); as err) { <div class="gate-err">{{ err }}</div> }
        <button type="submit" class="ctrl-btn active gate-go" [disabled]="!pin().trim() || access.busy()">OPEN</button>
        <div class="gate-hint">Ask the person who runs the app. Each device asks once.</div>
      </form>
    </div>
  `,
  styleUrl: './pin-gate.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class PinGate {
  protected readonly access = inject(AccessService);
  protected readonly pin = signal('');
  private readonly input = viewChild<ElementRef<HTMLInputElement>>('pinInput');

  constructor() {
    afterNextRender(() => this.input()?.nativeElement.focus());
  }

  protected submit(): void {
    const pin = this.pin().trim();
    if (pin) void this.access.login(pin);
  }
}
