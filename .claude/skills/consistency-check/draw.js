// Cuts the same part out of a picture of now and of after, for the page of a check.
// Without a real picture of after, it draws the change on top of now. A menu that no picture
// shows can be drawn whole, now and after.
//
//     node draw.js drawings.js [name]      with a name, only the ones that contain it
//
// Needs Playwright with Chromium. If node can't find it: NODE_PATH=$(npm root -g) node draw.js ...
// drawings.js, where from and to start at its own folder, and all pictures at from.
// Whole paths work too:
//
//     module.exports = ({ put, text, box, piece, button, glass, menu }) => ({
//       from: "now", to: "page/img",
//       screen: 393,                      // width of the whole picture, in points
//       drawings: {
//         // writes waiting-now.jpg and waiting-after.jpg
//         waiting: { now: "08-requests.png", top: 112, height: 108,
//           draw: () => box(86, 189, 170, 19) + text(113, 198, 15, "Waiting", { color: "#ffd60a" }) },
//         // a real after, cut the same way; left and width cut the sides off
//         bar: { now: "bar.png", after: "bar-after.png", top: 0, height: 300, left: 200, width: 700 },
//         // only now, for comparison: writes window-now.jpg
//         window: { now: "window.png", top: 440, height: 160 },
//         // no picture at all: both are drawn from the code
//         hold: { top: 0, height: 110, width: 270,
//           drawNow: () => menu(10, 10, 250, ["Play", { words: "Delete Show", red: true }]),
//           draw: () => menu(10, 10, 250, ["Play", { words: "Delete Downloads", red: true }]) },
//       },
//     });
//
// All places and sizes are in points from the top left of the whole screen.
const { chromium } = require("playwright");
const fs = require("fs");
const path = require("path");

const [file, only = ""] = process.argv.slice(2);
if (!file) {
  console.error("Usage: node draw.js drawings.js [name]");
  process.exit(1);
}
const here = path.dirname(path.resolve(file));

// Any HTML, such as an icon as SVG, with its CSS.
const put = (x, y, style, inside = "") =>
  `<div style="position:absolute;left:${x}px;top:${y}px;${style}">${inside}</div>`;
const picture = (name) => {
  const type = /\.jpe?g$/i.test(name) ? "jpeg" : "png";
  const data = fs.readFileSync(path.resolve(here, spec.from, name)).toString("base64");
  return `data:image/${type};base64,${data}`;
};

// Words, with y at the middle of their height.
const text = (x, y, size, words, { color = "#fff", weight = 400 } = {}) =>
  put(x, y, `transform:translateY(-50%);font-size:${size}px;font-weight:${weight};color:${color};white-space:nowrap;letter-spacing:-.2px`, words);
// A plain area, to cover what is there now. Take its color from the picture.
const box = (x, y, width, height, color = "#070707", radius = 0) =>
  put(x, y, `width:${width}px;height:${height}px;background:${color};border-radius:${radius}px`);
// A part of a picture, put at toX, toY.
const piece = (name, x, y, width, height, toX, toY) =>
  put(toX, toY, `width:${width}px;height:${height}px;overflow:hidden`,
    `<img src="${picture(name)}" style="position:absolute;width:${spec.screen}px;left:${-x}px;top:${-y}px">`);
const button = (x, y, width, height, words, { color = "#3e3e40", size = 15 } = {}) =>
  put(x, y, `width:${width}px;height:${height}px;border-radius:${height / 2}px;background:${color};display:flex;align-items:center;justify-content:center;font-weight:600;font-size:${size}px;letter-spacing:-.2px`, words);

// Covers words on see-through glass, such as a menu: the same place, blurred until they are gone.
// For a few words in a row, a piece of the same row without words leaves less of an edge.
const glass = (name, x, y, width, height, radius = 0) =>
  put(x, y, `width:${width}px;height:${height}px;border-radius:${radius}px;overflow:hidden`,
    `<div style="position:absolute;inset:0;filter:blur(20px)">${piece(name, x - 30, y - 30, width + 60, height + 60, -30, -30)}</div>`);
// A menu of rows 44 high. A row is its words, or { words, icon, red, line }: icon is
// an SVG 20 wide, and line draws one above the row.
const menu = (x, y, width, rows) =>
  box(x, y, width, rows.length * 44, "#2c2c30", 26) +
  rows.map((row, i) => {
    const { words, icon, red, line } = typeof row === "string" ? { words: row } : row;
    return (line ? box(x, y + i * 44, width, 1, "#ffffff26") : "") +
      (icon ? put(x + 18, y + i * 44 + 12, "width:20px;height:20px", icon) : "") +
      text(x + (icon ? 52 : 20), y + i * 44 + 22, 17, words, { color: red ? "#ff6961" : "#fff" });
  }).join("");

const spec = require(path.resolve(file))({ put, text, box, piece, button, glass, menu });

// The whole screen, moved so that only the wanted part shows.
const part = (name, { left = 0, top, width = spec.screen, height }, over = "") =>
  `<body style="margin:0;background:#070707;color:#fff;font-family:-apple-system,Inter,sans-serif">
   <div id="part" style="position:relative;width:${width}px;height:${height}px;overflow:hidden">
   ${put(-left, -top, `width:${spec.screen}px`, `${name ? `<img src="${picture(name)}" style="display:block;width:100%">` : ""}${over}`)}</div>`;

(async () => {
  const names = Object.keys(spec.drawings).filter((name) => name.includes(only));
  if (!names.length) throw new Error(`No drawing is called ${only}`);
  const to = path.resolve(here, spec.to);
  fs.mkdirSync(to, { recursive: true });
  const browser = await chromium.launch();
  try {
    const page = await browser.newPage({ deviceScaleFactor: 2 });
    for (const name of names) {
      const drawing = spec.drawings[name];
      if (!drawing.now && !drawing.drawNow) throw new Error(`${name} needs now or drawNow`);
      const pictures = [["now", part(drawing.now, drawing, drawing.drawNow?.())]];
      if (drawing.after) pictures.push(["after", part(drawing.after, drawing)]);
      else if (drawing.draw) pictures.push(["after", part(drawing.now, drawing, drawing.draw())]);
      for (const [which, html] of pictures) {
        await page.setContent(html);
        await page.locator("#part").screenshot({
          path: path.join(to, `${name}-${which}.jpg`), type: "jpeg", quality: 88,
        });
      }
      console.log(name);
    }
  } finally {
    await browser.close();
  }
})().catch((error) => {
  console.error(error.message);
  process.exit(1);
});
