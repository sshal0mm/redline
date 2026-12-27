import assert from "node:assert/strict";
import { chromium } from "playwright";
const browser = await chromium.launch({
  channel: process.env.CHROME_CHANNEL || "chrome",
});
const base = process.env.REDLINE_URL || "http://127.0.0.1:8787";
const errors = [];
try {
  for (const width of [390, 840, 1024, 1440]) {
    const page = await browser.newPage({ viewport: { width, height: 930 } });
    page.on("pageerror", (e) => errors.push(e.message));
    page.on("response", async r => { if(r.url().endsWith("/api/analyze")) console.log("Analysis", r.status(), r.ok() ? "" : (await r.text()).slice(0,250)); });
    page.setDefaultTimeout(70000);
    await page.goto(base);
    await page.evaluate(() => document.fonts.ready);
    await page.getByText("API connected").waitFor();
    const colors = await page.locator(".outcomes strong").evaluateAll(nodes =>
      nodes.map(node => getComputedStyle(node).color));
    assert.deepEqual(colors, ["rgb(103, 227, 160)", "rgb(255, 118, 89)", "rgb(255, 118, 89)"]);
    assert.deepEqual(await page.locator(".batch tbody tr").first().locator(".status-cell")
      .evaluateAll(nodes => nodes.map(node => getComputedStyle(node).color)), colors.slice(0, 2));
    const rows = page.locator(".preset-row");
    assert.equal(await rows.count(), 9);
    for (let i = 0; i < 9; i++) {
      if (width < 1001)
        await page
          .locator("select.mobile-preset-select")
          .selectOption({ index: i });
      else await rows.nth(i).click();
      await page.locator(".outcomes").waitFor();
      assert.ok(
        await page.evaluate(() => document.body.scrollWidth <= innerWidth),
        "overflow at " + width + " preset " + i,
      );
      for (const d of await page.locator("details.deep").all()) {
        await d.locator("summary").click();
        assert.ok(await d.evaluate((el) => el.open));
        await d.locator("summary").click();
      }
    }
    await page.reload();
    await page.getByText("API connected").waitFor();
    if (width === 1440) {
      await page.getByText("Re-run live").click();
      await page.getByText("Not submitted", { exact: true }).waitFor();
      assert.equal(
        await page
          .locator(".outcomes strong")
          .allTextContents()
          .then((a) => a.join(",")),
        "Passed,Flagged,Not submitted",
      );
      await page.getByText("Test 14 & 15 events live").click();
      await page.locator(".batch").getByText("PASS (exit 0)").waitFor();
      await page
        .locator(".batch tbody tr")
        .nth(1)
        .getByText("FAIL (exit 1)")
        .waitFor();
      assert.deepEqual(await page.locator(".batch tbody .status-cell")
        .evaluateAll(nodes => nodes.map(node => getComputedStyle(node).color)),
        [colors[0], colors[1], colors[0], colors[1], colors[0], colors[0]]);
      const rows = await page.locator(".batch tbody tr").allTextContents();
      assert.match(rows[1], /16,620.*FAIL/);
      assert.match(rows[2], /15,512.*PASS/);
      await page.route(
        "**/api/analyze",
        (r) => r.fulfill({ status: 503, json: { error: "Test outage" } }),
        { times: 1 },
      );
      await page.getByText("Re-run live").click();
      await page.getByText(/View recorded snapshot/).click();
      await page.getByText("View receipt ↗").waitFor();
      assert.match(
        await page.locator(".source-line").innerText(),
        /recorded example/i,
      );
    }
    await page.getByRole("tab", { name: "Custom inspector" }).click();
    assert.ok(
      await page.evaluate(() => document.body.scrollWidth <= innerWidth),
    );
    if (width === 840) {
      page.setDefaultTimeout(90000);
      const run = async () => {
        const response = page.waitForResponse(r => r.url().endsWith("/api/analyze"));
        await page.getByText("Run preflight check").click();
        await page.getByText("Not submitted", { exact: true }).waitFor();
        return (await response).json();
      };
      for (const count of [18, 15, 14, 9]) {
        await page.locator("#rl-args").fill(JSON.stringify([count, 1024].map(value => ({type:"u32", value}))));
        const data = await run();
        const report = data.report ?? data;
        assert.equal(report.events_size_bytes, count * 1108);
        assert.equal(report.overall_verdict, count > 14 ? "FAIL" : "PASS");
        const total = report.cost_breakdown.reduce((sum,row) => sum + row.mem_pct, 0);
        assert.ok(Math.abs(100 - total) < 0.2, "Memory shares total " + total);
        const excess = await page.locator(".segments .excess").count();
        assert.equal(excess > 0, count > 14);
        assert.equal(await page.locator(".cap-line").count(), count > 14 ? 1 : 0);
        assert.match(await page.locator(".meter").innerText(), new RegExp((count*1108).toLocaleString("en-US")));
        assert.equal(await page.locator(".segments.near").count(), count === 14 ? 1 : 0);
        const limits = page.locator(".limit-grid");
        if (!await limits.isVisible()) await page.getByText("Resource limits", {exact:true}).click();
        const eventRow = limits.locator("tbody tr").filter({hasText:"tx_max_contract_events_size_bytes"});
        assert.ok((await eventRow.boundingBox()).height < 420);
        assert.ok((await eventRow.innerText()).includes(Math.abs(16384-count*1108).toLocaleString("en-US")));
        if(count===18) await page.getByText("Pin as baseline").click();
        if(count===9){
          const comparison=page.locator(".rl-compare");
          assert.ok((await comparison.innerText()).includes("emit_events(18, 1024)"));
          assert.ok((await comparison.innerText()).includes("emit_events(9, 1024)"));
          assert.match(await comparison.innerText(),/19,944/);
          assert.match(await comparison.innerText(),/-9,972/);
          await comparison.screenshot({path:"/tmp/redline-comparison.png"});
          await comparison.getByText("Clear baseline").click();
        }
        console.log("Events",count,"Excess segments",excess,"Memory %",total);
      }
      await page.getByRole("tab", {name:"Two callers"}).click();
      await page.locator("#rl-contract").fill("CDIB4RSWDY756WSISQNURL4C7UIJJXSWVMCT5JEO3OQWX7JIWS6A3KEX");
      await page.locator("#rl-fn").fill("grant_role_racy");
      const args = value => JSON.stringify([{type:"symbol",value:"WLISTED"},{type:"address",value}]);
      const b = "GANBVCDEHMJ7VYIJIZHNNCDFIYLUVKBAVATW5QV5N6QYPIE3SE56QPYG";
      await page.locator("#rl-args").fill(args(await page.locator("#rl-source").inputValue()));
      await page.locator("#rl-source-b").fill(b);
      await page.locator("#rl-args-b").fill(args(b));
      await page.getByLabel(/Also test reverse/).check();
      await run();
      const traces = page.locator(".direction");
      assert.equal(await traces.count(),2);
      for (const [i,order] of ["A -> B","B -> A"].entries()) {
        const trace = traces.nth(i);
        assert.ok((await trace.innerText()).includes(order));
        assert.ok((await trace.innerText()).includes("Replay " + order.at(-1) + " on S1"));
        assert.match(await trace.innerText(),/RoleAccount/);
        assert.equal(await trace.locator(".conc-step-state").last().innerText(),"TRAPPED");
      }
      await page.getByRole("tab", {name:"Single call"}).click();
      assert.equal(await traces.count(),0);
    }
    await page.locator("#rl-args").fill("{");
    await page.getByText("Run preflight check").click();
    await page.getByRole("alert").waitFor();
    if (width === 390) {
      await page
        .locator("#rl-args")
        .fill('[{"type":"u32","value":14},{"type":"u32","value":1024}]');
      await page.getByText("Run preflight check").click();
      await page.getByText("Not submitted", { exact: true }).waitFor();
      await page.locator("#rl-fn").fill("changed");
      assert.equal(await page.locator(".outcomes").count(), 0);
    }
    console.log("Passed at", width);
    await page.close();
  }
  assert.deepEqual(errors, []);
} finally {
  await browser.close();
}
