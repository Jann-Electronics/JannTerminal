import { Injectable } from '@angular/core';

export const ALERT_SOUNDS = [
  { key: 'critical', label: 'Critical' },
  { key: 'warning', label: 'Warning' },
  { key: 'info', label: 'Info' },
  { key: 'none', label: 'None' },
];

/**
 * Alert sounds with WebAudio (no audio files). Three distinct, clear sounds:
 * soft waveforms through a compressor, loud enough to notice, not harsh.
 */
@Injectable({ providedIn: 'root' })
export class SoundService {
  private ctx: AudioContext | null = null;
  private out: AudioNode | null = null;

  /** Call on a user gesture: lets the browser play sound later. */
  ensureAudio(): AudioContext | null {
    try {
      if (!this.ctx) this.ctx = new (window.AudioContext || (window as any).webkitAudioContext)();
      if (this.ctx.state === 'suspended') this.ctx.resume();
    } catch {
      this.ctx = null;
    }
    return this.ctx;
  }

  private dest(ctx: AudioContext): AudioNode {
    if (!this.out) {
      const comp = ctx.createDynamicsCompressor();
      comp.threshold.value = -18;
      comp.ratio.value = 4;
      const master = ctx.createGain();
      master.gain.value = 0.9;
      comp.connect(master).connect(ctx.destination);
      this.out = comp;
    }
    return this.out;
  }

  /** one note: attack / decay envelope; `partials` add soft overtones */
  private tone(ctx: AudioContext, t: number, freq: number, dur: number,
               { type = 'triangle' as OscillatorType, vol = 0.5, partials = [] as [number, number][] } = {}): void {
    const g = ctx.createGain();
    g.gain.setValueAtTime(0.0001, t);
    g.gain.exponentialRampToValueAtTime(vol, t + 0.012);
    g.gain.exponentialRampToValueAtTime(0.0001, t + dur);
    g.connect(this.dest(ctx));
    for (const [mult, amp] of [[1, 1] as [number, number], ...partials]) {
      const o = ctx.createOscillator();
      const og = ctx.createGain();
      o.type = mult === 1 ? type : 'sine';
      o.frequency.value = freq * mult;
      og.gain.value = amp;
      o.connect(og).connect(g);
      o.start(t);
      o.stop(t + dur + 0.05);
    }
  }

  play(kind: string): void {
    if (!kind || kind === 'none') return;
    const ctx = this.ensureAudio();
    if (!ctx) return;
    const t = ctx.currentTime + 0.03;
    if (kind === 'critical') {
      // alarm: two rounds of fast alternating high tones
      for (let r = 0; r < 2; r++) {
        for (let i = 0; i < 3; i++) {
          this.tone(ctx, t + r * 0.62 + i * 0.17, i % 2 ? 1175 : 1568, 0.14, { type: 'square', vol: 0.32 });
        }
      }
    } else if (kind === 'warning') {
      // two firm descending tones
      this.tone(ctx, t, 988, 0.26, { vol: 0.6, partials: [[2, 0.25]] });
      this.tone(ctx, t + 0.3, 740, 0.34, { vol: 0.6, partials: [[2, 0.25]] });
    } else {
      // info: soft two-note chime that rings out
      this.tone(ctx, t, 1319, 0.9, { type: 'sine', vol: 0.45, partials: [[2, 0.15], [3, 0.06]] });
      this.tone(ctx, t + 0.16, 1760, 1.1, { type: 'sine', vol: 0.35, partials: [[2, 0.12]] });
    }
  }
}
