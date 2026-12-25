// Draws the pictures of the app icons that can be picked in Settings, from the SVGs beside them.
// A Mac's have room around them, as the Dock expects. The others fill the picture.
//
//   node scripts/icons.cjs        (it needs Playwright and its Chromium)
const fs = require("fs");
const path = require("path");
const { chromium } = require("playwright");

const folder = path.join(__dirname, "../assets/icons");

(async () => {
  const browser = await chromium.launch();
  for (const file of fs.readdirSync(folder).filter((file) => file.endsWith(".svg"))) {
    const svg = fs.readFileSync(path.join(folder, file), "utf8");
    for (const [ending, size, view] of [["mac", 512, "0 0 1024 1024"], ["window", 256, "100 100 824 824"]]) {
      const page = await browser.newPage({ viewport: { width: size, height: size } });
      await page.setContent(`<style>body{margin:0}svg{display:block}</style>${svg.replace("0 0 1024 1024", view)}`);
      const name = path.basename(file, ".svg");
      await page.screenshot({ path: path.join(folder, `${name}-${ending}.png`), omitBackground: true });
      await page.close();
    }
  }
  await browser.close();
})();
