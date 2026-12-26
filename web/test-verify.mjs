import assert from "node:assert/strict";
import { chromium } from "playwright";
const browser = await chromium.launch({
  channel: process.env.CHROME_CHANNEL || "chrome",
});
try {
  const p = await browser.newPage({ viewport: { width: 1120, height: 900 } });
  const errors = [],
    reports = [];
  p.on("pageerror", (e) => errors.push(e.message));
  p.on("response", async (res) => {
    if (res.url().endsWith("/api/analyze") && res.ok())
      reports.push(await res.json());
  });
  await p.goto(process.env.REDLINE_URL || "http://127.0.0.1:18791");
  const start = () => p.getByRole("tab", { name: "Verify Redline" }).click();
  const finish = () => p.getByText(/Finished ·/).waitFor({ timeout: 270000 });
  await start();
  await finish();
  console.log(await p.locator(".verification summary").allTextContents());
  await p.screenshot({ path: "/tmp/rl-verify.png" });
  assert.equal(
    await p.locator(".verification details[data-state=Matched]").count(),
    7,
  );
  assert.equal(reports.length, 7);
  await p.locator(".verification summary").last().click();
  for (const width of [320, 390, 768, 840, 1024, 1440]) {
    await p.setViewportSize({ width, height: 930 });
    assert.ok(
      await p.evaluate(
        () => document.documentElement.scrollWidth <= innerWidth,
      ),
      "overflow " + width,
    );
  }
  let i = 0;
  await p.route("**/api/analyze", (route) => {
    const n = i++,
      r = reports[n];
    if (n === 0) return route.fulfill({ status: 429 });
    if (n === 1) r.events_size_bytes++;
    if (n === 4) r.concurrency.order_traces.pop();
    return route.fulfill({ json: r });
  });
  await p.getByText("Run again").click();
  await finish();
  assert.deepEqual(await p.locator(".v-state").allTextContents(), [
    "Unavailable",
    "Changed",
    "Matched",
    "Matched",
    "Unavailable",
    "Matched",
    "Matched",
  ]);
  await p.unroute("**/api/analyze");
  await p.route("**/api/analyze", async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 400));
    await route.fulfill({ json: reports[0] });
  });
  await p.getByText("Run again").click();
  await p.getByText("Stop", { exact: true }).click();
  await p.waitForTimeout(550);
  assert.equal(await p.locator(".v-state").first().textContent(), "Skipped");
  assert.deepEqual(errors, []);
  console.log(
    "Verified live results, responsive layout, partial evidence, mismatch, throttling and cancellation",
  );
} finally {
  await browser.close();
}
