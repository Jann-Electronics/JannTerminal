import { Pipe, PipeTransform } from '@angular/core';
import { fmtSampleRate } from '../../core/util';

/** Chart sampling rate: Hz when fast, "1 / N s" when slow, "— Hz" without data. */
@Pipe({ name: 'fmtSampleRate' })
export class FmtSampleRate implements PipeTransform {
  transform(hz: number): string {
    return fmtSampleRate(hz);
  }
}
