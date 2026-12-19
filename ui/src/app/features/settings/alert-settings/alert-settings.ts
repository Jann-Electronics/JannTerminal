import { ChangeDetectionStrategy, Component, inject, input } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { AlertsService } from '../../../core/alerts';
import { Panel } from '../../../core/panel.model';
import { ALERT_SOUNDS, SoundService } from '../../../core/sound';

/** Alerts: on / off, sound, the built-in rules and text patterns, each with its sound and count. */
@Component({
  selector: 'app-alert-settings',
  imports: [FormsModule],
  templateUrl: './alert-settings.html',
  styleUrl: '../settings-section.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AlertSettings {
  readonly panel = input.required<Panel>();

  protected readonly alerts = inject(AlertsService);
  protected readonly sound = inject(SoundService);
  protected readonly sounds = ALERT_SOUNDS;

  protected setSilence(e: Event): void {
    const v = (e.target as HTMLInputElement).valueAsNumber;
    if (v > 0) this.alerts.update(this.panel(), { silenceSec: v });
  }
}
