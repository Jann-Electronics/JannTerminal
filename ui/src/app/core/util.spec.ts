import {
  escapeRegex,
  fmtAddr,
  fmtBytes,
  fmtDt,
  fmtNum,
  fmtRate,
  fmtSampleRate,
  lineMatches,
  plural,
  safeName,
  stripAnsi,
} from './util';

describe('stripAnsi', () => {
  it('removes color codes and keeps the text', () => {
    expect(stripAnsi('\x1b[31mERR\x1b[0m ok')).toBe('ERR ok');
  });
});

describe('lineMatches', () => {
  it('matches every line without a rule or with an empty pattern', () => {
    expect(lineMatches('anything', null)).toBe(true);
    expect(lineMatches('anything', { pattern: '' })).toBe(true);
  });

  it('plain text ignores case unless the rule asks for it', () => {
    expect(lineMatches('Guru Meditation Error', { pattern: 'guru' })).toBe(true);
    expect(lineMatches('Guru Meditation Error', { pattern: 'guru', caseSensitive: true })).toBe(
      false,
    );
  });

  it('whole word does not match inside a longer word', () => {
    expect(lineMatches('error: timeout', { pattern: 'err', wholeWord: true })).toBe(false);
    expect(lineMatches('err: timeout', { pattern: 'err', wholeWord: true })).toBe(true);
  });

  it('regex rules match the pattern, ignoring case by default', () => {
    expect(lineMatches('temp=42', { pattern: 'temp=\\d+', regex: true })).toBe(true);
    expect(lineMatches('wifi up', { pattern: 'WIFI', regex: true })).toBe(true);
  });

  it('an invalid regex matches nothing', () => {
    expect(lineMatches('(', { pattern: '(', regex: true })).toBe(false);
  });

  it('a rule edited in place uses its new pattern', () => {
    const rule = { pattern: 'abc', regex: true };
    expect(lineMatches('xyz', rule)).toBe(false);
    rule.pattern = 'xy';
    expect(lineMatches('xyz', rule)).toBe(true);
  });
});

describe('escapeRegex', () => {
  it('makes a text match literally', () => {
    expect(new RegExp(escapeRegex('1+1=2?')).test('1+1=2?')).toBe(true);
    expect(new RegExp(escapeRegex('a.b')).test('axb')).toBe(false);
  });
});

describe('safeName', () => {
  it('keeps letters, digits, dots and dashes', () => {
    expect(safeName('COM3: board/1')).toBe('COM3_board_1');
    expect(safeName('..log..')).toBe('log');
  });
});

describe('number and time formats', () => {
  it('fmtBytes and fmtAddr', () => {
    expect(fmtBytes(512)).toBe('512 B');
    expect(fmtBytes(0x5000)).toBe('20 KB');
    expect(fmtBytes(0x640000)).toBe('6.25 MB');
    expect(fmtBytes(0x1000000)).toBe('16 MB');
    expect(fmtAddr(0x9000)).toBe('0x9000');
    expect(fmtAddr(0)).toBe('0x0');
  });

  it('fmtNum', () => {
    expect(fmtNum(null)).toBe('—');
    expect(fmtNum(0)).toBe('0');
    expect(fmtNum(3.14159)).toBe('3.142');
    expect(fmtNum(1234.5678)).toBe('1234.57');
    expect(fmtNum(0.0001)).toBe('1.00e-4');
    expect(fmtNum(2e6)).toBe('2.00e+6');
  });

  it('fmtDt', () => {
    expect(fmtDt(0.0123)).toBe('12.3 ms');
    expect(fmtDt(2.5)).toBe('2.500 s');
  });

  it('fmtRate', () => {
    expect(fmtRate({ lps: 10, bps: 500 })).toBe('10 l/s · 500 B/s');
    expect(fmtRate({ lps: 10, bps: 2048 })).toBe('10 l/s · 2.0 kB/s');
  });

  it('fmtSampleRate', () => {
    expect(fmtSampleRate(0)).toBe('— Hz');
    expect(fmtSampleRate(250)).toBe('250 Hz');
    expect(fmtSampleRate(12.34)).toBe('12.3 Hz');
    expect(fmtSampleRate(0.5)).toBe('1 / 2.0 s');
  });

  it('plural', () => {
    expect(plural(1, 'line')).toBe('1 line');
    expect(plural(2, 'line')).toBe('2 lines');
  });
});
