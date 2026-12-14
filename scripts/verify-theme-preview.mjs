// Run with Playwright installed, or set PLAYWRIGHT_CORE to its index.mjs file URL.
import assert from 'node:assert/strict';
const { chromium } = await import(process.env.PLAYWRIGHT_CORE || 'playwright');
const browser = await chromium.launch({ executablePath: process.env.CHROME_PATH || undefined });
try {
  for (const width of [760, 1030, 1300]) {
    const page = await browser.newPage({ viewport: { width, height: 595 }, reducedMotion: 'no-preference' });
    page.setDefaultTimeout(5000);
    const errors = [];
    page.on('pageerror', e => errors.push(e.message));
    await page.goto(new URL('../apps/web-host/ui/index.html', import.meta.url).href);
    await page.locator('#tab-theme').click();
    await page.waitForSelector('.preset-grid');
    await page.waitForTimeout(400);
    const top = await page.evaluate(() => {
      const el = document.querySelector('#page-theme');
      el.scrollTop = document.querySelector('.preset-grid').getBoundingClientRect().top - el.getBoundingClientRect().top - 16;
      return el.scrollTop;
    });
    for (const preset of ['dusk', 'jade', 'paper', 'graphite', 'dusk', 'dusk']) {
      await page.locator('[data-preset=' + preset + ']').click();
      await page.waitForFunction(id => QM.S.settings.preset === id && !QM.api.status().writing, preset);
      await page.waitForTimeout(100);
      assert.equal(await page.locator('#page-theme').evaluate(el => el.scrollTop), top);
    }
    for (const style of ['trail', 'sparks', 'embers', 'pixels']) {
      await page.locator('.theme-preview [data-theme-particle=' + style + ']').click();
      await page.waitForFunction(id => QM.S.settings.particleStyle === id && !QM.api.status().writing, style);
      await page.waitForSelector('#replica-stage [aria-valuenow="54"] canvas');
      await page.locator('[data-audition=rest]').click();
      assert.equal(await page.locator('#replica-stage canvas').count(), 0);
    }
    assert.deepEqual(errors, []);
    console.log('PASS', width, 'scroll position', top, 'and four preview styles');
    await page.close();
  }
} finally {
  await browser.close();
}
