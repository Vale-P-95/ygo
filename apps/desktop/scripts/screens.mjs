#!/usr/bin/env node
/* global process, console, document, localStorage */
/**
 * Screenshot and accessibility audit tool using Playwright & @axe-core/playwright.
 * Principle: captures UI states at 1280x800 and 1920x1080 in both "forge" and "light" themes.
 *
 * Usage:
 *   node scripts/screens.mjs [--url http://localhost:5173] [--out screenshots] [--axe] [--chromium <path>]
 *   node scripts/screens.mjs --smoke    one viewport (1280x800), fails on page errors or an empty section (used by CI)
 */

import fs from "node:fs";
import path from "node:path";
import { chromium } from "playwright";
import AxeBuilder from "@axe-core/playwright";

const args = process.argv.slice(2);
const getArg = (name, fallback) => {
  const idx = args.indexOf(name);
  return idx >= 0 && args[idx + 1] ? args[idx + 1] : fallback;
};
const hasArg = (name) => args.includes(name);

const BASE_URL = getArg("--url", "http://localhost:5173");
const OUT_DIR = path.resolve(getArg("--out", path.join(process.cwd(), "screenshots")));
const RUN_AXE = hasArg("--axe");
const SMOKE = hasArg("--smoke");
const CHROMIUM_PATH = getArg("--chromium", process.env.PLAYWRIGHT_CHROMIUM || null);

const VIEWPORTS = [
  { width: 1280, height: 800, name: "1280x800" },
  { width: 1440, height: 900, name: "1440x900" },
  { width: 1680, height: 1050, name: "1680x1050" },
  { width: 1920, height: 1080, name: "1920x1080" },
  { width: 1280, height: 600, name: "1280x600" },
];

if (SMOKE) VIEWPORTS.splice(1);
const problems = [];

const THEMES = ["forge", "light"];

const SECTIONS = [
  { id: "overview", name: "Panoramica" },
  { id: "deck-builder", name: "Deck Builder" },
  { id: "shelf", name: "Scaffale" },
  { id: "stats", name: "Laboratorio" },
  { id: "combo", name: "Combo Lab" },
  { id: "news", name: "Il Banditore" },
  { id: "settings", name: "Impostazioni" },
];

