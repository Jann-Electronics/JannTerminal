import { Injectable } from '@angular/core';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { downloadBlob, downloadUrl } from './util';

/** One of the app's own folders on this PC */
export interface AppFolder { kind: 'data' | 'webview'; path: string; bytes: number; }
export interface AppDataInfo { folders: AppFolder[]; /** where logs / CSV go (kept) */ logs: string; }
/** Where one Claude client stands with the MCP bridge (desktop/src/claude.rs) */
export interface ClaudeClient { registered: boolean; /** the registered command line */ command: string | null; up_to_date: boolean; }
export interface ClaudeInfo {
  /** this executable, which the clients launch with --mcp */
  exe: string;
  /** JANN_URL the bridge gets, when the app is not on the default port */
  url: string | null;
  code: ClaudeClient & { /** the Claude Code CLI, null if not found */ cli: string | null };
  desktop: ClaudeClient & { installed: boolean; config: string | null };
  /** the MCP endpoint over HTTP, from other machines or clients */
  http: string;
}

/** What the desktop window offers the page (desktop/src/desktop.rs): native dialogs, app data and the Claude
 *  (MCP) registration. The title bar is core/window-frame.ts. */
export interface DesktopApi {
  /** the dialogs answer '' when cancelled */
  pick_elf_path(): Promise<string>;
  pick_save_path(filename: string, kind?: string): Promise<string>;
  pick_log_path(filename: string): Promise<string>;
  save_text_file(filename: string, content: string, kind?: string): Promise<string>;
  save_data_url(filename: string, dataUrl: string, kind?: string): Promise<string>;
  app_data_info(): Promise<AppDataInfo>;
  app_data_open(kind: string): Promise<boolean>;
  /** true only the first time for this user (first-run notice) */
  app_data_notice(): Promise<boolean>;
  /** '' when accepted (the app closes and deletes its folders), else why not */
  app_data_wipe(): Promise<string>;
  claude_status(): Promise<ClaudeInfo>;
  /** rejects with the reason when it could not register */
  claude_register(target: 'code' | 'desktop'): Promise<ClaudeInfo>;
}

// The Rust commands of the same names; Tauri maps camelCase arguments to snake_case parameters
const tauriApi: DesktopApi = {
  pick_elf_path: () => invoke('pick_elf_path'),
  pick_save_path: (filename, kind) => invoke('pick_save_path', { filename, kind }),
  pick_log_path: filename => invoke('pick_log_path', { filename }),
  save_text_file: (filename, content, kind) => invoke('save_text_file', { filename, content, kind }),
  save_data_url: (filename, dataUrl, kind) => invoke('save_data_url', { filename, dataUrl, kind }),
  app_data_info: () => invoke('app_data_info'),
  app_data_open: kind => invoke('app_data_open', { kind }),
  app_data_notice: () => invoke('app_data_notice'),
  app_data_wipe: () => invoke('app_data_wipe'),
  claude_status: () => invoke('claude_status'),
  claude_register: target => invoke('claude_register', { target }),
};

/**
 * Bridge to the desktop window (Tauri): native dialogs. Every call has a
 * browser fallback.
 */
@Injectable({ providedIn: 'root' })
export class DesktopService {
  /** null in a browser (no desktop window around the page) */
  get api(): DesktopApi | null {
    return isTauri() ? tauriApi : null;
  }

  /**
   * Native "Save as" for text; in a browser, a download.
   * Returns the path (desktop), '' if not saved (cancelled / failed) or null (browser download).
   */
  async saveText(name: string, content: string, kind?: string, mime = 'text/plain'): Promise<string | null> {
    const api = this.api;
    if (api && api.save_text_file) return (await api.save_text_file(name, content, kind)) || '';
    downloadBlob(name, new Blob([content], { type: mime }));
    return null;
  }

  async saveDataUrl(name: string, url: string): Promise<string | null> {
    const api = this.api;
    if (api && api.save_data_url) return (await api.save_data_url(name, url)) || '';
    downloadUrl(name, url);
    return null;
  }

  /** Toast text for a saveText / saveDataUrl result: says where the file went. */
  savedMessage(what: string, file: string, path: string | null, extra = ''): string {
    if (path) return `${what} saved: ${path}${extra}`;
    if (path === '') return `${what} not saved`;
    return `${what} downloaded: ${file}${extra} — check your browser's Downloads folder`;
  }
}
