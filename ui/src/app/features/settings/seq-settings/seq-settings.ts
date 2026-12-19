import { ChangeDetectionStrategy, Component, computed, inject, input } from '@angular/core';
import { FormsModule } from '@angular/forms';
import { fmtDuration } from '../../../core/bench';
import { Panel, SeqRun } from '../../../core/panel.model';
import { SequencesService } from '../../../core/sequences';

/** Command sequences: the list (run, edit, delete), the editor, and the run in progress or the last one. */
@Component({
  selector: 'app-seq-settings',
  imports: [FormsModule],
  templateUrl: './seq-settings.html',
  styleUrls: ['../settings-section.css', './seq-settings.css'],
  changeDetection: ChangeDetectionStrategy.OnPush,
})
export class SeqSettings {
  readonly panel = input.required<Panel>();

  protected readonly seqs = inject(SequencesService);
  protected readonly duration = fmtDuration;
  protected readonly error = computed(() => this.seqs.error(this.panel()));

  protected toMs(s: number): number {
    return Math.round((Number(s) || 0) * 1000);
  }

  protected failed(r: SeqRun): boolean {
    return r.result !== 'done' && r.result !== 'stopped';
  }
}
