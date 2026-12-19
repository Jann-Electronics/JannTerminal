import { Pipe, PipeTransform } from '@angular/core';
import { fmtNum } from '../../core/util';

/** Compact number: 4–6 significant digits, exponent for very small / large values, "—" for none. */
@Pipe({ name: 'fmtNum' })
export class FmtNum implements PipeTransform {
  transform(v: number | null | undefined): string {
    return fmtNum(v);
  }
}
