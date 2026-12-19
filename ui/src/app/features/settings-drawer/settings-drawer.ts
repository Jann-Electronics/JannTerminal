import { ChangeDetectionStrategy, Component, inject, input } from '@angular/core';
import { PanelUiService } from '../../core/panel-ui';
import { Panel } from '../../core/panel.model';
import { AlertSettings } from '../settings/alert-settings/alert-settings';
import { ColorSettings } from '../settings/color-settings/color-settings';
import { ElfSettings } from '../settings/elf-settings/elf-settings';
import { FilterSheet } from '../settings/filter-sheet/filter-sheet';
import { LogSettings } from '../settings/log-settings/log-settings';
import { PresetSettings } from '../settings/preset-settings/preset-settings';
import { SeqSettings } from '../settings/seq-settings/seq-settings';
import { SerialSettings } from '../settings/serial-settings/serial-settings';

/** Every per-console setting in one drawer, one section at a time. */
@Component({
  selector: 'app-settings-drawer',
  imports: [SerialSettings, LogSettings, SeqSettings, AlertSettings, ColorSettings, ElfSettings, FilterSheet, PresetSettings],
  templateUrl: './settings-drawer.html',
  styleUrl: './settings-drawer.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SettingsDrawer {
  readonly panel = input.required<Panel>();

  protected readonly panelUi = inject(PanelUiService);
}
