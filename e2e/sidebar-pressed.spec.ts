import { expect, type Page, test } from "@playwright/test";
import { contrast, MOCK_PORT_COUNT, navItem, open, over, paintedColor, type Rgba, rows } from "./helpers";

/**
 * #44: the pressed state of a sidebar item with an alarm count, as rendered. `src/lib/contrast.test.ts`
 * checks the tokens (the pressed fill composited, the sidebar's red ink on it); this measures what the
 * browser paints while the mouse button is held on the item, and that letting go off the item picks nothing.
 *
 * The item is "Public on LAN" (`public`): an alarm item off at load whose count is above 0 in the fixture,
 * so its count takes the red ink (`--sidebar-red-ink`), the tighter of the two in light (4.51:1 pressed).
 */
const KEY = "public";
const AA = 4.5;

const rgb = (c: Rgba) => [c.r, c.g, c.b];

/** A root colour token as the browser paints it (`--sidebar-sel` → Rgba), the way `paintedColor` does (as in layout.spec.ts). */
function rootPaint(page: Page, name: string): Promise<Rgba> {
  return page.evaluate((n) => {
    const ctx = document.createElement("canvas").getContext("2d");
    if (!ctx) throw new Error("no 2d canvas context");
    ctx.fillStyle = getComputedStyle(document.documentElement).getPropertyValue(n).trim();
    ctx.fillRect(0, 0, 1, 1);
    const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
    return { r: r ?? 0, g: g ?? 0, b: b ?? 0, a: (a ?? 0) / 255, css: n };
  }, name);
}

test.describe.configure({ mode: "parallel" });

for (const scheme of ["light", "dark"] as const) {
  test(`${scheme}: a pressed alarm item's count clears AA (4.5:1), and letting go off the item picks nothing`, async ({
    page,
  }) => {
    await page.emulateMedia({ colorScheme: scheme });
    await open(page);

    const item = navItem(page, KEY);
    const count = item.locator("[data-count]");
    await expect(navItem(page, "all")).toHaveAttribute("aria-current", "true");
    await expect(item).not.toHaveAttribute("aria-current", "true");
    expect(Number(await count.textContent()), `${KEY} count in the fixture`).toBeGreaterThan(0);

    // Any click that reaches the item (the one `pick` listens to) marks it. A click Chromium sends to the
    // common ancestor of the press and the release does not reach the item, and picks nothing either.
    await item.evaluate((el) => {
      el.addEventListener("click", () => {
        el.dataset.pressClicks = String(Number(el.dataset.pressClicks ?? "0") + 1);
      });
    });

    // The item's fills are translucent (`--sidebar-hover`, `--sidebar-sel`), over the translucent sidebar,
    // over the window's canvas: composited in sRGB and rounded to bytes, as contrast.test.ts `selected()` does.
    const windowCanvas = await paintedColor(page.locator("main"), "backgroundColor");
    const sidebar = over(
      await paintedColor(page.getByRole("navigation", { name: "Views" }), "backgroundColor"),
      windowCanvas,
    );

    await item.hover();
    const hovered = over(await paintedColor(item, "backgroundColor"), sidebar);

    await page.mouse.down();
    const pressed = over(await paintedColor(item, "backgroundColor"), sidebar);

    // The guard: the press really applied `:active`. Held, the fill is not the hovered one; it is the
    // selected fill, `--sidebar-sel` over the sidebar. A test that never reached `:active` stops here.
    expect(rgb(pressed), `${KEY} held paints another fill than hovered (${hovered.css})`).not.toEqual(
      rgb(hovered),
    );
    const sel = over(await rootPaint(page, "--sidebar-sel"), sidebar);
    expect(rgb(pressed), `${KEY} held paints --sidebar-sel over the sidebar`).toEqual(rgb(sel));

    const colour = await paintedColor(count, "color");
    expect(colour.a, `${KEY} count is opaque (${colour.css})`).toBe(1);
    const ratio = contrast(colour, pressed);
    console.log(`measured: ${scheme} ${KEY} count pressed ${ratio.toFixed(4)}`);
    expect(ratio, `${KEY} count pressed is ${colour.css} on ${pressed.css}`).toBeGreaterThanOrEqual(AA);

    // Off the item, past the sidebar, before letting go: no click on the item, the filter stays.
    const box = await item.boundingBox();
    expect(box, `${KEY} has a box`).not.toBeNull();
    const { x, y, width, height } = box as { x: number; y: number; width: number; height: number };
    await page.mouse.move(x + width + 200, y + height / 2);
    await page.mouse.up();

    await expect(item).not.toHaveAttribute("data-press-clicks");
    await expect(navItem(page, "all")).toHaveAttribute("aria-current", "true");
    await expect(item).not.toHaveAttribute("aria-current", "true");
    await expect(rows(page)).toHaveCount(MOCK_PORT_COUNT);
  });
}
