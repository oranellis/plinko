// End to end checks of the client in a real browser against a running server, see run.sh
import puppeteer from "puppeteer-core";

const base = process.env.PLINKO_URL ?? "http://127.0.0.1:3411";
const browser = await puppeteer.launch({ executablePath: process.env.CHROMIUM ?? "chromium", args: ["--no-sandbox"], headless: true });
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const errors = [];
async function session(width = 1280, height = 800, touch = false) {
  const context = await browser.createBrowserContext();
  const page = await context.newPage();
  await page.setViewport({ width, height, isMobile: touch, hasTouch: touch });
  page.on("pageerror", (e) => errors.push(e.message));
  page.on("console", (m) => { if (m.type() === "error" && !m.text().includes("401")) errors.push(m.text()); });
  return page;
}
const click = (page, label) => page.evaluate((label) => {
  const same = (b) => [b.textContent.trim(), b.title, b.getAttribute("aria-label")].includes(label);
  const b = [...document.querySelectorAll("button, a")].find((b) => same(b) && b.offsetParent !== null);
  if (!b) throw new Error("no button " + label); b.click();
}, label);
// the plus of the toolbar lists what can be added once it is clicked
const add = async (page, label) => { await click(page, "Add"); await click(page, label); };
const fill = async (page, selector, text) => {
  await page.focus(selector);
  await page.keyboard.down("Control"); await page.keyboard.press("A"); await page.keyboard.up("Control");
  await page.keyboard.type(text);
};
const text = (page) => page.evaluate(() => document.body.innerText.replace(/\n+/g, " | "));
async function login(page, email, password) {
  await page.goto(`${base}/#/plans`, { waitUntil: "networkidle0" });
  await page.waitForSelector("input[type=email]");
  await page.type("input[type=email]", email);
  await page.type("input[type=password]", password);
  await page.click("button[type=submit]");
  await page.waitForSelector(".shell");
  await sleep(800);
}
const expect = (cond, what) => { console.log(cond ? "ok  " : "FAIL", what); if (!cond) process.exitCode = 1; };

