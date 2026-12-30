// Tries the page of a check like its reader would, and packs it into one file for a phone.
//
//     node check.js <page folder> [--one-file <name.html>]
//
// Fails on what the red box lists, on errors, on scrolling sideways, and when ticks, notes or
// copying don't work. Saves the page at 393 and 1200 wide as pictures beside the folder, a new
// one every 2000 points.
// Needs Playwright with Chromium. If node can't find it: NODE_PATH=$(npm root -g) node check.js ...
const { chromium } = require("playwright");
const fs = require("fs");
const path = require("path");
const { pathToFileURL } = require("url");

const [folder, option, oneFile] = process.argv.slice(2);
if (!folder || (option && (option !== "--one-file" || !oneFile))) {
  console.error("Usage: node check.js <page folder> [--one-file <name.html>]");
  process.exit(1);
}

// The page with points.js and every picture inside it.
function pack() {
  const read = (name) => fs.readFileSync(path.join(folder, name));
  const pictures = {};
  const img = path.join(folder, "img");
  for (const name of fs.existsSync(img) ? fs.readdirSync(img) : []) {
    const type = { ".png": "png", ".webp": "webp" }[path.extname(name).toLowerCase()] || "jpeg";
    pictures[name] = `data:image/${type};base64,${read(path.join("img", name)).toString("base64")}`;
  }
  // "</script>" in a text would end the script it stands in.
  const safe = (code) => code.replace(/<\/script/gi, "<\\/script");
  const inside = `<script>${safe(read("points.js").toString())}\nwindow.PICTURES=${JSON.stringify(pictures)}</script>`;
  const page = read("index.html").toString();
  const link = '<script src="points.js"></script>';
  if (!page.includes(link)) throw new Error("index.html doesn't load points.js as the template does");
  fs.writeFileSync(oneFile, page.replace(link, () => inside));
}

async function tryPage(browser, file, width, picture) {
  const wrong = [];
  const context = await browser.newContext({ viewport: { width, height: 850 } });
  const page = await context.newPage();
  page.on("pageerror", (error) => wrong.push(error.message));
  // Copying is refused, so that the page has to show the text.
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", { value: { writeText: () => Promise.reject() } });
  });
  await page.goto(pathToFileURL(path.resolve(file)).href);
  await page.waitForLoadState("networkidle");
  wrong.push(...(await page.locator("#wrong li").allTextContents()));
  if (await page.evaluate(() => document.documentElement.scrollWidth > innerWidth)) {
    wrong.push("the page scrolls sideways");
  }
  if (picture) {
    const bar = await page.addStyleTag({ content: ".bar{visibility:hidden}" });
    const height = await page.evaluate(() => document.documentElement.scrollHeight);
    for (let y = 0, n = 1; y < height; y += 2000, n++) {
      const clip = { x: 0, y, width, height: Math.min(2000, height - y) };
      await page.screenshot({ path: `${picture}-${n}.png`, clip, fullPage: true });
      console.log(`Look at ${picture}-${n}.png`);
    }
    await bar.evaluate((style) => style.remove());
  }

  const ticks = page.locator('main input[type="checkbox"]');
  const count = await ticks.count();
  if (count) {
    await ticks.first().uncheck();
    await page.locator("main article textarea").first().fill("a note");
    await page.reload();
    await page.locator("#copy").click();
    const copied = await page.locator("#text").inputValue();
    if (!copied.includes("Not picked, 1: a note") || (await ticks.first().isChecked())) {
      wrong.push(`ticks, notes or copying don't work. Copied: ${copied}`);
    }
  } else {
    wrong.push("the page has no points");
  }
  await context.close();
  return wrong.map((what) => `${path.basename(file)} at ${width}: ${what}`);
}

(async () => {
  if (oneFile) pack();
  const browser = await chromium.launch();
  const wrong = [];
  try {
    for (const width of [393, 1200]) {
      const picture = `${path.resolve(folder)}-${width}`;
      wrong.push(...(await tryPage(browser, path.join(folder, "index.html"), width, picture)));
    }
    if (oneFile) wrong.push(...(await tryPage(browser, oneFile, 393)));
  } finally {
    await browser.close();
  }
  if (wrong.length) throw new Error(wrong.join("\n"));
  console.log("The page works");
})().catch((error) => {
  console.error(error.message);
  process.exit(1);
});
