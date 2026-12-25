// Optional browser test. After building both binaries with --features studio,
// run "node tests/studio-smoke.cjs [directory-containing-binaries]" with
// Playwright installed. CHROME can point to an existing Chromium executable.
const { chromium } = require('playwright');
const { spawn, execFileSync } = require('node:child_process');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

const bin = path.resolve(process.argv[2] || path.join(__dirname, '../target/release'));
const samples = path.join(__dirname, '../../flag-examples');
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'flag-studio-test-'));
const file = name => path.join(tmp, name);
const read = name => JSON.parse(fs.readFileSync(file(name), 'utf8'));

function address(server) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error('Studio did not start')), 15000);
    let output = '';
    server.once('error', reject);
    server.once('exit', code => {
      clearTimeout(timer);
      reject(Error('Studio exited with code ' + code));
    });
    server.stdout.on('data', bytes => {
      output += bytes;
      const match = output.match(/http:\/\/127\.0\.0\.1:\d+\/\w+\//);
      if (match) {
        clearTimeout(timer);
        resolve(match[0]);
      }
    });
  });
}

async function download(page, selector, name) {
  const [result] = await Promise.all([
    page.waitForEvent('download'),
    page.locator(selector).click(),
  ]);
  await result.saveAs(file(name));
}

async function checkFamily(page) {
  await page.waitForSelector('#suggestions button:nth-child(6)');
  const original = await page.inputValue('#name');
  await page.click('#suggestions button:nth-child(3)');
  await page.click('#undo');
  assert.equal(await page.inputValue('#name'), original);
  await page.click('#redo');
  assert.notEqual(await page.inputValue('#name'), original);
  await download(page, '#save', 'chosen.json');
  const chosen = read('chosen.json');
  assert.equal(String(chosen.seed), await page.inputValue('#seed'));

  await page.selectOption('#role', 'naval');
  await page.waitForSelector('#suggestions[aria-busy=false] button[title*="naval"]');
  await page.click('#suggestions button');
  await download(page, '#save', 'naval.json');
  const naval = read('naval.json');
  assert.equal(naval.role, 'naval');
  assert.equal(naval.seed, chosen.seed);
  assert.equal(naval.country, chosen.country);
  assert.deepEqual(naval.palette, chosen.palette);
}

async function importDrawing(page, name, emblem = false) {
  await page.click('#import');
  if (emblem) {
    await page.locator('#modal select').first().selectOption('emblem');
    await page.locator('#modal input[type=checkbox]').first().check();
  }
  await page.setInputFiles('#modal input[type=file]', path.join(samples, name));
  await page.waitForSelector('#modal .proof:visible');
  await page.click('button:has-text("Use design")');
}

async function checkExports(page) {
  await importDrawing(page, 'player-flag.svg');
  await page.click('#export');
  await download(page, 'button:has-text("Ship texture")', 'ship.png');
  await download(page, 'button:has-text("Original SVG")', 'original.svg');
  await page.click('#close');
  execFileSync(path.join(bin, 'flag'), [
    'import', path.join(samples, 'player-flag.svg'), '--out', file('cli'),
  ]);
  assert.ok(fs.readFileSync(file('ship.png')).equals(fs.readFileSync(file('cli/flag.explorer.png'))));
  assert.ok(fs.readFileSync(file('original.svg')).equals(fs.readFileSync(file('cli/flag.svg'))));
}

async function checkEmbeddedDrawings(page) {
  await importDrawing(page, 'player-moth.svg', true);
  await download(page, '#save', 'custom.json');
  assert.equal(Object.keys(read('custom.json').assets).length, 2);
  await page.click('#new');
  await page.setInputFiles('#json-file', file('custom.json'));
  await page.waitForFunction(() => document.querySelector('#name').value === 'player-flag');
  await download(page, '#save', 'reopened.json');
  assert.deepEqual(read('reopened.json'), read('custom.json'));
  await page.click('button[title="Duplicate layer"]');
  for (const expected of [2, 1]) {
    await page.click('button[title="Remove layer"]');
    const name = 'remaining-' + expected + '.json';
    await download(page, '#save', name);
    assert.equal(Object.keys(read(name).assets).length, expected);
  }
}

async function main() {
  const server = spawn(path.join(bin, 'flag-studio'), ['--no-open'], {
    stdio: ['ignore', 'pipe', 'inherit'],
  });
  let browser;
  try {
    const url = await address(server);
    browser = await chromium.launch({ executablePath: process.env.CHROME, headless: true });
    const page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(url);
    await checkFamily(page);
    await checkExports(page);
    await checkEmbeddedDrawings(page);
    assert.deepEqual(errors, []);
    console.log('PASS: role variants, undo/redo, browser and CLI exports, SVG layers and reload');
  } finally {
    server.kill();
    await browser?.close();
    fs.rmSync(tmp, { recursive: true, force: true });
  }
}

main().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
