import { fileListFs, readBuild } from './build-folder';

/** files as <input webkitdirectory> gives them: "<picked folder>/<path>" */
function folder(name: string, files: Record<string, string | [string, number]>): File[] {
  return Object.entries(files).map(([path, v]) => {
    const [text, t] = Array.isArray(v) ? v : [v, 1000];
    const f = new File([text], path.split('/').pop()!, { lastModified: t });
    Object.defineProperty(f, 'webkitRelativePath', { value: `${name}/${path}` });
    return f;
  });
}

const FLASHER_ARGS = JSON.stringify({
  bootloader: { offset: '0x0', file: 'bootloader/bootloader.bin' },
  'partition-table': { offset: '0x8000', file: 'partition_table/partition-table.bin' },
  otadata: { offset: '0xd000', file: 'ota_data_initial.bin' },
  app: { offset: '0x10000', file: 'motor-fw.bin' },
  flash_files: {
    '0x0': 'bootloader/bootloader.bin', '0x8000': 'partition_table/partition-table.bin',
    '0xd000': 'ota_data_initial.bin', '0x10000': 'motor-fw.bin', '0x310000': 'storage.bin',
  },
  extra_esptool_args: { chip: 'esp32s3' },
});

describe('readBuild', () => {
  it('reads an ESP-IDF build folder', async () => {
    const { fs } = fileListFs(folder('build', {
      'flasher_args.json': FLASHER_ARGS,
      'project_description.json': JSON.stringify({ app_elf: 'motor-fw.elf' }),
      'motor-fw.bin': 'x', 'motor-fw.elf': 'x',
    }));
    const b = (await readBuild(fs))!;
    expect(b.kind).toBe('esp-idf');
    expect(b.chip).toBe('esp32s3');
    expect(b.slots['bootloader']).toEqual({ path: 'bootloader/bootloader.bin', addr: '0x0' });
    expect(b.slots['partitions'].addr).toBe('0x8000');
    expect(b.slots['otadata']).toEqual({ path: 'ota_data_initial.bin', addr: '0xd000' });
    expect(b.slots['app']).toEqual({ path: 'motor-fw.bin', addr: '0x10000' });
    expect(b.slots['filesystem']).toEqual({ path: 'storage.bin', addr: '0x310000' });
    expect(b.elf).toBe('motor-fw.elf');
  });

  it('finds build/ inside an ESP-IDF project folder', async () => {
    const { fs } = fileListFs(folder('motor-fw', { 'CMakeLists.txt': '', 'build/flasher_args.json': FLASHER_ARGS }));
    const b = (await readBuild(fs))!;
    expect(b.slots['app'].path).toBe('build/motor-fw.bin');
    expect(b.elf).toBeNull();
    expect(b.notes.join(' ')).toContain('motor-fw.elf');
  });

  it('reads a PlatformIO project: the newest env, addresses from idedata.json', async () => {
    const idedata = JSON.stringify({
      extra: {
        application_offset: '0x10000',
        flash_images: [
          { offset: '0x1000', path: 'C:\\p\\.pio\\build\\esp32dev\\bootloader.bin' },
          { offset: '0x8000', path: 'C:\\p\\.pio\\build\\esp32dev\\partitions.bin' },
          { offset: '0xe000', path: 'C:\\Users\\x\\.platformio\\packages\\framework\\boot_app0.bin' },
        ],
      },
    });
    const { fs } = fileListFs(folder('proj', {
      'platformio.ini': '',
      '.pio/build/old/firmware.bin': ['x', 500],
      '.pio/build/esp32dev/firmware.bin': ['x', 2000],
      '.pio/build/esp32dev/firmware.elf': 'x',
      '.pio/build/esp32dev/bootloader.bin': 'x',
      '.pio/build/esp32dev/partitions.bin': 'x',
      '.pio/build/esp32dev/idedata.json': idedata,
    }));
    const b = (await readBuild(fs))!;
    expect(b.kind).toBe('platformio');
    expect(b.slots['app']).toEqual({ path: '.pio/build/esp32dev/firmware.bin', addr: '0x10000' });
    expect(b.slots['bootloader'].addr).toBe('0x1000');
    expect(b.slots['partitions'].addr).toBe('0x8000');
    expect(b.slots['otadata']).toBeUndefined();
    expect(b.elf).toBe('.pio/build/esp32dev/firmware.elf');
    expect(b.notes.join(' ')).toContain('boot_app0');
  });

  it('a PlatformIO env folder without idedata.json: the bootloader address stays automatic', async () => {
    const { fs } = fileListFs(folder('esp32-s3', { 'firmware.bin': 'x', 'bootloader.bin': 'x', 'partitions.bin': 'x' }));
    const b = (await readBuild(fs))!;
    expect(b.slots['bootloader']).toEqual({ path: 'bootloader.bin', addr: '' });
    expect(b.slots['partitions'].addr).toBe('0x8000');
  });

  it('anything else is not a build folder', async () => {
    const { fs } = fileListFs(folder('docs', { 'readme.md': '' }));
    expect(await readBuild(fs)).toBeNull();
  });
});
