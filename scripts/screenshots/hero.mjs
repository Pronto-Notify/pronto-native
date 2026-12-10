// Frames the popup screenshot under a macOS menu bar, anchored to the real tray icon.
import { readFileSync } from "node:fs";

const VIEWPORT = { width: 760, height: 640 };

/**
 * @param {string} popupPng absolute path to the popup screenshot
 * @param {string} trayPng absolute path to the tray template icon
 * @returns {string} self-contained HTML
 */
function heroHtml(popupPng, trayPng) {
  const b64 = (p) => readFileSync(p).toString("base64");
  return `<!doctype html><html><head><style>
    * { margin: 0; box-sizing: border-box; }
    body { width: ${VIEWPORT.width}px; height: ${VIEWPORT.height}px; overflow: hidden;
      font: 500 13px -apple-system, "SF Pro Text", Helvetica, sans-serif;
      background: radial-gradient(120% 90% at 80% 0%, #2b3a67 0%, #161b2e 45%, #0b0d14 100%); }
    .bar { height: 30px; display: flex; align-items: center; justify-content: flex-end; gap: 18px; padding: 0 16px;
      background: rgba(20, 22, 30, 0.55); color: rgba(255,255,255,0.92); border-bottom: 1px solid rgba(255,255,255,0.06); }
    .bar svg { width: 16px; height: 16px; opacity: 0.9; fill: currentColor; }
    .tray { position: relative; width: 26px; height: 22px; border-radius: 5px; background: rgba(255,255,255,0.18);
      display: grid; place-items: center; }
    .tray img { width: 18px; height: 18px; filter: invert(1); } /* template icon is black */
    .tray .dot { position: absolute; top: 2px; right: 2px; width: 7px; height: 7px; border-radius: 50%; background: #ef4444; }
    .popup { position: absolute; top: 38px; right: 24px; width: 464px; border-radius: 14px;
      box-shadow: 0 30px 80px rgba(0,0,0,0.55), 0 0 0 0.5px rgba(255,255,255,0.12); }
    .popup img { display: block; width: 100%; border-radius: 14px; }
  </style></head><body>
    <div class="bar">
      <div class="tray"><img src="data:image/png;base64,${b64(trayPng)}"><span class="dot"></span></div>
      <svg viewBox="0 0 16 16"><path d="M8 3c2.4 0 4.6.9 6.2 2.5l-1.1 1.1A7.2 7.2 0 0 0 8 4.6c-2 0-3.8.8-5.1 2L1.8 5.5A8.8 8.8 0 0 1 8 3zm0 3.2c1.6 0 3 .6 4 1.6l-1.1 1.1A4 4 0 0 0 8 7.8a4 4 0 0 0-2.9 1.1L4 7.8c1-1 2.4-1.6 4-1.6zm0 3.2c.7 0 1.3.3 1.8.7L8 12l-1.8-1.9c.5-.4 1.1-.7 1.8-.7z"/></svg>
      <svg viewBox="0 0 16 16"><rect x="1" y="4.5" width="12" height="7" rx="2" fill="none" stroke="currentColor"/><rect x="2.5" y="6" width="7" height="4" rx="1"/><rect x="13.5" y="6.5" width="1.2" height="3" rx=".5"/></svg>
      <span>Thu 10 Dec&nbsp;&nbsp;09:41</span>
    </div>
    <div class="popup"><img src="data:image/png;base64,${b64(popupPng)}"></div>
  </body></html>`;
}

/**
 * Renders the menu-bar hero next to the popup screenshot.
 * @param {import("playwright").Browser} browser
 * @param {{ popupPng: string, trayPng: string, outFile: string, scale: number }} opts
 */
export async function renderHero(browser, { popupPng, trayPng, outFile, scale }) {
  const page = await browser.newPage({ viewport: VIEWPORT, deviceScaleFactor: scale });
  try {
    await page.setContent(heroHtml(popupPng, trayPng), { waitUntil: "load" });
    await page.evaluate(() => Promise.all([...document.images].map((i) => i.decode())));
    await page.screenshot({ path: outFile });
  } finally {
    await page.close();
  }
}
