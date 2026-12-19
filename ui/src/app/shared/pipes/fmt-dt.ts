import { Pipe, PipeTransform } from '@angular/core';
import { fmtDt } from '../../core/util';

/** A time span in seconds: "12.3 ms" or "1.234 s". */
@Pipe({ name: 'fmtDt' })
export class FmtDt implements PipeTransform {
  transform(seconds: number): string {
    return fmtDt(seconds);
  }
}
