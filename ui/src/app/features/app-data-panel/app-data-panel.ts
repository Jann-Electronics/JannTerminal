import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { AppDataService, fmtBytes } from '../../core/app-data';
import { UiService } from '../../core/ui';

const NAMES = {
  data: { title: 'Settings and saved items', what: 'Consoles and their setup, presets, workspaces, .elf copies, diagnostic log' },
  webview: { title: 'Window data', what: 'Cache and display preferences of the app window' },
};

/** App data: an app-level panel (desktop window only) with the app's folders, their size and their removal. */
@Component({
  selector: 'app-app-data-panel',
  templateUrl: './app-data-panel.html',
  styleUrl: './app-data-panel.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class AppDataPanel {
  protected readonly ui = inject(UiService);
  protected readonly data = inject(AppDataService);
  protected readonly names = NAMES;
  protected readonly size = fmtBytes;
}
