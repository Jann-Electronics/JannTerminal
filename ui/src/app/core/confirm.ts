import { Injectable, signal } from '@angular/core';

export interface ConfirmOptions {
  title: string;
  message: string;
  /** label of the accept button */
  ok?: string;
  /** destructive action: the accept button is red */
  danger?: boolean;
}

export interface ConfirmRequest extends Required<ConfirmOptions> {
  resolve: (ok: boolean) => void;
}

/** In-app confirmation dialog (the browser's confirm() looks out of place). */
@Injectable({ providedIn: 'root' })
export class ConfirmService {
  readonly current = signal<ConfirmRequest | null>(null);

  ask(opts: ConfirmOptions): Promise<boolean> {
    this.current()?.resolve(false);   // only one at a time
    return new Promise(resolve => {
      this.current.set({ ok: 'OK', danger: false, ...opts, resolve });
    });
  }

  answer(ok: boolean): void {
    const req = this.current();
    if (!req) return;
    this.current.set(null);
    req.resolve(ok);
  }
}
