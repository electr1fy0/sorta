// Makes the pictures and clips that apps show for a link to the website, from the pages themselves.
// Needs Playwright and ffmpeg. Run it after the opening of a page changes: node scripts/previews.cjs
// Apps remember a preview by its address, so give the files a new number when they change.
const { chromium } = require("playwright");
const { spawn } = require("child_process");
const path = require("path");

const docs = path.join(__dirname, "../docs");
const size = { width: 1200, height: 630 };
const fps = 60;

const home = {
  page: "index.html",
  name: "preview-1",
  seconds: 5,
  style: `
    :root { --v: 9px !important; }
    header { padding-block: 26px 0 !important; justify-content: center !important; }
    header nav, .install, .hero small, .hero p, .play, .pile, .file span { display: none !important; }
    .brand { font-size: 27px !important; gap: 12px !important; } .brand img { width: 36px !important; height: 36px !important; }
    .hero { padding-top: 34px !important; }
    h1 { font-size: 104px !important; }
    .folders { max-width: 660px !important; gap: 32px !important; margin-top: 72px !important; }
    .folder span { font-size: 18px !important; margin-top: 10px !important; }`,
  // Everything follows from the time alone, so the last frame leads back to the first.
  setup() {
    const folders = [...document.querySelectorAll(".folder")];
    const files = [...document.querySelectorAll(".file")];
    const letters = [...document.querySelectorAll("#sorted .tile")];
    const hero = document.getElementById("hero").getBoundingClientRect();
    const clamp = (n) => Math.max(0, Math.min(1, n));
    const ease = (t) => (t < .5 ? 4 * t ** 3 : 1 - (2 - 2 * t) ** 3 / 2);
    const homes = [0, 0, 0, 1, 1, 1, 2, 2, 3, 3];
    const mess = [[206, 122, -11], [992, 112, 9], [1006, 524, -7], [104, 254, 8], [1060, 262, 6], [196, 530, -5], [1118, 408, -9], [88, 418, 12], [80, 92, 5], [1122, 84, 10]];
    const step = letters[1].offsetLeft - letters[0].offsetLeft;
    const slots = [2, 0, 5, 1, 3, 4];
    const lean = [[-7, -13], [8, 10], [-9, 9], [4, -12], [-5, 14], [6, -10]];
    window.draw = (time) => {
      const near = [0, 0, 0, 0];
      files.forEach((file, i) => {
        const box = folders[homes[i]].getBoundingClientRect(), mates = homes.filter((h) => h === homes[i]);
        const nth = i - homes.indexOf(homes[i]), off = nth - (mates.length - 1) / 2;
        const [x, y, tilt] = mess[i];
        const to = { x: box.left + box.width * (.5 + off * .23), y: box.top + box.width * .75 * (.3 - nth % 2 * .07), turn: off * 7, size: box.width * .44 / 84 };
        const inside = clamp((time - 1.05 - i * .085) / .85), out = clamp((time - 3.7 - (9 - i) * .045) / .8);
        const t = out > 0 ? 1 - out : inside, e = ease(t), way = to.x > x ? 1 : -1;
        const px = x + (to.x - x) * e, py = y + (to.y - y) * e - Math.sin(Math.PI * e) * 90;
        file.style.transform = `translate(${px - hero.left}px, ${py - hero.top}px) rotate(${tilt + (to.turn - tilt + way * 360) * e}deg) scale(${1.28 + (to.size - 1.28) * e})`;
        if (t > .55 && t < 1) near[homes[i]] = Math.max(near[homes[i]], Math.sin(Math.PI * t));
      });
      folders.forEach((folder, n) => { folder.querySelector(".front").style.transform = `perspective(500px) rotateX(${-26 * near[n]}deg)`; });
      letters.forEach((letter, n) => {
        const mixed = ease(clamp((time - .35) / .5)), sorted = clamp((time - 1.2 - n * .17) / .65);
        const u = mixed * (1 - (1 - (1 - sorted) ** 3)), hop = sorted > 0 && sorted < 1 ? Math.sin(Math.PI * (1 - (1 - sorted) ** 3)) * (n % 2 ? 26 : -46) : 0;
        letter.style.transform = `translate(${(slots[n] - n) * step * u}px, ${lean[n][0] * u + hop}px) rotate(${lean[n][1] * u}deg)`;
      });
    };
  },
};

