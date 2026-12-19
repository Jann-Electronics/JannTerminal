import {
  ApplicationConfig, Type, inject, provideAppInitializer, provideBrowserGlobalErrorListeners, provideZonelessChangeDetection,
} from '@angular/core';
import { AlertsService } from './core/alerts';
import { AppShellService } from './core/app-shell';
import { BroadcastService } from './core/broadcast';
import { ChipsService } from './core/chips';
import { DesktopService } from './core/desktop';
import { FiltersService } from './core/filters';
import { HighlightsService } from './core/highlights';
import { LayoutService } from './core/layout';
import { QuickService } from './core/quick';
import { SerialService } from './core/serial';
import { ViewService } from './core/view';

export const appConfig: ApplicationConfig = {
  providers: [
    provideBrowserGlobalErrorListeners(),
    provideZonelessChangeDetection(),
    provideAppInitializer(() => {
      // Services that hook into every console (loaders, shared setup
      // sections): they must exist before the first console is created.
      const eager: Type<unknown>[] = [FiltersService, HighlightsService, QuickService, AlertsService, SerialService, ViewService,
        LayoutService, BroadcastService, DesktopService];
      for (const svc of eager) inject(svc);
      inject(ChipsService).load();
      inject(AppShellService).loadHost();
    }),
  ],
};
