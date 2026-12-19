import { ChangeDetectionStrategy, Component, computed, inject, input, signal } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { ChipsService } from '../../../core/chips';
import { Panel, SerialCfg } from '../../../core/panel.model';
import { BAUDS, SerialService, lineEffect } from '../../../core/serial';

const LINE_ENDINGS = [
  { value: '\r\n', label: 'CR+LF' }, { value: '\n', label: 'LF' }, { value: '\r', label: 'CR' }, { value: '', label: 'NONE' },
];

/** Chip, line ending, baud / frame / flow, connection profile, RESET / BOOT and DTR / RTS. */
@Component({
  selector: 'app-serial-settings',
  imports: [FormsModule],
  templateUrl: './serial-settings.html',
  styleUrl: '../settings-section.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SerialSettings {
  readonly panel = input.required<Panel>();

  protected readonly serial = inject(SerialService);
  protected readonly chips = inject(ChipsService);
  protected readonly bauds = BAUDS;
  protected readonly dataBits = [8, 7, 6, 5];
  protected readonly lineEnds = LINE_ENDINGS;
  protected readonly linkTip = 'How the board is plugged in. It sets DTR / RTS on connecting and on every '
    + 'reconnection, and what RESET and BOOT do. Auto: proposed from the USB identity.';

  /** the DTR / RTS buttons, shown on demand (this view only) */
  protected readonly manual = signal(false);

  /** the profile in use: the open port's, else the one chosen */
  private readonly linkId = computed(() => {
    const p = this.panel();
    return p.link()?.id ?? p.linkChoice();
  });

  /** a USB CDC in the firmware: no RESET, BOOT by the 1200 baud touch */
  protected readonly cdc = computed(() => ['tinyusb', 'native-cdc'].includes(this.linkId()));

  protected readonly effect = computed(() => {
    const l = this.panel().lines();
    return l ? lineEffect(this.linkId(), l.dtr, l.rts) : '';
  });

  protected readonly resetTip = computed(() => {
    const id = this.linkId();
    if (this.cdc()) return 'Not available: a USB port in the firmware has no reset line (send its own restart command)';
    if (id === 'bridge') return 'Not available: the adapter has no reset circuit';
    if (id === 'usb-jtag') return 'Reboot the chip (it does not leave download mode)';
    return 'Reboot the board';
  });

  protected readonly bootTip = computed(() => {
    const id = this.linkId();
    if (this.cdc()) return 'The 1200 baud touch: the firmware restarts into its bootloader and the port comes back as another device';
    if (id === 'bridge' || id === 'avr') return 'Not available on this connection';
    return 'Reboot into the bootloader (download mode)';
  });

  protected setCfg<K extends keyof SerialCfg>(key: K, value: SerialCfg[K]): void {
    this.serial.setCfg(this.panel(), { [key]: value });
  }
}
