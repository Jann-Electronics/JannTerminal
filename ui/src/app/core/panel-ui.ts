import { Injectable, inject } from '@angular/core';
import { ChipsService } from './chips';
import { ConnectionService } from './connection';
import { FiltersService } from './filters';
import { HighlightsService } from './highlights';
import { LayoutService } from './layout';
import { DrawerKey, Filter, Panel } from './panel.model';
import { PresetsService } from './presets';
import { SoundService } from './sound';
import { StoreService } from './store';
import { UiService } from './ui';

export interface DrawerSection { key: DrawerKey; label: string; name: string; icon: string; }

export const DRAWER_SECTIONS: DrawerSection[] = [
  { key: 'serial', label: 'SERIAL', name: 'Serial port', icon: 'settings' },
  { key: 'log', label: 'LOG', name: 'Session log', icon: 'save' },
  { key: 'seq', label: 'SEQ', name: 'Command sequences', icon: 'play' },
  { key: 'alerts', label: 'ALERTS', name: 'Alerts', icon: 'bell' },
  { key: 'hl', label: 'COLORS', name: 'Highlight colors', icon: 'brush' },
  { key: 'elf', label: 'ELF', name: 'Firmware .elf (crash decoding)', icon: 'chip' },
  { key: 'profile', label: 'PRESETS', name: 'Presets', icon: 'profile' },
];

/**
 * What is open over a console: the settings drawer (one section at a time),
 * the side menu of small windows, tabs and renaming. Small windows use one
 * column for all of it: opening one thing closes the others.
 */
@Injectable({ providedIn: 'root' })
export class PanelUiService {
  private ui = inject(UiService);
  private store = inject(StoreService);
  private chips = inject(ChipsService);
  private sound = inject(SoundService);
  private highlights = inject(HighlightsService);
  private presets = inject(PresetsService);
  private filters = inject(FiltersService);
  private conn = inject(ConnectionService);
  private layout = inject(LayoutService);
  private tabPressT: ReturnType<typeof setTimeout> | undefined;
  private tabPressFired = false;

  drawerSections(p: Panel): DrawerSection[] {
    return DRAWER_SECTIONS.filter(s => s.key !== 'elf' || this.chips.can(p, 'elf'));
  }

  drawerName(p: Panel): string {
    const key = p.drawer();
    if (key === 'filter') return p.editingFilterId() ? 'Edit filter' : 'New filter';
    return DRAWER_SECTIONS.find(x => x.key === key)?.name ?? '';
  }

  openDrawer(p: Panel, key: DrawerKey): void {
    this.ui.appDrawer.set(null);
    p.setDrawer(key);
    p.sideOpen.set(false);   // a section replaces the menu, never stacks under it
    p.viewOpen.set(false);
    if (key === 'alerts') { p.alertUnseen.set(0); this.sound.ensureAudio(); }
    if (key === 'hl' && !p.highlights().length && !p.hlForm()) this.highlights.newRule(p);
    if (key === 'profile') { this.presets.name.set(''); this.presets.refresh(); }
  }

  toggleDrawer(p: Panel): void {
    if (p.drawer()) p.setDrawer(null);
    else this.openDrawer(p, 'serial');
  }

  /** status bar indicators: open their section, or close it if it is the one shown */
  toggleSection(p: Panel, key: DrawerKey): void {
    if (p.drawer() === key) { p.setDrawer(null); return; }
    if (this.ui.portModalOpen()) this.conn.closePortSelect();
    this.ui.closeCrash();
    this.openDrawer(p, key);
  }

  /** anything open over this console */
  anyOverlay(p: Panel): boolean {
    return !!(p.sideOpen() || p.drawer() || this.ui.portModalOpen() || this.ui.crashView().open || this.ui.appDrawer());
  }

  /** status bar menu button: opens the menu, or closes whatever is open */
  toggleSideMenu(p: Panel): void {
    if (this.anyOverlay(p)) {
      p.sideOpen.set(false);
      p.setDrawer(null);
      if (this.ui.portModalOpen()) this.conn.closePortSelect();
      this.ui.closeCrash();
      this.ui.appDrawer.set(null);
    } else {
      p.sideOpen.set(true);
    }
  }

  /** small windows: the filter form lives in the side column */
  openFilterSheet(p: Panel, f: Filter | null): void {
    if (f) this.filters.startEdit(p, f); else this.filters.startNew(p);
    p.sideOpen.set(false);
    p.setDrawer('filter');
  }

  saveFilterSheet(p: Panel): void {
    this.filters.submit(p);
    if (!p.showFilterForm()) p.setDrawer(null);   // saved → back to the console
  }

  backToMenu(p: Panel): void {
    p.setDrawer(null);
    p.sideOpen.set(true);
  }

  renameBoard(p: Panel): void {
    p.sideOpen.set(false);
    p.editingLabel.set(true);
  }

  // ── Tabs ──
  /** press and hold a tab (~0.5 s) to rename it (touch friendly) */
  startTabPress(p: Panel): void {
    clearTimeout(this.tabPressT);
    this.tabPressFired = false;
    this.tabPressT = setTimeout(() => {
      this.tabPressFired = true;
      p.editingLabel.set(true);
    }, 550);
  }

  endTabPress(): void { clearTimeout(this.tabPressT); }

  /** phones: tapping the selected tab renames it (double tap is unreliable on touch) */
  onTabClick(p: Panel): void {
    if (this.tabPressFired) { this.tabPressFired = false; return; }
    if (this.ui.isMobile() && this.ui.activeTab() === p.idx) {
      p.editingLabel.set(true);
      return;
    }
    const prev = this.store.panelById(this.ui.activeTab());
    this.layout.selectTab(p.idx);
    if (prev && prev !== p) this.carryOverlay(prev, p);
  }

  /**
   * Switching tabs (one console at a time): what was open on the console you
   * leave is what the new one shows — the side menu, or the same settings
   * section with the new console's settings — whatever the new console had
   * open before. Nothing open → the new one opens nothing either.
   * A half-typed filter form, or a section the new chip lacks, becomes the menu.
   */
  private carryOverlay(from: Panel, to: Panel): void {
    const section = from.drawer();
    const menu = from.sideOpen();
    from.sideOpen.set(false);
    from.setDrawer(null);
    to.sideOpen.set(false);
    to.setDrawer(null);
    if (section && section !== 'filter' && this.drawerSections(to).some(s => s.key === section)) this.openDrawer(to, section);
    else if (section || menu) to.sideOpen.set(true);
  }

  /** a pointer went down in a console: it becomes the selected one */
  focusPanel(p: Panel): void {
    if (this.ui.activeTab() !== p.idx || this.ui.focusedPanel() !== p.idx) this.layout.selectTab(p.idx);
  }

  /** close the popovers of every console (a click outside them) */
  closeAllPops(): void {
    for (const p of this.store.panels()) p.closePops();
  }
}