async function main() {
  if (!fs.existsSync(OUT_DIR)) {
    fs.mkdirSync(OUT_DIR, { recursive: true });
  }

  console.log(`Connecting to ${BASE_URL}...`);
  let browser;
  if (CHROMIUM_PATH) {
    console.log(`Using custom Chromium: ${CHROMIUM_PATH}`);
    browser = await chromium.launch({ headless: true, executablePath: CHROMIUM_PATH });
  } else {
    try {
      browser = await chromium.launch({ headless: true });
    } catch {
      try {
        browser = await chromium.launch({ headless: true, channel: "msedge" });
      } catch {
        browser = await chromium.launch({ headless: true, channel: "chrome" });
      }
    }
  }

  let totalScreenshots = 0;
  let totalAxeViolations = 0;

  try {
    for (const vp of VIEWPORTS) {
      console.log(`\n--- Viewport ${vp.name} ---`);
      const context = await browser.newContext({
        viewport: { width: vp.width, height: vp.height },
      });
      const page = await context.newPage();
      page.on("pageerror", (err) => problems.push(`pageerror: ${err.message}`));
      page.on("response", (res) => {
        if (res.status() >= 400) problems.push(`HTTP ${res.status()}: ${res.url()}`);
      });
      page.on("console", (msg) => {
        // The generic "Failed to load resource" line is reported with its URL by the response listener.
        if (msg.type() === "error" && !msg.text().startsWith("Failed to load resource")) {
          problems.push(`console.error: ${msg.text()}`);
        }
      });

      // Load initial page with mock mode
      await page.goto(BASE_URL, { waitUntil: "networkidle" });

      // Dismiss welcome modal or toast if present
      const dismissModal = page.locator('button:has-text("Inizia"), button:has-text("Chiudi"), [aria-label="Chiudi"]');
      if ((await dismissModal.count()) > 0) {
        try {
          await dismissModal.first().click({ timeout: 1000 });
        } catch {
          // ignore if already gone
        }
      }

      for (const theme of THEMES) {
        console.log(`  Tema: ${theme}`);
        // The theme goes through the app's own settings, so Settings shows the theme being captured.
        await page.evaluate((t) => {
          try {
            const saved = JSON.parse(localStorage.getItem("duelforge.settings") || "{}");
            localStorage.setItem("duelforge.settings", JSON.stringify({ ...saved, theme: t }));
            localStorage.setItem("duelforge.lastDeck", "2");
          } catch {
            // ignore
          }
        }, theme);
        await page.reload({ waitUntil: "networkidle" });
        if ((await dismissModal.count()) > 0) {
          try {
            await dismissModal.first().click({ timeout: 1000 });
          } catch {
            // ignore if already gone
          }
        }

        await page.waitForTimeout(300);

        for (const section of SECTIONS) {
          // Switch section by clicking sidebar button (via data attributes or accessible name)
          const navBtn = page.locator(`button[data-nav-section="${section.id}"], button[data-section="${section.id}"]`).first();
          if (await navBtn.count()) {
            await navBtn.click();
          } else {
            const byRole = page.getByRole("button", { name: new RegExp(section.name, "i") }).first();
            if (await byRole.count()) {
              await byRole.click();
            } else {
              // Fallback DOM dispatch
              await page.evaluate((secId) => {
                const btn = document.querySelector(`button[data-nav-section="${secId}"]`) ||
                            Array.from(document.querySelectorAll("button")).find((b) => b.getAttribute("data-section") === secId);
                if (btn) btn.click();
              }, section.id);
            }
          }

          if (section.id === "stats") {
            await page.waitForTimeout(200);
            const linksTab = page.getByRole("tab", { name: /Collegamenti/i })
              .or(page.locator('button:has-text("Collegamenti")'))
              .first();
            if (await linksTab.count()) {
              await linksTab.click();
            }
          }

          if (section.id === "combo") {
            await page.waitForTimeout(300);
            const searchBtn = page.getByRole("button", { name: /Cerca le combo/i }).first();
            if (await searchBtn.count()) {
              await searchBtn.click();
              await page.waitForTimeout(1000);
            }

            const firstBoard = page.locator('div[role="button"]:has(span.score-bar)').first();
            if (await firstBoard.count()) {
              await firstBoard.click();
              await page.waitForTimeout(400);

              const detailFile = `${theme}_${vp.name}_combo_detail.png`;
              await page.screenshot({ path: path.join(OUT_DIR, detailFile), fullPage: false });
              totalScreenshots++;
              console.log(`    ✓ ${detailFile}`);

              const compareBtns = page.locator('button:has-text("Confronta")');
              if ((await compareBtns.count()) > 0) {
                await compareBtns.first().click();
                await page.waitForTimeout(200);

                const vsBtn = page.locator('button:has-text("vs #")').first();
                if (await vsBtn.count()) {
                  await vsBtn.click();
                  await page.waitForTimeout(400);

                  const compareFile = `${theme}_${vp.name}_combo_compare.png`;
                  await page.screenshot({ path: path.join(OUT_DIR, compareFile), fullPage: false });
                  totalScreenshots++;
                  console.log(`    ✓ ${compareFile}`);

                  if (RUN_AXE) {
                    try {
                      const compareAxe = await new AxeBuilder({ page })
                        .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
                        .analyze();
                      if (compareAxe.violations.length > 0) {
                        console.warn(`    ⚠ Axe: ${compareAxe.violations.length} violazioni nel confronto (${theme}):`);
                        for (const v of compareAxe.violations) {
                          console.warn(`       - [${v.impact || "info"}] ${v.id}: ${v.description} (${v.nodes.length} occorrenze)`);
                        }
                        totalAxeViolations += compareAxe.violations.length;
                      } else {
                        console.log(`    ✓ Axe compare OK: 0 violazioni`);
                      }
                    } catch (err) {
                      console.warn(`    ⚠ Axe error on compare:`, err.message);
                    }
                  }

                  const closeBtn = page.locator('button:has-text("Chiudi"), [aria-label="Chiudi"]').first();
                  if (await closeBtn.count()) {
                    await closeBtn.click();
                    await page.waitForTimeout(200);
                  }
                }
              }
            }
          }

          await page.waitForTimeout(400);

          if (SMOKE && (await page.locator("#root").innerText()).trim().length === 0) {
            problems.push(`empty page: ${section.id} (${theme})`);
          }

          const fileName = `${theme}_${vp.name}_${section.id}.png`;
          const filePath = path.join(OUT_DIR, fileName);
          await page.screenshot({ path: filePath, fullPage: false });
          totalScreenshots++;
          console.log(`    ✓ ${fileName}`);

          if (RUN_AXE) {
            try {
              const results = await new AxeBuilder({ page })
                .withTags(["wcag2a", "wcag2aa", "wcag21a", "wcag21aa"])
                .analyze();

              if (results.violations.length > 0) {
                console.warn(`    ⚠ Axe: ${results.violations.length} violazioni in ${section.id} (${theme}):`);
                for (const v of results.violations) {
                  console.warn(`       - [${v.impact || "info"}] ${v.id}: ${v.description} (${v.nodes.length} occorrenze)`);
                }
                totalAxeViolations += results.violations.length;
              } else {
                console.log(`    ✓ Axe OK: 0 violazioni`);
              }
            } catch (err) {
              console.warn(`    ⚠ Axe error on ${section.id}:`, err.message);
            }
          }
        }
      }

      await context.close();
    }

    console.log(`\nCompletato! ${totalScreenshots} screenshot salvati in ${OUT_DIR}`);
    if (RUN_AXE) {
      console.log(`Axe violazioni totali: ${totalAxeViolations}`);
    }
  } finally {
    await browser.close();
  }
  if (SMOKE && problems.length > 0) {
    console.error(`\nProva fumo fallita (${problems.length}):`);
    for (const p of new Set(problems)) console.error(`  - ${p}`);
    process.exit(1);
  }
}

main().catch((err) => {
  console.error("Errore durante la cattura degli screenshot:", err);
  process.exit(1);
});
