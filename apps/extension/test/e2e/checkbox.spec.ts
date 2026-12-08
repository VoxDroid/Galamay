// A ticked check box draws its tick with the project's own glyph (the 16 px
// drawing of `approve`), never with a shape made in CSS.
import { test, expect, pageUrl } from './fixtures.ts';

for (const scheme of ['light', 'dark'] as const) {
  test(`a ticked check box shows the drawn check glyph at 16 px (${scheme})`, async ({ context, extensionId }, info) => {
    const page = await context.newPage();
    await page.emulateMedia({ colorScheme: scheme });
    await page.goto(pageUrl(extensionId, 'pair'));
    await expect(page.getByTestId('pair-code')).toBeVisible();
    // The panel has no check box of its own today; one is added to the page to check the shared style.
    await page.evaluate(() => {
      const label = document.createElement('label');
      label.style.cssText = 'display:inline-flex;gap:8px;align-items:center;padding:8px';
      label.dataset['testid'] = 'box';
      const box = document.createElement('input');
      box.type = 'checkbox';
      box.checked = true;
      label.append(box, document.createTextNode('Remember for this task'));
      const radio = document.createElement('input');
      radio.type = 'radio';
      radio.dataset['testid'] = 'radio';
      document.body.prepend(label, radio);
    });
    // A check box is 20 px so the 16 px tick has room; a radio stays 18 px (as in the desktop app).
    const boxSize = await page.locator('input[type="checkbox"]').boundingBox();
    expect(boxSize?.width).toBe(20);
    expect(boxSize?.height).toBe(20);
    const radioSize = await page.getByTestId('radio').boundingBox();
    expect(radioSize?.width).toBe(18);
    expect(radioSize?.height).toBe(18);
    const tick = await page.evaluate(() => {
      const box = document.querySelector('input[type="checkbox"]');
      if (!box) return null;
      const s = getComputedStyle(box, '::before');
      return { mask: s.maskImage || s.getPropertyValue('-webkit-mask-image'), width: s.width, height: s.height, size: s.maskSize || s.getPropertyValue('-webkit-mask-size'), border: s.borderLeftWidth, transform: s.transform };
    });
    expect(tick).not.toBeNull();
    expect(tick?.mask).toContain('/glyphs/approve-16.svg');
    expect(tick?.width).toBe('16px');
    expect(tick?.height).toBe('16px');
    expect(tick?.size).toBe('16px 16px');
    expect(tick?.border).toBe('0px');
    expect(tick?.transform).toBe('none');
    // The glyph file ships with the build, unchanged from design/icons/out.
    const svg = await page.evaluate(async () => (await fetch('/glyphs/approve-16.svg')).text());
    expect(svg).toMatch(/^<svg xmlns="http:\/\/www\.w3\.org\/2000\/svg" width="16" height="16" viewBox="0 0 24 24"><path fill="currentColor" d="/);
    await page.getByTestId('box').screenshot({ path: info.outputPath(`checkbox-${scheme}.png`) });
  });
}
