// Renders marketing screenshots of the real popup UI with demo data.
//
//   pnpm screenshots             -> PNGs in scripts/screenshots/out/
//   pnpm screenshots --publish   -> also WebP into ../pronto-website/public/screenshots/native/
//
// Runs the real frontend (src/, styles.css) in Playwright WebKit (the engine behind
// WKWebView) with Tauri IPC faked by mock-backend.js. Playwright comes from the
// sibling pronto-website checkout; override with PLAYWRIGHT_MODULE=/path/to/@playwright/test.
import { createRequire } from "node:module";
import { execFileSync } from "node:child_process";
import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { createServer } from "vite";
import { renderHero } from "./hero.mjs";

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, "../..");
const OUT = join(HERE, "out");
const WEBSITE_DIR = resolve(REPO, "../pronto-website/public/screenshots/native");
const PLAYWRIGHT = process.env.PLAYWRIGHT_MODULE ?? resolve(REPO, "../pronto-website/node_modules/@playwright/test");
const TRAY_ICON = join(REPO, "src-tauri/icons/tray.png");
const WINDOW = { width: 480, height: 520 }; // matches tauri.conf.json popup
const SETTLE_MS = 800; // entry animations
// 3x so the site stays sharp on Retina even when the browser scales the image (2x left text soft).
const SCALE = 3;

const TABS = ["owned:mine", "requests", "watched", "merged"];
const SETTINGS = ["general", "notifications", "workflow", "shortcuts", "updates", "subscriptions"];

function loadPlaywright() {
  if (!existsSync(PLAYWRIGHT)) {
    throw new Error(`Playwright not found at ${PLAYWRIGHT}. Run pnpm install in pronto-website or set PLAYWRIGHT_MODULE.`);
  }
  return createRequire(import.meta.url)(PLAYWRIGHT);
}

async function openApp(browser, url, { signedOut = false } = {}) {
  const page = await browser.newPage({ viewport: WINDOW, deviceScaleFactor: SCALE, colorScheme: "dark" });
  page.on("pageerror", (e) => console.error("[page error]", e.message));
  page.on("console", (m) => { if (m.type() === "warning" || m.type() === "error") console.error(`[page ${m.type()}]`, m.text()); });
  await page.route("**/__demo/avatar.svg*", (r) => r.fulfill({ contentType: "image/svg+xml", body: AVATAR_SVG }));
  if (signedOut) await page.addInitScript(() => { window.__DEMO_SIGNED_OUT__ = true; });
  await page.addInitScript(readFileSync(join(HERE, "mock-backend.js"), "utf8"));
  await page.goto(url);
  await page.waitForSelector(signedOut ? ".login-view" : ".pr-card");
  await page.waitForTimeout(SETTLE_MS);
  return page;
}

async function snap(page, name) {
  await page.mouse.move(0, WINDOW.height - 1); // hovering a card clears its attention highlight
  await page.waitForTimeout(SETTLE_MS);
  const file = join(OUT, `${name}.png`);
  await page.locator(".panel").screenshot({ path: file, omitBackground: true, animations: "disabled" });
  console.log("wrote", file);
  return file;
}

async function openSettings(page, tab) {
  await page.click("#avatar-btn");
  await page.click("#settings-btn");
  await page.click(`.settings-tab[data-tab="${tab}"]`);
}

async function captureAll(browser, url) {
  const page = await openApp(browser, url);
  for (const entry of TABS) {
    const [name, tab = name] = entry.split(":");
    await page.click(`.nav-item[data-tab="${tab}"]`);
    await snap(page, name);
  }
  for (const tab of SETTINGS) {
    await openSettings(page, tab);
    await snap(page, `settings-${tab}`);
  }
  // Per-event notification rules sit below the fold of the Notifications tab.
  await openSettings(page, "notifications");
  await page.evaluate(() => [...document.querySelectorAll(".settings-section-title")]
    .find((el) => el.textContent?.trim() === "Owned PRs")?.scrollIntoView({ block: "start" }));
  await snap(page, "settings-notification-rules");
  await page.close();

  const login = await openApp(browser, url, { signedOut: true });
  await snap(login, "login");
  await login.close();

  await renderHero(browser, { popupPng: join(OUT, "owned.png"), trayPng: TRAY_ICON, outFile: join(OUT, "hero-menubar.png"), scale: SCALE });
  console.log("wrote", join(OUT, "hero-menubar.png"));
}

// Only the shots the website uses (/native showcase + feature tour); the rest stay local.
const PUBLISHED = ["hero-menubar", "requests", "watched", "login", "settings-general",
  "settings-notification-rules", "settings-subscriptions"];

// Flat UI compresses smaller lossless than lossy (and keeps text crisp). The hero's
// gradient backdrop is ~2.5x larger lossless, so it gets high-quality lossy instead.
const LOSSY = new Set(["hero-menubar"]);
const webpArgs = (name) => (LOSSY.has(name) ? ["-q", "95", "-sharp_yuv", "-alpha_q", "100"] : ["-lossless", "-z", "9"]);

function publish() {
  mkdirSync(WEBSITE_DIR, { recursive: true });
  for (const name of PUBLISHED) {
    const dest = join(WEBSITE_DIR, `${name}.webp`);
    execFileSync("cwebp", ["-quiet", ...webpArgs(name), join(OUT, `${name}.png`), "-o", dest]);
    console.log("published", dest);
  }
}

async function main() {
  const { webkit } = loadPlaywright();
  mkdirSync(OUT, { recursive: true });
  const server = await createServer({ root: REPO, logLevel: "error", server: { port: 1430, strictPort: false } });
  await server.listen();
  const browser = await webkit.launch();
  try {
    await captureAll(browser, server.resolvedUrls.local[0]);
  } finally {
    await browser.close();
    await server.close();
  }
  if (process.argv.includes("--publish")) publish();
}

const AVATAR_SVG = `<svg xmlns="http://www.w3.org/2000/svg" width="72" height="72" viewBox="0 0 72 72">
<defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#f59e0b"/><stop offset="1" stop-color="#ef4444"/></linearGradient></defs>
<rect width="72" height="72" fill="url(#g)"/><text x="36" y="46" font-family="-apple-system,Helvetica" font-size="28" font-weight="600" fill="#fff" text-anchor="middle">AR</text></svg>`;

main().catch((e) => { console.error(e instanceof Error ? e.message : e); process.exit(1); });