const help = {
  page: "help/index.html",
  name: "help-preview-1",
  seconds: 4,
  style: `
    header { padding-block: 26px 0 !important; justify-content: center !important; }
    header nav, header > :not(.brand), .guide, main > :not(h1, .shelf) { display: none !important; }
    .wrap { width: 1080px !important; }
    .brand { font-size: 27px !important; gap: 12px !important; } .brand img { width: 36px !important; height: 36px !important; }
    h1 { font-size: 112px !important; margin: 26px 0 0 !important; padding: 0 !important; }
    .shelf { margin-top: 62px !important; gap: 52px 22px !important; }
    .shelf a { font-size: 0 !important; } .shelf i { width: 112px !important; margin-bottom: 0 !important; }`,
  setup() {
    const folders = [...document.querySelectorAll(".shelf a")];
    window.draw = (time) => folders.forEach((folder, n) => {
      const t = Math.max(0, Math.min(1, (time - .5 - (n % 8 + Math.floor(n / 8) * 1.5) * .17) / .95));
      const up = Math.sin(Math.PI * t) ** 1.4;
      folder.querySelector(".thing").style.transform = `translateY(${-30 * up}%) rotate(${8 * Math.sin(Math.PI * 2 * t)}deg)`;
      folder.querySelector(".lid").style.transform = `perspective(400px) rotateX(${-28 * up}deg)`;
    });
  },
};

const news = {
  page: "new/index.html",
  name: "new-preview-1",
  // A picture only.
  style: `
    header { padding-block: 26px 0 !important; justify-content: center !important; }
    header nav, main > :not(h1, #v0\\.8), article > :not(.stage), footer { display: none !important; }
    .brand { font-size: 27px !important; gap: 12px !important; } .brand img { width: 36px !important; height: 36px !important; }
    h1 { font-size: 104px !important; padding-top: 30px !important; }
    article { margin-top: 0 !important; } .stage { background: none !important; border: 0 !important; margin-top: 6px !important; }`,
  setup() {
    window.draw = () => document.querySelector("#v0\\.8 .world").classList.remove("go");
  },
};

const make = async (browser, { page: file, name, seconds, style, setup }) => {
  const page = await browser.newPage({ viewport: size, reducedMotion: "reduce" });
  await page.route(/^https/, (route) => route.abort());
  await page.goto(`file://${path.join(docs, file)}`);
  await page.addStyleTag({ content: `${style} * { transition: none !important; animation: none !important; }` });
  await page.evaluate(() => document.fonts.ready);
  await page.evaluate(setup);
  await page.evaluate(() => window.draw(0));
  const out = path.join(docs, "assets", name);
  await page.screenshot({ path: `${out}.png` });
  if (!seconds || process.argv.includes("--pictures")) return;
  const film = spawn("ffmpeg", ["-y", "-loglevel", "error", "-f", "image2pipe", "-c:v", "mjpeg", "-r", String(fps), "-i", "-",
    "-c:v", "libx264", "-profile:v", "high", "-pix_fmt", "yuv420p", "-crf", "20", "-preset", "slow", "-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709",
    "-vf", "scale=out_color_matrix=bt709:out_range=tv", "-movflags", "+faststart", "-an", `${out}.mp4`], { stdio: ["pipe", "inherit", "inherit"] });
  const done = new Promise((resolve) => film.on("close", resolve));
  for (let n = 0; n < seconds * fps; n++) {
    await page.evaluate((time) => window.draw(time), n / fps);
    const frame = await page.screenshot({ type: "jpeg", quality: 96 });
    if (!film.stdin.write(frame)) await new Promise((resolve) => film.stdin.once("drain", resolve));
  }
  film.stdin.end();
  if (await done) throw new Error(`ffmpeg could not make ${name}.mp4`);
};

(async () => {
  const browser = await chromium.launch();
  await Promise.all([make(browser, home), make(browser, help), make(browser, news)]);
  await browser.close();
})();
