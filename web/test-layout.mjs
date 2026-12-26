// Isolated browser regression with archived data. No calls to Stellar.
import {chromium} from "playwright";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
const {presets} = JSON.parse(readFileSync("src/data/snapshots.json"));
const browser = await chromium.launch({channel:"chrome"});
try {
 for (const width of [390,840,1024,1440]) {
  const p = await browser.newPage({viewport:{width,height:930}});
  p.setDefaultTimeout(5000);
  // Exercise a sub-segment breach on an otherwise identical fixture.
  const sample = structuredClone(presets[0].report);
  const limit = sample.limits.find(c=>c.status==="FAIL");
  Object.assign(limit,{measured:16620,overage:236,utilization_pct:101.44});
  // Synthetic reverse direction for UI labelling only. The Rust suite runs real replays.
  const pair = structuredClone(presets.find(x => x.id === "oz_752_racy").report);
  pair.concurrency.order_traces = ["A -> B", "B -> A"].map(tested_order =>
    ({...pair.concurrency, tested_order, summary:"Layout fixture"}));
  await p.route("**/api/analyze", route=>route.fulfill({
    json:route.request().postDataJSON().concurrency ? pair : sample
  }));
  await p.goto(process.env.REDLINE_URL || "http://127.0.0.1:8787");
  await p.getByText("API connected").waitFor();
  await p.getByText("Resource limits",{exact:true}).click();
  const row = p.locator(".limit-grid .row-fail").first();
  await row.scrollIntoViewIfNeeded();
  assert.ok((await row.boundingBox()).height<420);
  assert.ok(await p.locator(".limit-grid").evaluate(el=>el.scrollWidth<=el.parentElement.clientWidth+1));
  if(width===840 && process.env.PREVIEW_DIR)
    await p.screenshot({path:process.env.PREVIEW_DIR+"/rl-limits.png"});
  await p.getByText("CPU and memory profile",{exact:true}).click();
  assert.ok(await p.locator(".profile-grid").evaluate(el => el.scrollWidth <= el.parentElement.clientWidth + 1));
  const percentages=await p.locator(".panel[aria-label*=profiler] tbody td:last-child").allTextContents();
  const sum=percentages.reduce((n,v)=>n+parseFloat(v),0);
  assert.ok(sum>0 && sum<=100.05);
  await p.getByRole("tab",{name:"Custom inspector"}).click();
  await p.getByText("Run preflight check").click();
  await p.locator(".segments .excess").first().waitFor();
  assert.equal(await p.locator(".segments .excess").count(),1);
  await p.getByRole("tab",{name:"Two callers"}).click();
  assert.equal(await p.locator(".outcomes").count(),0);
  await p.getByLabel(/Caller B arguments/).waitFor();
  await p.getByLabel(/Also test reverse/).check();
  await p.getByText("Run preflight check").click();
  const directions=p.locator(".direction");
  await directions.last().waitFor();
  assert.equal(await directions.count(),2);
  assert.match(await p.locator(".outcomes").innerText(), /A ONLY/i);
  const diagnostics = await directions.first().locator(".code-block.trap").last().textContent();
  assert.equal(diagnostics.split("Storage(ExceededLimit)").length,2);
  for (const [index, caller] of ["B","A"].entries()) {
    const text=await directions.nth(index).innerText();
    assert.ok(text.includes("Replay "+caller+" on S1"));
    assert.ok(text.includes("TRAPPED"));
  }
  assert.ok(await p.evaluate(()=>document.body.scrollWidth<=innerWidth));
  await p.locator(".evidence > summary").click();
  await p.locator(".keys > summary").click();
  assert.match(await p.locator(".keys pre").innerText(), /RoleCount/);
  await p.getByRole("tab",{name:"Single call"}).click();
  assert.equal(await directions.count(),0);
  await p.getByText("Clear inputs").click();
  for (const id of ["rl-source","rl-contract","rl-fn"]) assert.equal(await p.locator("#"+id).inputValue(),"");
  await p.getByRole("tab",{name:"Two callers"}).click();
  assert.equal(await p.locator("#rl-source-b").inputValue(),"");
  console.log(width,"fixture layout passed, top 8 memory share",sum.toFixed(2));
  await p.close();
 }
} finally {await browser.close()}