const a = await session();
await login(a, "admin@example.com", "password123");
expect(await a.evaluate(() => location.hash === "#/plans/all" && !!document.querySelector(".switcher")), "the plans first open over all plans, with the plans to pick from");
await click(a, "New Plan"); await sleep(200);
await a.type(".modal input[type=text]", "Collab plan");
await a.click(".modal button[type=submit]");
// all plans has a chart too, so the new plan's address is what shows it opened
await a.waitForFunction(() => /^#\/plans\/[A-Za-z0-9_-]{8}$/.test(location.hash));
await add(a, "Add task"); await a.waitForSelector("textarea.namebox");
await fill(a, "textarea.namebox", "Design");
await click(a, "Save"); await a.waitForFunction(() => !document.querySelector(".namebox"));
await sleep(1000);

// tapping a row in the chart selects it, and its bar opens the editor
// the chart opens on today, and the new task's bar is somewhere in its first lanes, so tap along
// them until one opens it
const box = await a.evaluate(() => { const r = document.querySelector("canvas.gantt").getBoundingClientRect(); return { x: r.x, y: r.y, w: r.width }; });
for (const lane of [0, 1, 2]) {
  for (let x = 20; x < box.w - 20 && !(await a.$(".contextbar")); x += 12) {
    await a.mouse.click(box.x + x, box.y + 64 + 40 * lane + 20);
    await sleep(40);
  }
}
expect(await a.evaluate(() => !!document.querySelector(".contextbar")), "tapping a row in the chart shows its bar");
await click(a, "Edit");
await sleep(300);
expect(await a.evaluate(() => !!document.querySelector(".infopanel.docked textarea.namebox")), "the bar's pencil docks it with the name to edit");
await a.hover(".editswitch"); await sleep(200);
await click(a, "Cancel");
// dragging pans, the wheel zooms: the day labels change
const before = await a.screenshot({ encoding: "base64" });
await a.mouse.move(box.x + 500, box.y + 200);
await a.mouse.down(); await a.mouse.move(box.x + 300, box.y + 200, { steps: 5 }); await a.mouse.up();
const panned = await a.screenshot({ encoding: "base64" });
expect(before !== panned, "dragging pans the chart");
await a.evaluate(() => document.querySelector("canvas.gantt").dispatchEvent(new WheelEvent("wheel", { deltaY: 400, ctrlKey: true, bubbles: true, clientX: 500, clientY: 300 })));
await sleep(200);
const zoomed = await a.screenshot({ encoding: "base64" });
expect(panned !== zoomed, "ctrl and the wheel zoom");
// a plain wheel or trackpad is the page's own scrolling, which the chart follows
const across = () => a.evaluate(() => document.querySelector(".ganttscroll").scrollLeft);
const wasAcross = await across();
const unwheeled = await a.screenshot({ encoding: "base64" });
await a.mouse.move(box.x + 400, box.y + 200);
await a.mouse.wheel({ deltaX: 300 }); await sleep(400);
expect(await across() > wasAcross && unwheeled !== await a.screenshot({ encoding: "base64" }), "a sideways wheel scrolls the page, and the chart with it");

// a second window of the same person sees changes live
const b = await session();
await login(b, "admin@example.com", "password123");
await b.evaluate(() => document.querySelector("a.card:not(.allcard)").click());
await b.waitForSelector(".plan");
await click(b, "View options"); await click(b, "List view");
await b.waitForFunction(() => document.body.innerText.includes("Design"), { timeout: 5000 }).catch(() => {});
expect((await text(b)).includes("Design"), "a second window shows the task");
await click(a, "View options"); await click(a, "List view"); await sleep(300);
await a.evaluate(() => [...document.querySelectorAll("button.item")][0].click());
await a.waitForSelector("textarea.namebox");
await fill(a, "textarea.namebox", "Design v2");
await click(a, "Save"); await sleep(1500);
expect((await text(b)).includes("Design v2"), "a rename in one window shows in the other without reloading");

// a member sees nothing until they are put in the plan
await a.goto(`${base}/#/people`); await sleep(600);
await click(a, "New User"); await a.waitForSelector(".modal form");
const inputs = await a.$$(".modal input");
await inputs[0].type("Mia Member"); await inputs[1].type("mia@example.com"); await inputs[3].type("mia-password-1");
await a.click(".modal button[type=submit]"); await sleep(1500);
const m = await session(390, 780);
await login(m, "mia@example.com", "mia-password-1");
expect((await text(m)).includes("not in any plans"), "a member with no plans sees none");
await a.evaluate(() => document.querySelector("a[href='#/']").click()); await sleep(400);
await a.evaluate(() => document.querySelector("a.card:not(.allcard)").click()); await a.waitForSelector(".plan");
await click(a, "Plan settings"); await sleep(500);
await a.focus(".addpeople input.search"); await a.keyboard.type("Mia");
await a.keyboard.press("Enter"); await sleep(1500);
expect((await text(m)).includes("Collab plan"), "adding the member to the plan shows it to them live");

// a default start node: no start date in the settings, and new items depend on the node
expect(!(await text(a)).includes("Start Date"), "plan settings have no start date");
await a.evaluate(() => [...document.querySelectorAll("button.picker")].find((b) => b.textContent.includes("Add an item")).click());
await a.waitForSelector(".popover");
await a.evaluate(() => [...document.querySelectorAll(".popover li button")].find((b) => b.textContent === "Design v2").click());
await sleep(800);
await a.keyboard.press("Escape"); await sleep(400);
await add(a, "Add task"); await a.waitForSelector("textarea.namebox");
expect(await a.evaluate(() => document.querySelector(".draftcard-knob.before").getAttribute("aria-label").includes("(1 linked)")), "a new item depends on the default start node");

// on a phone nothing is wider than the screen, My Tasks opens every plan with only your items,
// and the add menu goes away when it is tapped off
const phone = await session(390, 780, true);
await login(phone, "admin@example.com", "password123");
const overflow = await phone.evaluate(() => [document.documentElement.scrollWidth, window.innerWidth, [...document.querySelectorAll(".home *")].filter((e) => e.getBoundingClientRect().right > window.innerWidth + 1 && !e.closest(".upcoming-scroll")).length]);
expect(overflow[0] <= overflow[1] && overflow[2] === 0, "the home page fits the screen on a phone");
await phone.goto(`${base}/#/people`); await sleep(800);
await click(phone, "My Tasks ›"); await sleep(800);
expect(await phone.evaluate(() => location.hash === "#/plans/all" && document.querySelector("button[aria-label='View options']").classList.contains("lit")), "My Tasks opens every plan with only your items");
// the plans open over the chart from its burger
await phone.goto(`${base}/#/plans`); await sleep(500);
await phone.tap(".toolbar button[aria-label=Plans]"); await sleep(300);
await phone.evaluate(() => document.querySelector("a.card:not(.allcard)").click()); await phone.waitForSelector(".plan");
await phone.tap("button[aria-label=Add]"); await sleep(300);
expect(!!(await phone.$(".addpop")), "the add menu opens on a tap");
await phone.touchscreen.tap(200, 500); await sleep(300);
expect(!(await phone.$(".addpop")), "the add menu closes when tapped off");
// the keys: with nothing selected the arrows scroll the chart, and enter selects the first item
const k = await session();
await login(k, "admin@example.com", "password123");
await k.evaluate(() => document.querySelector("a.card:not(.allcard)").click()); await k.waitForSelector(".plan");
await sleep(800);
const still = await k.screenshot({ encoding: "base64" });
for (let i = 0; i < 4; i++) await k.keyboard.press("ArrowRight");
await sleep(300);
expect(still !== await k.screenshot({ encoding: "base64" }) && !(await k.$(".contextbar")), "the arrows scroll the chart while nothing is selected");
// one press eases the chart along, then it comes to rest
await k.keyboard.press("ArrowLeft"); await sleep(80);
const easing = await k.screenshot({ encoding: "base64" });
await sleep(500);
const rested = await k.screenshot({ encoding: "base64" });
await sleep(300);
expect(easing !== rested && rested === await k.screenshot({ encoding: "base64" }), "an arrow eases the chart along and then stops");
await k.keyboard.press("Enter"); await sleep(300);
expect(!!(await k.$(".contextbar")), "enter selects the first item");
// holding ctrl on its own shows the keys of the buttons with no letter of them, ctrl+k does not
const badges = () => k.evaluate(() => [...document.querySelectorAll(".keybadge.shown")].map((b) => b.textContent));
await k.keyboard.down("Control"); await sleep(400);
const held = await badges();
await k.keyboard.up("Control"); await sleep(200);
expect(held.includes("t") && held.includes("e") && held.includes("?"), "holding ctrl shows the keys of the buttons");
expect((await badges()).length === 0, "letting go of ctrl hides them");
await k.keyboard.down("Control"); await k.keyboard.press("k"); await sleep(400);
expect((await badges()).length === 0, "ctrl+k shows no badges");
await k.keyboard.up("Control"); await k.keyboard.press("Escape"); await sleep(200);
// plans: n makes one, ctrl+enter sends it from its name box, and f stars the card with focus
await k.goto(`${base}/#/plans`); await sleep(600); await k.keyboard.press("p"); await sleep(300);
await k.keyboard.press("n"); await sleep(300);
await k.keyboard.type("Keyed plan");
await k.keyboard.down("Control"); await k.keyboard.press("Enter"); await k.keyboard.up("Control");
await k.waitForSelector(".plan", { timeout: 3000 }).catch(() => {});
expect(await k.evaluate(() => /^#\/plans\/[A-Za-z0-9_-]{8}$/.test(location.hash)), "n and ctrl+enter make a plan and open it");
await k.goto(`${base}/#/plans`); await sleep(600); await k.keyboard.press("p"); await sleep(300);
const stars = () => k.evaluate(() => document.querySelectorAll(".star.on").length);
const starred = await stars();
await k.keyboard.press("j"); await k.keyboard.press("l"); await k.keyboard.press("f"); await sleep(600);
expect(await stars() === starred + 1 && await k.evaluate(() => document.activeElement.matches("a.card")), "j and l move between the cards, and f stars one, keeping focus");
// v and l show the list, j moves down it, and , opens and closes the plan's settings
await k.evaluate(() => [...document.querySelectorAll("a.card")].find((a) => a.textContent.includes("Collab plan")).click());
await k.waitForSelector(".plan"); await sleep(600);
await k.keyboard.press("v"); await sleep(200); await k.keyboard.press("l"); await sleep(500);
await k.keyboard.press("j"); await sleep(200);
expect(await k.evaluate(() => location.hash.endsWith("/list") && document.activeElement.matches("ul.items button.item")), "v and l show the list, and j moves onto its first row");
await k.keyboard.press("v"); await sleep(200); await k.keyboard.press("l"); await sleep(500);
await k.keyboard.press(","); await sleep(500);
expect(await k.evaluate(() => location.hash.endsWith("/settings")), ", shows the plan's settings");
await k.keyboard.press(","); await sleep(500);
expect(await k.evaluate(() => /^#\/plans\/[A-Za-z0-9_-]{8}$/.test(location.hash)), ", again closes them");
// people: u makes a user, and in someone's window h opens their hours
const windows = () => k.evaluate(() => [...document.querySelectorAll(".modal")].map((m) => m.getAttribute("aria-label")));
await k.goto(`${base}/#/people`); await sleep(800);
await k.keyboard.press("u"); await sleep(300);
expect((await windows()).includes("New User"), "u opens a new user");
await k.keyboard.press("Escape"); await sleep(300);
await k.keyboard.press("j"); await k.keyboard.press("Enter"); await sleep(400);
await k.keyboard.press("h"); await sleep(400);
expect((await windows()).length === 2 && (await windows())[1].startsWith("Hours of"), "j and enter open someone, and h their hours");
await k.keyboard.press("Escape"); await k.keyboard.press("Escape"); await sleep(300);
// settings: a field's key puts focus in it and escape gives it back, a switch's key flips it
await k.goto(`${base}/#/preferences`); await sleep(600);
await k.keyboard.press("n"); await sleep(200);
const inName = await k.evaluate(() => document.activeElement.matches(".field input"));
await k.keyboard.press("Escape"); await sleep(200);
expect(inName && await k.evaluate(() => document.activeElement === document.body), "n goes into the display name, and escape back out");
// a token for an agent is made in preferences, shown once, signs in to /mcp alone, and is revoked
await k.keyboard.press("t"); await sleep(150); await k.keyboard.type("Test agent");
await k.evaluate(() => [...document.querySelectorAll(".tokens button")].find((b) => b.textContent === "Make Token").click());
await k.waitForSelector(".tokens .newtoken"); await sleep(300);
const agentToken = await k.evaluate(() => document.querySelector(".tokens .newtoken .tokentext").textContent);
expect(/^plinko_[0-9a-f]{64}$/.test(agentToken) && /Test agent.*Reads and tries.*never used/s.test(await k.evaluate(() => document.querySelector(".tokens .tokenlist").innerText)), "a token for an agent is made, shown once, and listed as reading only");
const mcp = async (method, params, token = agentToken) => {
  const response = await fetch(`${base}/mcp`, { method: "POST", headers: { "content-type": "application/json", authorization: `Bearer ${token}` }, body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }) });
  return { status: response.status, body: response.status === 200 ? await response.json() : null };
};
{
  const listed = await mcp("tools/list", {});
  const overview = await mcp("tools/call", { name: "overview", arguments: {} });
  expect(listed.status === 200 && listed.body.result.tools.some((t) => t.name === "apply_update") && overview.body.result.structuredContent.plans.some((p) => p.name === "Collab plan"), "the token signs an agent in to /mcp, which sees the plans its user does");
}
await k.reload(); await k.waitForSelector(".tokens .tokenlist li strong"); await sleep(300);
expect(/last used/.test(await k.evaluate(() => document.querySelector(".tokens .tokenlist").innerText)), "the token says when it was last used");
await k.evaluate(() => [...document.querySelectorAll(".tokens .tokenlist button")].find((b) => b.textContent === "Revoke").click()); await sleep(500);
expect((await mcp("ping", {})).status === 401 && /No tokens yet/.test(await k.evaluate(() => document.querySelector(".tokens .tokenlist").innerText)), "a revoked token signs in no more");
// the plans find one by name
await k.goto(`${base}/#/plans`); await sleep(500); await k.keyboard.press("p"); await sleep(300);
await k.keyboard.press("/"); await k.keyboard.type("collab"); await k.keyboard.press("Enter"); await sleep(600);
expect(await k.evaluate(() => /^#\/plans\/[A-Za-z0-9_-]{8}$/.test(location.hash) && !document.querySelector(".switcher") && document.body.innerText.includes("Collab plan")), "p, / and a name show that plan, closing the plans");
await k.waitForSelector(".plan"); await sleep(600);
await k.keyboard.press(","); await sleep(600);
const isPublic = () => k.evaluate(() => document.querySelector(".toggle[data-key=u]")?.getAttribute("aria-checked"));
const was = await isPublic();
await k.keyboard.press("u"); await sleep(600);
expect(was !== null && await isPublic() !== was, "u makes the plan public, or private");
await k.keyboard.press("u"); await sleep(400);
// workers: a adds a row with its kinds listed, the placeholder first, and escape takes it away;
// p, o and l make the marked one each kind, and giving up a pick leaves it as it was
await k.keyboard.press(","); await sleep(500);
await k.keyboard.press("/"); await k.keyboard.type("Design"); await k.keyboard.press("Enter"); await sleep(500);
await k.keyboard.press("e"); await sleep(500); await k.keyboard.press("w"); await sleep(300);
const workers = () => k.evaluate(() => [...document.querySelectorAll(".workerwin .field:first-child .row .picker")].map((p) => p.textContent.replace("▾", "").trim()));
const first = await workers();
await k.keyboard.press("a"); await sleep(300);
const kinds = await k.evaluate(() => [...document.querySelectorAll(".kindmenu button")].map((b) => (b.classList.contains("at") ? "*" : "") + b.textContent.trim()));
await k.keyboard.press("Escape"); await sleep(300);
expect(kinds.join() === "*Placeholder,Person,Collection" && (await workers()).length === first.length, "a lists a new worker's kinds, the placeholder marked, and escape takes it away");
await k.keyboard.press("a"); await sleep(300); await k.keyboard.press("Enter"); await sleep(300);
await k.keyboard.press("a"); await sleep(300); await k.keyboard.press("p"); await sleep(300);
expect((await workers()).slice(first.length).join() === "Placeholder,Placeholder", "a task can ask for several placeholders");
await k.keyboard.press("l"); await sleep(400);
const collecting = !!(await k.$(".modal"));
await k.keyboard.press("Escape"); await sleep(300);
await k.keyboard.press("o"); await sleep(400);
const picking = !!(await k.$(".popover input.search"));
await k.keyboard.press("Escape"); await sleep(300);
expect(collecting && picking && (await workers()).at(-1) === "Placeholder", "l and o open the collection window and the person list, and giving up leaves the placeholder");
await k.keyboard.press("l"); await k.waitForSelector(".collectwin");
await k.evaluate(() => [...document.querySelectorAll(".collectwho .segmented button")].find((b) => b.textContent === "Everyone who matches").click()); await sleep(200);
await k.evaluate(() => [...document.querySelectorAll(".collectwin .choicebar button")].find((b) => b.textContent === "Use").click()); await sleep(400);
expect((await workers()).at(-1) === "All of Everyone", "a collection can ask for everyone who matches rather than one of them");
await k.keyboard.press("Escape"); await sleep(200); await k.keyboard.press("Enter"); await sleep(800);

// groups: a plan takes in a group's people, who leave and join by name while it does, and taking
// it off takes out whoever it alone put in
const g = await session();
await login(g, "admin@example.com", "password123");
await g.goto(`${base}/#/people`); await sleep(800);
await click(g, "New Group"); await g.waitForSelector(".modal form");
await g.type(".modal .field input", "Crew");
await g.type(".modal input.search", "Mia"); await g.keyboard.press("Enter");
await g.click(".modal button[type=submit]"); await sleep(1000);
await g.goto(`${base}/#/plans`); await sleep(600); await g.keyboard.press("p"); await sleep(300);
await g.evaluate(() => [...document.querySelectorAll("a.card")].find((a) => a.textContent.includes("Collab plan")).click());
await g.waitForSelector(".plan"); await click(g, "Plan settings"); await sleep(500);
const tiles = () => g.evaluate(() => [document.querySelectorAll(".planpeople .facetile").length, document.querySelectorAll(".planpeople .facetile.bygroup").length]);
const [people] = await tiles();
await g.evaluate(() => [...document.querySelectorAll("button.picker")].find((b) => b.textContent.includes("Add a group")).click());
await g.waitForSelector(".popover");
await g.evaluate(() => [...document.querySelectorAll(".popover li button")].find((b) => b.textContent === "Crew").click());
await sleep(1000);
expect((await tiles()).join() === `${people},1`, "a group taken in marks the people it puts in");
await m.evaluate((at) => { location.hash = at; }, await g.evaluate(() => location.hash)); await sleep(1000);
expect((await text(m)).includes("Leave (explicit)"), "someone in by name and through a group leaves by name");
await click(m, "Leave (explicit)"); await sleep(1000);
expect((await text(m)).includes("Join (explicit)"), "leaving by name keeps them in through the group, to join by name again");
await click(g, "Take the group off"); await sleep(1000);
expect((await tiles()).join() === `${people - 1},0`, "taking the group off takes out whoever it alone put in");

// all plans: the view menu's a folds every plan, and then opens them all again
await g.goto(`${base}/#/plans/all`); await sleep(800); await g.keyboard.press("Escape"); await sleep(400);
const open = await g.screenshot({ encoding: "base64" });
await g.keyboard.press("v"); await sleep(200);
const offered = (await text(g)).includes("Collapse All");
await g.keyboard.press("a"); await sleep(500);
const folded = await g.screenshot({ encoding: "base64" });
await g.keyboard.press("v"); await sleep(200);
expect(offered && open !== folded && (await text(g)).includes("Expand All"), "v and a collapse every plan, and the menu then offers to expand them");
await g.keyboard.press("a"); await sleep(500);
expect(open === await g.screenshot({ encoding: "base64" }), "and a again expands them");

// requirements: a spec with two levels, requirements written one after another with the keys, and
// a link that shows what is connected in the side column
const r = await session();
await login(r, "admin@example.com", "password123");
await r.goto(`${base}/#/specs`); await sleep(600);
await r.keyboard.press("n"); await r.waitForSelector(".modal form");
await r.type(".modal input[type=text]", "Rover");
await r.click(".modal button[type=submit]");
await r.waitForFunction(() => /^#\/specs\/[A-Za-z0-9_-]{8}\/settings$/.test(location.hash));
await sleep(400);
for (const level of ["Mission", "System"]) {
  await r.type("input[placeholder^='New level']", level); await r.keyboard.press("Enter"); await sleep(500);
}
expect(await r.evaluate(() => document.querySelectorAll(".levelrow").length) === 2, "levels are added in the spec's settings");
const specAt = await r.evaluate(() => location.hash.replace("/settings", ""));
await r.goto(`${base}/${specAt}`); await sleep(600);
expect(await r.evaluate(() => !!document.querySelector(".reqcol.centre .emptyslot")), "an empty level has a space to add to");
expect(await r.evaluate(() => document.querySelector(".reqcol.centre .colhead .small")?.textContent === "0 of 0"), "an empty level counts nothing, its space to add to aside");
await r.keyboard.press("j"); await r.keyboard.press("Enter"); await r.waitForSelector(".reqeditor textarea");
await r.keyboard.type("The rover shall cross the crater"); await r.keyboard.press("Enter"); await sleep(800);
await r.keyboard.type("The rover shall send pictures home"); await r.keyboard.press("Enter"); await sleep(800);
await r.keyboard.press("Escape"); await sleep(300);
const keys = () => r.evaluate(() => [...document.querySelectorAll(".reqcol.centre .reqkey")].map((k) => k.textContent));
expect((await keys()).join() === "MIS-1,MIS-2", "enter saves a requirement and starts the next, each with the next key");
// down a level, write one, and pick its parent on the left
await r.keyboard.press("l"); await sleep(300);
await r.keyboard.press("j"); await r.keyboard.press("Enter"); await r.waitForSelector(".reqeditor textarea");
await r.keyboard.type("The wheels shall climb 30 degrees"); await r.keyboard.press("Enter"); await sleep(800);
await r.keyboard.press("Escape"); await sleep(300);
await r.keyboard.press("k"); await r.keyboard.press("Enter"); await sleep(200);
await r.keyboard.press("p"); await sleep(300);
expect(await r.evaluate(() => document.querySelectorAll(".reqcol.up .reqrow").length) === 2, "picking parents shows every requirement above");
await r.keyboard.press("j"); await r.keyboard.press(" "); await sleep(800);
await r.keyboard.press("Escape"); await sleep(300);
const leftKeys = () => r.evaluate(() => [...document.querySelectorAll(".reqcol.up .reqkey")].map((k) => k.textContent).join());
expect(await leftKeys() === "MIS-1", "once linked, the left column shows only its parent");
await r.keyboard.press("h"); await sleep(300);
const rightKeys = await r.evaluate(() => [...document.querySelectorAll(".reqcol.down .reqkey")].map((k) => k.textContent).join());
expect(rightKeys === "SYS-1", "moving up a level keeps it selected, and its parent's children show on the right");

// the highlight stays on what a search shows, and escape lets go of it, showing every level whole
await r.keyboard.press("Escape"); await sleep(200);
await r.keyboard.press("/"); await r.keyboard.type("pictures"); await sleep(400);
const atKeys = () => r.evaluate(() => [...document.querySelectorAll(".reqcol.centre .reqrow")].filter((row) => row.classList.contains("at")).map((row) => row.querySelector(".reqkey").textContent).join());
expect(await atKeys() === "", "a search highlights nothing until a step");
await r.keyboard.press("Enter"); await sleep(300);
expect(await atKeys() === "MIS-2", "a step from the search highlights the first it shows");
await r.evaluate(() => { const box = document.querySelector(".colsearch input"); box.value = ""; box.dispatchEvent(new Event("input", { bubbles: true })); box.blur(); }); await sleep(300);
await r.keyboard.press("Escape"); await sleep(300);
expect(await r.evaluate(() => !document.querySelector(".reqcol.centre .reqrow.at") && document.querySelectorAll(".reqcol.down .reqrow").length === 1), "escape lets go of the highlight, and the level below shows whole");

// a selected requirement's card: its pencil starts editing, its owner is chosen by face, its
// document is written in a window of its own, and the tick saves it all
{
  // the last row, as the first may be highlighted already
  const row = async () => (await r.$$(".reqcol.centre .reqrow .reqstatement")).pop();
  await (await row()).click(); await sleep(300);
  expect(!(await r.$(".reqcard")) && !!(await r.$(".reqcol.centre .reqrow.at")), "a first click on a requirement highlights it");
  await (await row()).click(); await sleep(300);
  expect(!!(await r.$(".reqcard")), "and a second opens its card");
  await (await row()).click(); await sleep(300);
  expect(!(await r.$(".reqcard")), "and a third closes it");
  await r.keyboard.press("Escape"); await sleep(300);
  const first = await r.$(".reqcol.centre .reqrow .reqstatement");
  await first.click({ clickCount: 1 }); await first.click({ clickCount: 2 }); await sleep(400);
  expect(!!(await r.$(".reqcard")) && !(await r.$(".reqcard.editing")) && !(await r.$(".reqeditor")), "a double click opens it without editing it");
}
expect(await r.evaluate(() => document.querySelector(".reqcard .ownerbtn").disabled), "out of editing, the card is shown only");
await r.evaluate(() => document.querySelector(".reqcard button[aria-label='Edit it']").click()); await r.waitForSelector(".reqcard.editing");
expect(await r.evaluate(() => !!document.querySelector(".specpage .modestack .mode")), "editing shows the pencil at the top left");
await r.evaluate(() => document.querySelector(".reqcard .ownerbtn").click()); await r.waitForSelector(".ownermenu");
await r.evaluate(() => [...document.querySelectorAll(".ownermenu button")].find((b) => b.textContent.includes("Admin")).click()); await sleep(200);
await r.evaluate(() => document.querySelector(".reqcard button[aria-label='Its document']").click()); await r.waitForSelector(".modal .docadd");
await r.evaluate(() => document.querySelector(".modal .docadd").click()); await r.waitForSelector(".docarea");
await r.keyboard.type("It must **work** at night");
await r.keyboard.down("Control"); await r.keyboard.press("Enter"); await r.keyboard.up("Control"); await sleep(300);
expect(await r.evaluate(() => document.querySelector(".modal .docblock strong")?.textContent === "work"), "a paragraph written in Markdown shows rendered");
expect(await r.evaluate(() => {
  const body = document.querySelector(".modal .body").getBoundingClientRect(), view = document.querySelector(".modal .docview").getBoundingClientRect();
  const note = document.querySelector(".modal .docwin > p.small").getBoundingClientRect();
  return view.top - body.top < 40 && note.top >= view.bottom && note.top - view.bottom < 30 && view.width > body.width / 2;
}), "the document window shows it rendered from the top, its note under it, as wide as the window");
expect(!(await r.$(".modal .doctools")), "with no buttons to format it, as it is written in plain Markdown");
await (await r.$(".modal .docview")).click(); await r.waitForSelector(".modal .docarea");
expect(await r.evaluate(() => document.querySelector(".modal .docarea").value === "It must **work** at night"), "a click on it opens the whole of it as text");
await r.keyboard.down("Control"); await r.keyboard.press("End"); await r.keyboard.up("Control");
await r.keyboard.type("\n\n# Notes\n\n- one");
await (await r.$(".modal .docwin > p.small")).click(); await sleep(300);
expect(await r.evaluate(() => !document.querySelector(".modal .docarea") && document.querySelector(".modal .docview h1")?.textContent === "Notes" && !!document.querySelector(".modal .docview strong") && document.querySelector(".modal .docview li")?.textContent === "one"), "a click outside the text shows all of it rendered");
await r.evaluate(() => document.querySelector(".modal button[aria-label='Close']")?.click() ?? document.activeElement?.blur()); await sleep(200);
if (await r.$(".modal")) { await r.keyboard.press("Escape"); await sleep(200); }
await r.evaluate(() => document.querySelector(".reqcard button[aria-label='Its data']").click()); await r.waitForSelector(".datawin");
await r.evaluate(() => document.querySelector(".datawin .addblock button").click()); await sleep(100);
await r.evaluate(() => [...document.querySelectorAll(".datawin .blockmenu button")].find((b) => b.textContent === "Links").click()); await sleep(300);
expect(await r.evaluate(() => {
  const block = document.querySelector(".datawin .reqblock").getBoundingClientRect(), note = document.querySelector(".datawin > p.small").getBoundingClientRect();
  const body = document.querySelector(".modal .body");
  return note.top >= block.bottom && block.left - body.getBoundingClientRect().left >= 12 && getComputedStyle(body).overflowY === "auto";
}), "a requirement's data shows its blocks in a column, with what saves them below");
await r.keyboard.press("Escape"); await sleep(200);
if (await r.$(".modal")) { await r.evaluate(() => document.querySelector(".modal button[aria-label='Close']")?.click()); await sleep(200); }
await r.evaluate(() => document.querySelector(".reqcard button[aria-label='Save']").click()); await sleep(800);
expect(await r.evaluate(() => !document.querySelector(".reqcard.editing") && /work at night/.test(document.querySelector(".reqcard .cardpreview").textContent) && document.querySelector(".reqcard .ownername").textContent === "Admin"), "the tick saves its owner and document together");
await r.evaluate(() => document.activeElement?.blur()); await r.keyboard.press("s"); await r.keyboard.press("c");
await r.waitForSelector(".completewindow");
await r.evaluate(() => document.querySelector(".completewindow .addblock button").click()); await sleep(100);
await r.evaluate(() => [...document.querySelectorAll(".completewindow .blockmenu button")].find((b) => b.textContent === "Plan Work").click()); await sleep(600);
await r.evaluate(() => [...document.querySelectorAll(".completewindow button.picker")].find((b) => b.textContent.includes("item of a plan")).click());
await r.waitForSelector(".popover input.search"); await r.keyboard.type("Design"); await r.keyboard.press("Enter"); await sleep(800);
expect(await r.evaluate(() => /Design v2.*Not started/s.test(document.querySelector(".completewindow .worklist")?.innerText ?? "")), "plan work added to what shows it complete shows how it stands");
await click(r, "Complete"); await sleep(800);
expect(await r.evaluate(() => !document.querySelector(".completewindow") && !!document.querySelector(".reqcol.centre .reqrow.done")), "complete marks it done at once");

// a requirement's history shows each change of it, and undoing one is a change of its own
await r.keyboard.press("e"); await r.waitForSelector(".reqeditor textarea");
await r.keyboard.down("Control"); await r.keyboard.press("A"); await r.keyboard.up("Control");
await r.keyboard.type("The rover shall cross any crater"); await r.keyboard.press("Enter"); await sleep(800);
await r.evaluate(() => document.querySelector(".reqcard button[aria-label='Its history']").click());
await r.waitForSelector(".entry"); await sleep(400);
expect(await r.evaluate(() => /cross the crater.*cross any crater/s.test(document.querySelector(".entry")?.innerText ?? "")), "the history shows a statement's change, before and after");
await r.evaluate(() => [...document.querySelectorAll(".entry button")].find((b) => b.textContent === "Undo").click()); await sleep(1200);
const statements = await r.evaluate(() => [...document.querySelectorAll(".entry")].length);
await r.evaluate(() => history.back()); await sleep(800);
expect(statements >= 2 && (await text(r)).includes("The rover shall cross the crater"), "undoing puts it back, as a new entry");

// the timeline comes in from the top; events are made in an editor of their own, their review
// set chosen there, a baseline picked on the board
const icon = (label) => r.evaluate((label) => document.querySelector(`.specicons button[aria-label='${label}']`).click(), label);
const track = () => r.evaluate(() => [...document.querySelectorAll(".trackevent:not(.now) .eventname")].map((b) => b.textContent).join(","));
const openEvent = async (name) => {
  if (!(await r.$(".timelinepop"))) { await icon("Timeline"); await r.waitForSelector(".timelinepop"); }
  await r.evaluate((name) => [...document.querySelectorAll(".trackevent .eventname")].find((b) => b.textContent === name).click(), name);
  await r.waitForSelector(".eventpage"); await sleep(300);
};
const backToTimeline = async () => { await r.evaluate(() => document.querySelector(".eventhead button[aria-label='Back to the timeline']").click()); await r.waitForSelector(".timelinepop"); await sleep(300); };
const newEvent = async (name) => {
  await click(r, "New Event"); await r.waitForSelector(".eventeditor input[data-key='n']"); await sleep(200);
  await r.type(".eventeditor input[data-key='n']", name);
};
await icon("Timeline"); await r.waitForSelector(".timelinepop");
await newEvent("SRR"); await r.keyboard.press("Enter"); await r.waitForSelector(".timelinepop"); await sleep(400);
await newEvent("CDR");
await r.evaluate(() => document.querySelector(".eventeditor button.addreview").click()); await r.waitForSelector(".kindchoice");
await r.evaluate(() => [...document.querySelectorAll(".kindchoice button")].find((b) => b.textContent.includes("Baseline")).click()); await sleep(200);
await click(r, "Pick on the Board"); await r.waitForSelector(".pickbanner");
expect(await r.evaluate(() => !document.querySelector(".reqcard") && !!document.querySelector(".reqcols.picking")), "picking on the board shows the requirements simply");
await r.evaluate(() => [...document.querySelectorAll(".pickbanner button")].find((b) => b.textContent.includes("The Whole of")).click());
await r.waitForSelector(".eventeditor .reviewrow.new");
expect(await r.evaluate(() => (document.querySelector(".eventeditor input[data-key='n']").value === "CDR") && /Baseline: Mission/.test(document.querySelector(".eventeditor .reviewset").innerText)), "what is picked joins the review set of the event being made, kept as it was");
await r.evaluate(() => document.querySelector(".eventeditor button[aria-label='Save']").click()); await r.waitForSelector(".timelinepop"); await sleep(500);
expect(await track() === "SRR,CDR", "events are added in order");
await openEvent("CDR");
await r.evaluate(() => [...document.querySelectorAll(".reviewrow .segmented button")].find((b) => b.textContent === "Freeze").click()); await sleep(600);
expect(await r.evaluate(() => [...document.querySelectorAll("button.primary")].find((b) => b.textContent === "Complete Event")?.disabled), "an event waits for those before it");
await backToTimeline(); await openEvent("SRR");
await click(r, "Sign Off"); await sleep(400);
expect((await text(r)).includes("Take Back My Sign Off"), "a sign off can be taken back");
await click(r, "Take Back My Sign Off"); await sleep(400);
expect(await r.evaluate(() => document.querySelectorAll(".signoffs li").length === 0), "taking it back takes it off the event");
await click(r, "Sign Off"); await sleep(400);
await click(r, "Complete Event"); await sleep(800);
expect(/Completed.*Chain head [0-9a-f]{64}/s.test(await text(r)), "a completed event shows the chain head it vouches for");
await backToTimeline(); await openEvent("CDR");
await click(r, "Complete Event"); await sleep(800);
await backToTimeline();
expect(await r.evaluate(() => document.querySelectorAll(".trackevent.done").length === 2 && parseFloat(document.querySelector(".trackfill").style.width) > 50), "the timeline fills as its events are completed");
expect(await r.evaluate(() => [...document.querySelectorAll(".trackevent .eventname")].map((b) => b.textContent).join(",")) === "SRR,CDR,Now", "now stands after the last completed event");
await r.keyboard.press("t"); await sleep(300);
expect(await r.evaluate(() => !document.querySelector(".timelinepop") && !!document.querySelector(".reqcol.centre .reqrow .frozen")), "t closes the timeline, and a requirement of a baselined level shows it");

// an edit targeted at an event waits on it, shown as it will be, and is made when it is completed
await icon("Timeline"); await r.waitForSelector(".timelinepop");
await newEvent("Rework"); await r.keyboard.press("Enter"); await r.waitForSelector(".timelinepop"); await sleep(400);
await r.keyboard.press("t"); await sleep(300);
const pickTarget = async (at, name) => {
  await r.evaluate((at) => document.querySelectorAll(".edittarget .picker")[at].click(), at);
  await r.waitForSelector(".timelinepop input.search"); await r.keyboard.type(name); await r.keyboard.press("Enter"); await sleep(500);
};
await pickTarget(0, "Rework");
expect(!!(await r.$(".timelinepop")) && /Edits kept here/.test(await r.evaluate(() => document.querySelector(".timelinepop").innerText)), "choosing where edits go brings up the timeline, which marks the event");
const below = await r.evaluate(() => { const c = document.querySelector(".reqcol.centre").getBoundingClientRect(); return [c.x + c.width / 2, c.bottom - 20]; });
await r.mouse.click(below[0], below[1]); await sleep(300);
expect(!(await r.$(".timelinepop")), "a click off the timeline closes it");
await r.evaluate(() => document.querySelector(".reqcol.centre .reqrow").click()); await sleep(200);
await r.keyboard.press("e"); await r.waitForSelector(".reqeditor textarea");
await r.keyboard.down("Control"); await r.keyboard.press("A"); await r.keyboard.up("Control");
await r.keyboard.type("The rover shall cross every crater"); await r.keyboard.press("Enter"); await sleep(800);
expect(await r.evaluate(() => document.querySelector(".reqcol.centre .reqrow.changed .reqstatement.diffed")?.textContent === "The rover shall cross every crater"), "an edit kept on an event shows, in bold blue, as the spec will be");
await r.keyboard.press("Escape"); await sleep(200);
await r.evaluate(() => document.querySelectorAll(".edittarget .picker")[0].click()); await r.waitForSelector(".timelinepop input.search"); await sleep(300);
expect(await r.evaluate(() => !document.querySelector(".popover") && document.querySelectorAll(".trackevent.done.dim").length === 2 && !!document.querySelector(".trackevent.at.target .dotbadge.edits")), "where edits go is chosen on the timeline, from where they go now, with what is completed faded");
await r.evaluate(() => document.querySelector(".trackevent.now .eventdot").click()); await sleep(500);
expect(await r.evaluate(() => !document.querySelector(".timelinepop input.search") && !!document.querySelector(".trackevent.now.target")), "now, on the timeline, is Ad Hoc");
expect(await r.evaluate(() => document.querySelector(".reqcol.centre .reqrow .reqstatement")?.textContent === "The rover shall cross the crater"), "the spec as it is now does not have it yet");
await openEvent("Rework");
expect(/Changes MIS-1 its statement to “The rover shall cross every crater”/.test(await text(r)), "the event's review set lists the change");
await r.evaluate(() => [...document.querySelectorAll(".reviewrow .segmented button")].find((b) => b.textContent === "Accept").click()); await sleep(600);
await click(r, "Complete Event"); await sleep(800);
await backToTimeline(); await r.keyboard.press("t");
await r.waitForSelector(".reqcol.centre .reqrow"); await sleep(300);
expect(await r.evaluate(() => document.querySelector(".reqcol.centre .reqrow .reqstatement")?.textContent === "The rover shall cross every crater"), "completing the event makes the change");
await pickTarget(1, "CDR");
expect(await r.evaluate(() => !!document.querySelector(".reqcol.centre .reqrow.changed .reqstatement.diffed")), "comparing with an earlier event shows what changed since");
await icon("History");
await r.waitForSelector(".spechistory .segmented");
await r.evaluate(() => [...document.querySelectorAll(".spechistory .segmented button")].find((b) => b.textContent === "By Event").click()); await sleep(400);
expect(/Rework.*Changes MIS-1.*Made/s.test(await r.evaluate(() => document.querySelector(".spechistory").innerText)), "the history by event lists each event's changes and what became of them");
await r.evaluate(() => [...document.querySelectorAll(".spechistory .segmented button")].find((b) => b.textContent === "As Made").click()); await sleep(400);
{
  const said = await r.evaluate(() => document.querySelector(".spechistory").innerText);
  expect(/Completed on .* by Admin/.test(said) && /Changes MIS-1 its statement to .*: accepted/.test(said), "the history says in words how an event changed");
  expect(!/\[\d+, \d+|"who":|"kind":/.test(said), "and shows no raw data of it");
}

// a level's cog opens its own settings
await icon("History"); await r.waitForSelector(".reqcol.centre .colhead .cog");
await r.evaluate(() => document.querySelector(".reqcol.centre .colhead .cog").click()); await r.waitForSelector(".levelwindow");
expect(await r.evaluate(() => /Settings/.test(document.querySelector(".modal").innerText) && !!document.querySelector(".levelwindow .segmented")), "a level's cog opens its settings");
await r.keyboard.press("Escape"); await sleep(300);
await r.keyboard.press(","); await r.waitForSelector(".specsettings", { timeout: 3000 }).catch(() => {});
expect(!!(await r.$(".specsettings")), ", opens the spec's settings from the keys");
await r.keyboard.press(","); await sleep(400);

// a milestone is tied to an event from the event's page, and lists it, read only, with the
// requirements that list it
await r.goto(`${base}/#/`); await sleep(600);
await r.evaluate(() => [...document.querySelectorAll("a.card:not(.allcard)")].find((c) => c.textContent.includes("Collab plan")).click());
await r.waitForSelector(".plan");
await add(r, "Add milestone"); await r.waitForSelector("textarea.namebox");
await fill(r, "textarea.namebox", "Design reviewed");
await click(r, "Save"); await sleep(1000);
// the list view, whichever view the person had last
if (!(await r.$("button.item"))) { await click(r, "View options"); await click(r, "List view"); await r.waitForSelector("button.item"); }
await r.evaluate(() => [...document.querySelectorAll("button.item")].find((b) => b.textContent.includes("Design reviewed")).click());
await r.waitForSelector(".contextbar");
await click(r, "Data"); await r.waitForSelector(".data .databar");
expect(await r.evaluate(() => !document.querySelector(".data .speclinks") && !document.querySelector(".tiesection")), "a milestone nothing in a spec links to shows nothing of the specs");
// a block's rows fit in the window, and a row just added takes the typing
await r.evaluate(() => [...document.querySelectorAll(".databar button")].find((b) => b.textContent.includes("Add block")).click()); await sleep(200);
await r.evaluate(() => [...document.querySelectorAll(".blockmenu button")].find((b) => b.textContent === "Links").click()); await r.waitForSelector(".data .block button.add");
await r.evaluate(() => document.querySelector(".data .block button.add").click()); await sleep(800);
await r.keyboard.type("Review notes"); await r.keyboard.press("Tab"); await r.keyboard.type("https://example.com/a/long/address/of/the/review/notes"); await r.keyboard.press("Tab"); await sleep(600);
expect(await r.evaluate(() => [...document.querySelectorAll(".data .block .row.line input")].map((i) => i.value).join(" ").includes("Review notes")), "a link just added takes what is typed");
expect(await r.evaluate(() => { const win = document.querySelector(".modal").getBoundingClientRect(); return [...document.querySelectorAll(".data .block .row.line > *")].every((e) => e.getBoundingClientRect().right <= win.right); }), "a link's row fits in the data window");
const openItem = async (name) => {
  await r.goto(`${base}/#/`); await sleep(600);
  await r.evaluate(() => [...document.querySelectorAll("a.card:not(.allcard)")].find((c) => c.textContent.includes("Collab plan")).click());
  await r.waitForSelector(".plan");
  if (!(await r.$("button.item"))) { await click(r, "View options"); await click(r, "List view"); await r.waitForSelector("button.item"); }
  await r.evaluate((name) => [...document.querySelectorAll("button.item")].find((b) => b.textContent.includes(name)).click(), name);
  await r.waitForSelector(".contextbar"); await sleep(300);
};
await r.keyboard.press("Escape"); await sleep(400);
await r.goto(`${base}/${specAt}`); await r.waitForSelector(".specpage"); await sleep(400);
await openEvent("CDR");
expect(await r.evaluate(() => /None tied/.test(document.querySelector(".eventmilestones").innerText)), "an event's page has its plan milestones, none at first");
await r.evaluate(() => document.querySelector(".eventmilestones button.picker").click());
await r.waitForSelector(".popover input.search"); await r.keyboard.type("Design reviewed"); await r.keyboard.press("Enter"); await sleep(800);
expect(await r.evaluate(() => /Collab plan › Design reviewed/.test(document.querySelector(".eventmilestones .tiedlist").innerText)), "a milestone is tied to the event from its page");
await openItem("Design reviewed");
expect((await text(r)).includes("Spec Timeline Link: Rover › CDR"), "its panel has the spec timeline link");
await click(r, "Data"); await r.waitForSelector(".data .speclinks");
expect(await r.evaluate(() => /Rover › CDR, completed/.test(document.querySelector(".data .speclinks").innerText) && !document.querySelector(".data .speclinks button, .data .speclinks input")), "its data lists the event, read only");
await r.keyboard.press("Escape"); await sleep(400);
await openItem("Design v2");
await click(r, "Data"); await r.waitForSelector(".data .speclinks");
expect(await r.evaluate(() => /MIS-\d.*shows it complete/s.test(document.querySelector(".data .speclinks").innerText)), "an item a requirement lists has the requirement in its data");
await r.keyboard.press("Escape"); await sleep(400);

// groups: something new goes at the bottom of the highlighted group, or of the level; held keys
// repeat; groups take hues apart; items are dragged by their handles into and out of groups with
// a copy in hand and an outline where they would go; a group is edited from its own card; and a
// sideways scroll comes to rest on a level
await r.goto(`${base}/#/specs`); await sleep(600);
await r.keyboard.press("n"); await r.waitForSelector(".modal form");
await r.type(".modal input[type=text]", "Lander");
await r.click(".modal button[type=submit]");
await r.waitForFunction(() => /^#\/specs\/[A-Za-z0-9_-]{8}\/settings$/.test(location.hash));
await sleep(400);
for (const level of ["Mission", "System"]) {
  await r.type("input[placeholder^='New level']", level); await r.keyboard.press("Enter"); await sleep(500);
}
const landerAt = await r.evaluate(() => location.hash.replace("/settings", ""));
await r.goto(`${base}/${landerAt}`); await sleep(600);
const said = () => r.evaluate(() => [...document.querySelectorAll(".reqcol.centre .reqstatement")].map((s) => s.textContent).join());
const saidIn = (name) => r.evaluate((name) => {
  const g = [...document.querySelectorAll(".reqcol.centre .reqgroup")].find((g) => g.querySelector(":scope > .grouphead .groupname").textContent === name);
  return g ? [...g.querySelectorAll(".reqstatement")].map((s) => s.textContent).join() : null;
}, name);
// the test is run in the page, given what it looks for
const stepTo = async (test, arg) => {
  for (let i = 0; i < 14 && !(await r.evaluate(test, arg)); i++) { await r.keyboard.press("j"); await sleep(60); }
  return r.evaluate(test, arg);
};
const atRow = (text) => [...document.querySelectorAll(".reqcol.centre .reqrow.at .reqstatement")].some((s) => s.textContent === text);
const write = async (text) => {
  await r.waitForSelector(".reqeditor textarea");
  await r.keyboard.type(text); await r.keyboard.press("Enter"); await sleep(700);
  await r.keyboard.press("Escape"); await sleep(300);
};
await r.keyboard.press("j"); await r.keyboard.press("Enter"); await r.waitForSelector(".reqeditor textarea");
await r.keyboard.type("R1"); await r.keyboard.press("Enter"); await sleep(700);
await write("R2");
await r.keyboard.press("Escape"); await sleep(200);
await r.keyboard.press("a"); await r.keyboard.press("r"); await write("R3");
expect(await said() === "R1,R2,R3", "with nothing highlighted, a new requirement goes at the bottom of the level");
for (const [name, first] of [["Power", "P1"], ["Heat", "H1"]]) {
  await r.keyboard.press("Escape"); await sleep(200);
  await r.keyboard.press("a"); await r.keyboard.press("g"); await r.waitForSelector(".reqeditor textarea");
  await r.keyboard.type(name); await r.keyboard.press("Enter"); await sleep(800);
  await r.keyboard.press("Enter"); await write(first);
}
expect(await saidIn("Power") === "P1" && await saidIn("Heat") === "H1", "groups go at the bottom of the level, and fill from their empty space");
await r.keyboard.press("Escape"); await sleep(200);
const headAt = (name) => [...document.querySelectorAll(".reqcol.centre .reqgroup.at > .grouphead .groupname")].some((n) => n.textContent === name);
expect(await stepTo(headAt, "Heat"), "an open group's head is a stop");
await r.keyboard.press("a"); await r.keyboard.press("r"); await write("H2");
expect(await saidIn("Heat") === "H1,H2", "with a group's head highlighted, a new requirement goes at the bottom of the group");
await r.keyboard.press("Escape"); await sleep(200);
await stepTo(atRow, "P1");
await r.keyboard.press("a"); await r.keyboard.press("r"); await write("P2");
expect(await saidIn("Power") === "P1,P2", "with something in a group highlighted, at the bottom of its group");
await r.keyboard.press("Escape"); await sleep(200);
await r.keyboard.down("j"); await r.keyboard.down("j"); await r.keyboard.down("j"); await r.keyboard.up("j"); await sleep(200);
expect(await r.evaluate(atRow, "R3"), "holding j repeats it, a step each time");
const hues = await r.evaluate(() => [...document.querySelectorAll(".reqcol.centre .reqgroup")].map((g) => +g.style.getPropertyValue("--hue")));
const apart = Math.min(Math.abs(hues[0] - hues[1]), 360 - Math.abs(hues[0] - hues[1]));
expect(hues.length === 2 && apart >= 45, `two groups of a level take hues well apart (${hues})`);
await r.keyboard.press("Escape"); await sleep(200);
await stepTo(atRow, "R2");
await r.keyboard.press("m"); await sleep(200);
expect(await r.evaluate(() => /R2/.test(document.querySelector(".reqcol.centre .dropspot")?.textContent ?? "") && !document.querySelector(".reqcol.centre .reqrow.moving")?.offsetParent), "moving by the keys lifts it out, an outline naming it where it would go");
await r.keyboard.press("Escape"); await sleep(200);
const grabOf = (statement) => r.evaluate((statement) => {
  const row = [...document.querySelectorAll(".reqcol.centre .reqrow")].find((row) => row.querySelector(".reqstatement").textContent === statement);
  const b = row.querySelector(".grab").getBoundingClientRect();
  return { x: b.left + b.width / 2, y: b.top + b.height / 2 };
}, statement);
// as a person would, it follows where the place has gone as the rest makes room
const drag = async (statement, place, check = () => !!document.querySelector(".reqcol.centre .dropspot")) => {
  const from = await grabOf(statement);
  await r.mouse.move(from.x, from.y); await r.mouse.down(); await sleep(150);
  for (let i = 0; i < 3; i++) {
    await r.mouse.move(from.x, await r.evaluate(place), { steps: 4 }); await sleep(120);
  }
  const held = await r.evaluate(() => !!document.querySelector(".dragghost")) && await r.evaluate(check);
  await r.mouse.up(); await sleep(800);
  return held;
};
const carried = await drag("R1", () => {
  const row = [...document.querySelectorAll(".reqcol.centre .reqrow")].find((row) => row.querySelector(".reqstatement").textContent === "H2");
  return row.getBoundingClientRect().bottom - 1;
});
expect(carried, "dragging holds a copy under the pointer and an outline where it would go");
expect(await saidIn("Heat") === "H1,H2,R1" && !(await r.$(".dragghost")), "a requirement dragged by its handle goes into a group");
await drag("R1", () => {
  const g = [...document.querySelectorAll(".reqcol.centre .reqgroup")].find((g) => g.textContent.includes("Heat"));
  return g.getBoundingClientRect().bottom + 2;
});
expect(await saidIn("Heat") === "H1,H2" && (await said()).endsWith("R1"), "and dragged out of it, after the group");
const atTop = await drag("R1", () => document.querySelector(".reqcol.centre .reqlist").getBoundingClientRect().top + 2,
  () => document.querySelector(".reqcol.centre .reqlist > .dropspot") === document.querySelector(".reqcol.centre .reqlist").firstElementChild);
expect(atTop && (await said()).startsWith("R1"), "dragged to the very top of a level, its outline shows there, and it goes there");
await drag("R1", () => {
  const g = [...document.querySelectorAll(".reqcol.centre .reqgroup")].find((g) => g.textContent.includes("Heat"));
  return g.getBoundingClientRect().bottom + 2;
});
// a group's own card
await r.keyboard.press("Escape"); await sleep(200);
await r.evaluate(() => [...document.querySelectorAll(".reqcol.centre .grouphead")].find((h) => h.textContent.includes("Power")).click()); await sleep(300);
expect(await r.evaluate(() => !!document.querySelector(".groupcard") && !document.querySelector(".groupcard.editing")), "a selected group shows its card, only shown until edited");
{
  const off = await r.evaluate(() => { const c = document.querySelector(".reqcol.centre .colbody").getBoundingClientRect(); return [c.x + c.width / 2, c.bottom - 10]; });
  await r.mouse.click(off[0], off[1]); await sleep(300);
  expect(await r.evaluate(() => !document.querySelector(".groupcard") && !document.querySelector(".reqcol.centre .at, .reqcol.centre .selected")), "a click off the items lets go of the highlight and what is selected");
  await r.evaluate(() => [...document.querySelectorAll(".reqcol.centre .grouphead")].find((h) => h.textContent.includes("Power")).click()); await sleep(300);
}
await r.evaluate(() => document.querySelector(".groupcard button[aria-label='Edit it']").click()); await r.waitForSelector(".groupcard.editing input.groupnameedit");
await r.evaluate(() => { const i = document.querySelector(".groupnameedit"); i.value = "Power Bus"; i.dispatchEvent(new Event("input", { bubbles: true })); });
await r.evaluate(() => [...document.querySelectorAll(".groupcard .segmented button, .groupcard [role=radio]")].find((b) => b.textContent.includes("By itself"))?.click()); await sleep(100);
await r.evaluate(() => document.querySelector(".groupcard button[aria-label='Save']").click()); await sleep(800);
expect(await r.evaluate(() => [...document.querySelectorAll(".reqcol.centre .groupname")].some((n) => n.textContent === "Power Bus") && /Its own: by itself/.test(document.querySelector(".groupcard")?.textContent ?? "")), "editing a group from its card renames it and gives it a rule of its own, saved by the tick");
await r.goto(`${base}/${landerAt}/settings`); await sleep(600);
expect(await r.evaluate(() => ![...document.querySelectorAll("h2")].some((h) => h.textContent === "Groups")), "a spec's settings leave groups to their own cards");
await r.goto(`${base}/${landerAt}`); await sleep(800);
// sideways scrolling
const centreName = () => r.evaluate(() => document.querySelector(".reqcol.centre .colhead strong").textContent);
const cols = await r.evaluate(() => { const b = document.querySelector(".reqcols").getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + 40 }; });
await r.mouse.move(cols.x, cols.y); await r.mouse.wheel({ deltaX: 100 }); await sleep(1300);
expect(await centreName() === "System", "a sideways scroll comes to rest on the next level, which takes the middle");
await r.mouse.wheel({ deltaX: 20 }); await sleep(1300);
expect(await centreName() === "System", "a little one settles back");
await r.mouse.wheel({ deltaX: -100 }); await sleep(1300);
expect(await centreName() === "Mission", "and back");
await r.keyboard.press("l"); await sleep(700);
expect(await centreName() === "System" && await r.evaluate(() => { const s = document.querySelector(".reqcols"); const c = s.querySelector(".reqcol.centre").getBoundingClientRect(); const b = s.getBoundingClientRect(); return Math.abs(c.left + c.width / 2 - (b.left + b.width / 2)) < 4; }), "l scrolls the next level to the middle");

// a dropped task is no problem: it is hidden until the view menu shows it, and never warns
const dp = await session();
await login(dp, "admin@example.com", "password123");
await click(dp, "New Plan"); await sleep(200);
await dp.type(".modal input[type=text]", "Dropping plan");
await dp.click(".modal button[type=submit]");
await dp.waitForFunction(() => /^#\/plans\/[A-Za-z0-9_-]{8}$/.test(location.hash));
await add(dp, "Add task"); await dp.waitForSelector("textarea.namebox");
await fill(dp, "textarea.namebox", "Abandoned");
await click(dp, "Save"); await dp.waitForFunction(() => !document.querySelector(".namebox")); await sleep(1000);
// dropped from the list, where it is a row to open
await dp.keyboard.press("v"); await dp.keyboard.press("l"); await sleep(600);
await dp.evaluate(() => document.querySelector("ul.items button.item").click()); await dp.waitForSelector("textarea.namebox");
await dp.evaluate(() => document.activeElement?.blur()); await dp.keyboard.press("s"); await dp.keyboard.press("d"); await sleep(200);
await click(dp, "Save"); await dp.waitForFunction(() => !document.querySelector(".namebox")); await sleep(1000);
const listed = () => dp.evaluate(() => document.querySelector("ul.items")?.innerText ?? "no list");
const unplacedButton = () => dp.evaluate(() => {
  const b = document.querySelector("button[aria-label='Items that are not scheduled']");
  return b && { problem: b.classList.contains("problem"), badge: !!b.querySelector(".badge") };
});
// opening it went to the chart
expect(await unplacedButton() === null, "a dropped task is not among what is not scheduled at first");
await dp.keyboard.press("v"); await dp.keyboard.press("d"); await sleep(300);
const shown = await unplacedButton();
expect(shown && !shown.problem && !shown.badge, "the view menu's d lists dropped tasks, as no problem");
await dp.keyboard.press("v"); await dp.keyboard.press("l"); await sleep(600);
expect(/Abandoned\s*Dropped/.test(await listed()) && !/⚠/.test(await listed()), "the list shows a dropped task, without a warning");
await dp.keyboard.press("v"); await dp.keyboard.press("d"); await sleep(300);
expect(await listed() === "", "and d again leaves it out of the list");
await dp.goto(`${base}/#/plans`); await sleep(600); await dp.keyboard.press("p"); await sleep(300);
expect(await dp.evaluate(() => {
  const card = [...document.querySelectorAll("a.card")].find((c) => c.textContent.includes("Dropping plan"));
  return !!card && !card.querySelector(".problem");
}), "a plan's card does not count a dropped task as a problem");

console.log("errors:", errors);
await browser.close();
