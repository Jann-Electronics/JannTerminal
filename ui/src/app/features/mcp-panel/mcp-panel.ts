import { ChangeDetectionStrategy, Component, inject } from '@angular/core';
import { ClaudeClient } from '../../core/desktop';
import { McpService } from '../../core/mcp';
import { UiService } from '../../core/ui';

/** MCP: an app-level panel (desktop window only) to let AI agents use the consoles. */
@Component({
  selector: 'app-mcp-panel',
  templateUrl: './mcp-panel.html',
  styleUrl: './mcp-panel.css',
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class McpPanel {
  protected readonly ui = inject(UiService);
  protected readonly mcp = inject(McpService);

  protected state(c: ClaudeClient): string {
    if (!c.registered) return 'not registered';
    return c.up_to_date ? 'registered' : 'registered with another executable';
  }
}
