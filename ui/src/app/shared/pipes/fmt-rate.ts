import { Pipe, PipeTransform } from '@angular/core';
import { fmtRate } from '../../core/util';

/** Throughput: "12 l/s · 1.5 kB/s". */
@Pipe({ name: 'fmtRate' })
export class FmtRate implements PipeTransform {
  transform(r: { lps: number; bps: number }): string {
    return fmtRate(r);
  }
}
