import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { ResizeEdge, WindowFrame } from '../core/window-frame';

/**
 * Minimize, maximize and close at the right end of the title bar, and the top edges that resize the window. The
 * host keeps the `win-btns` class: the small-window rule of styles.scss hides every other child of the bar.
 */
@Component({
  selector: 'app-window-controls',
  changeDetection: ChangeDetectionStrategy.OnPush,
  host: { class: 'win-btns' },
  template: `
    @if (!frame.maximized()) {
      <!-- the caption is gone, so the top edges resize the window from the page -->
      <div class="win-edge top" (mousedown)="edge($event, 'North')"></div>
      <div class="win-edge topleft" (mousedown)="edge($event, 'NorthWest')"></div>
      <div class="win-edge topright" (mousedown)="edge($event, 'NorthEast')"></div>
    }
    <button
      class="win-btn"
      type="button"
      (click)="frame.minimize()"
      title="Minimize"
      aria-label="Minimize"
    >
      <svg class="icon" aria-hidden="true"><use href="#ic-win-min" /></svg>
    </button>
    <button
      class="win-btn"
      type="button"
      (click)="frame.toggleMaximize()"
      [title]="frame.maximized() ? 'Restore' : 'Maximize'"
      [attr.aria-label]="frame.maximized() ? 'Restore' : 'Maximize'"
    >
      <svg class="icon" aria-hidden="true">
        <use [attr.href]="frame.maximized() ? '#ic-win-restore' : '#ic-win-max'" />
      </svg>
    </button>
    <button
      class="win-btn win-close"
      type="button"
      (click)="frame.close()"
      title="Close"
      aria-label="Close"
    >
      <svg class="icon" aria-hidden="true"><use href="#ic-win-close" /></svg>
    </button>
  `,
  styles: `
    :host {
      display: flex;
      align-self: stretch;
      margin-left: 4px;
      flex: 0 0 auto;
    }
    .win-btn {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      width: 46px;
      background: transparent;
      border: none;
      color: var(--text-dim);
      cursor: default;
      transition:
        background 0.1s,
        color 0.1s;
    }
    .win-btn .icon {
      width: 16px;
      height: 16px;
    }
    .win-btn:hover {
      background: rgba(127, 127, 127, 0.16);
      color: var(--text);
    }
    /* Windows' red on close */
    .win-btn.win-close:hover {
      background: #c42b1c;
      color: #fff;
    }
    .win-edge {
      position: absolute;
      top: 0;
      z-index: 5;
      height: 5px;
    }
    .win-edge.top {
      left: 8px;
      right: 8px;
      cursor: ns-resize;
    }
    .win-edge.topleft {
      left: 0;
      width: 8px;
      cursor: nwse-resize;
    }
    .win-edge.topright {
      right: 0;
      width: 8px;
      cursor: nesw-resize;
    }
    /* small window: the slim bar */
    @media (max-width: 768px) {
      .win-btn {
        width: 42px;
      }
      .win-btn .icon {
        width: 14px;
        height: 14px;
      }
    }
  `,
})
export class WindowControls {
  protected readonly frame = inject(WindowFrame);

  protected edge(e: MouseEvent, edge: ResizeEdge) {
    if (e.button !== 0) return;
    e.preventDefault();
    e.stopPropagation();
    this.frame.resize(edge);
  }
}
