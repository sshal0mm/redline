import { readFileSync } from "node:fs";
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
  await p.getByText("Fresh preparation passed in both orders").waitFor();
  const download = p.waitForEvent("download");
  await p.getByText("Download report", { exact: false }).click();
  const data = JSON.parse(readFileSync(await (await download).path(), "utf8"));
  assert.equal(data.checks.length, 7);
  assert.equal(data.submitted, false);
  assert.ok(!JSON.stringify(data).includes("rpc_endpoint"));
  assert.equal(data.checks[4].evidence.traces.length, 2);
  for (const t of data.checks[4].evidence.traces) {
    assert.equal(t.recovery.status, "SUCCESS");
    assert.equal(t.recovery.indexed_slots[1], t.recovery.indexed_slots[0] + 1);
  }
  console.log(
    "Recovered slots",
    data.checks[4].evidence.traces[0].recovery.indexed_slots,
  );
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
  for (const [change, status] of [
    [
      (t) =>
        (t.newly_required_keys[0] = t.newly_required_keys[0].replace(
          "WLISTED",
          "AUDITOR",
        )),
      "Changed",
    ],
    [(t) => (t.shared_write_keys = []), "Unavailable"],
    [(t) => t.recovery.indexed_slots[1]++, "Changed"],
    [(t) => delete t.recovery, "Unavailable"],
  ]) {
    let n = 0;
    await p.route("**/api/analyze", (route) => {
      const r = structuredClone(reports[n++]);
      if (n === 5) change(r.concurrency.order_traces[1]);
      return route.fulfill({ json: r });
    });
    await p.getByText("Run again").click();
    await finish();
    assert.equal(await p.locator(".v-state").nth(4).textContent(), status);
    assert.equal(await p.locator(".rl-recovered").count(), 0);
    await p.unroute("**/api/analyze");
  }
  // Separate a genuine contrary outcome from missing or unrelated evidence.
  for (const [index, edit, status] of [
    [4, (r) => delete r.provenance.input_digest, "Unavailable"],
    [
      4,
      (r) => (r.provenance.input_digest = reports[5].provenance.input_digest),
      "Unavailable",
    ],
    [
      4,
      (r) => (r.provenance.analyzed_at_utc = "2020-01-01T00:00:00Z"),
      "Unavailable",
    ],
    [
      5,
      (r) =>
        (r.concurrency.order_traces[1].shared_write_keys =
          reports[4].concurrency.shared_write_keys),
      "Changed",
    ],
    [
      4,
      (r) => {
        r.concurrency = reports[5].concurrency;
        r.overall_verdict = "PASS";
        r.exit_code = 0;
      },
      "Changed",
    ],
  ]) {
    let n = 0;
    await p.route("**/api/analyze", (route) => {
      const r = structuredClone(reports[n]);
      if (n++ === index) edit(r);
      return route.fulfill({ json: r });
    });
    await p.getByText("Run again").click();
    await finish();
    assert.equal(await p.locator(".v-state").nth(index).textContent(), status);
    await p.unroute("**/api/analyze");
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
