import sharp from 'sharp';
import pngToIco from 'png-to-ico';
import { readFile, writeFile } from 'fs/promises';
import { resolve, dirname } from 'path';
import { fileURLToPath } from 'url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const ICONS_DIR = resolve(__dirname, '../src-tauri/icons');
const SVG_PATH = resolve(ICONS_DIR, 'icon.svg');

const PNG_TARGETS = [
  { name: '32x32.png', size: 32 },
  { name: '128x128.png', size: 128 },
  { name: '128x128@2x.png', size: 256 },
  { name: 'icon.png', size: 512 },
];

const ICO_SIZES = [16, 32, 48, 256];

async function main() {
  const svgBuffer = await readFile(SVG_PATH);

  for (const { name, size } of PNG_TARGETS) {
    await sharp(svgBuffer, { density: 144 })
      .resize(size, size)
      .png()
      .toFile(resolve(ICONS_DIR, name));
    console.log(`  ${name}  (${size}x${size})`);
  }

  const icoBuffers = await Promise.all(
    ICO_SIZES.map(size =>
      sharp(svgBuffer, { density: 144 })
        .resize(size, size)
        .png()
        .toBuffer()
    )
  );
  const icoBuffer = await pngToIco(icoBuffers);
  await writeFile(resolve(ICONS_DIR, 'icon.ico'), icoBuffer);
  console.log(`  icon.ico  (${ICO_SIZES.join('/')})`);

  console.log('\nAll icons generated successfully!');
}

main().catch(err => {
  console.error('Failed to generate icons:', err);
  process.exit(1);
});
