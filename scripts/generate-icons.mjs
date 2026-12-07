#!/usr/bin/env node
/**
 * Deterministic brand icon export pipeline for Tile.
 *
 * Generates all PNG, Windows ICO, and macOS ICNS assets from the two canonical
 * SVG masters under apps/tile/icons/source/:
 *   - apps/tile/icons/source/icon.svg
 *   - apps/tile/icons/source/menubar-template.svg
 *
 * Uses only Node.js built-ins plus a locally installed Chromium/Chrome/Edge
 * browser in headless mode so no extra npm dependencies are required.
 * Set CHROME_PATH to override browser auto-detection.
 */

import { spawn } from "node:child_process";
import fs from "node:fs";
import http from "node:http";
import os from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO_ROOT = path.resolve(
  path.dirname(fileURLToPath(import.meta.url)),
  "..",
);
const ICONS_DIR = path.join(REPO_ROOT, "apps", "tile", "icons");
const SOURCE_DIR = path.join(ICONS_DIR, "source");
const UI_PUBLIC_ICON = path.join(
  REPO_ROOT,
  "apps",
  "tile",
  "ui",
  "public",
  "icon.png",
);

const ICON_SVG_PATH = path.join(SOURCE_DIR, "icon.svg");
const TEMPLATE_SVG_PATH = path.join(SOURCE_DIR, "menubar-template.svg");

// macOS HIG icon grid: 824x824 squircle centered inside a 1024x1024 canvas
// (100px transparent margin on every side, ~9.77% per side).
const MACOS_CANVAS = 1024;
const MACOS_INNER = 824;
const MACOS_MARGIN = (MACOS_CANVAS - MACOS_INNER) / 2;

const FULL_BLEED_SIZES = [16, 24, 32, 48, 64, 128, 256, 512];
const ICO_SIZES = [16, 24, 32, 48, 64, 256];
const MACOS_SIZES = [16, 32, 64, 128, 256, 512, 1024];
const TEMPLATE_SIZE = 44;

// Standard PNG-payload ICNS chunk table covering 16..1024 (@1x and @2x).
const ICNS_CHUNKS = [
  ["icp4", 16],
  ["ic11", 32],
  ["icp5", 32],
  ["ic12", 64],
  ["icp6", 64],
  ["ic07", 128],
  ["ic13", 256],
  ["ic08", 256],
  ["ic14", 512],
  ["ic09", 512],
  ["ic10", 1024],
];

function findPlaywrightChromium() {
  const roots = [
    process.env.PLAYWRIGHT_BROWSERS_PATH,
    process.platform === "win32" && process.env.LOCALAPPDATA
      ? path.join(process.env.LOCALAPPDATA, "ms-playwright")
      : null,
    process.platform === "darwin"
      ? path.join(os.homedir(), "Library", "Caches", "ms-playwright")
      : null,
    path.join(os.homedir(), ".cache", "ms-playwright"),
  ].filter(Boolean);

  for (const root of roots) {
    if (!fs.existsSync(root)) continue;
    const dirs = fs
      .readdirSync(root)
      .filter((name) => name.startsWith("chromium-"))
      .sort()
      .reverse();
    for (const dir of dirs) {
      const candidates =
        process.platform === "win32"
          ? [
              path.join(root, dir, "chrome-win64", "chrome.exe"),
              path.join(root, dir, "chrome-win", "chrome.exe"),
            ]
          : process.platform === "darwin"
            ? [
                path.join(
                  root,
                  dir,
                  "chrome-mac-arm64",
                  "Google Chrome for Testing.app",
                  "Contents",
                  "MacOS",
                  "Google Chrome for Testing",
                ),
                path.join(
                  root,
                  dir,
                  "chrome-mac-x64",
                  "Google Chrome for Testing.app",
                  "Contents",
                  "MacOS",
                  "Google Chrome for Testing",
                ),
                path.join(
                  root,
                  dir,
                  "chrome-mac",
                  "Chromium.app",
                  "Contents",
                  "MacOS",
                  "Chromium",
                ),
              ]
            : [
                path.join(root, dir, "chrome-linux64", "chrome"),
                path.join(root, dir, "chrome-linux", "chrome"),
              ];
      for (const candidate of candidates) {
        if (fs.existsSync(candidate)) return candidate;
      }
    }
  }
  return null;
}

function findBrowser() {
  if (process.env.CHROME_PATH) {
    if (!fs.existsSync(process.env.CHROME_PATH)) {
      throw new Error(`CHROME_PATH does not exist: ${process.env.CHROME_PATH}`);
    }
    return process.env.CHROME_PATH;
  }

  const candidates =
    process.platform === "win32"
      ? [
          path.join(
            process.env.ProgramFiles || "C:\\Program Files",
            "Google",
            "Chrome",
            "Application",
            "chrome.exe",
          ),
          path.join(
            process.env["ProgramFiles(x86)"] || "C:\\Program Files (x86)",
            "Google",
            "Chrome",
            "Application",
            "chrome.exe",
          ),
          process.env.LOCALAPPDATA
            ? path.join(
                process.env.LOCALAPPDATA,
                "Google",
                "Chrome",
                "Application",
                "chrome.exe",
              )
            : null,
          path.join(
            process.env.ProgramFiles || "C:\\Program Files",
            "Microsoft",
            "Edge",
            "Application",
            "msedge.exe",
          ),
          path.join(
            process.env["ProgramFiles(x86)"] || "C:\\Program Files (x86)",
            "Microsoft",
            "Edge",
            "Application",
            "msedge.exe",
          ),
          process.env.LOCALAPPDATA
            ? path.join(
                process.env.LOCALAPPDATA,
                "Microsoft",
                "Edge",
                "Application",
                "msedge.exe",
              )
            : null,
        ].filter(Boolean)
      : process.platform === "darwin"
        ? [
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
            "/Applications/Chromium.app/Contents/MacOS/Chromium",
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
          ]
        : [
            "/usr/bin/chromium",
            "/usr/bin/chromium-browser",
            "/usr/bin/google-chrome",
            "/usr/bin/microsoft-edge",
          ];

  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) return candidate;
  }

  const playwrightBrowser = findPlaywrightChromium();
  if (playwrightBrowser) return playwrightBrowser;

  throw new Error(
    "Could not find a Chromium/Chrome/Edge browser to rasterize SVGs. " +
      "Set CHROME_PATH to a Chromium-based browser executable.",
  );
}

function buildRendererHtml() {
  return `<!doctype html>
<html>
  <head>
    <meta charset="utf-8" />
    <title>Tile Icon Renderer</title>
  </head>
  <body>
    <script>
      const FULL_BLEED_SIZES = ${JSON.stringify(FULL_BLEED_SIZES)};
      const MACOS_SIZES = ${JSON.stringify(MACOS_SIZES)};
      const MACOS_CANVAS = ${MACOS_CANVAS};
      const MACOS_INNER = ${MACOS_INNER};
      const MACOS_MARGIN = ${MACOS_MARGIN};
      const TEMPLATE_SIZE = ${TEMPLATE_SIZE};

      function loadImage(url) {
        return new Promise((resolve, reject) => {
          const img = new Image();
          img.onload = async () => {
            try {
              if (img.decode) await img.decode();
              resolve(img);
            } catch (err) {
              reject(err);
            }
          };
          img.onerror = () => reject(new Error("Failed to load " + url));
          img.src = url;
        });
      }

      function createCanvas(size) {
        const canvas = document.createElement("canvas");
        canvas.width = size;
        canvas.height = size;
        const ctx = canvas.getContext("2d");
        ctx.imageSmoothingEnabled = true;
        ctx.imageSmoothingQuality = "high";
        return { canvas, ctx };
      }

      // Progressive halving keeps small icons crisp and free of aliasing
      // artifacts when downsampling from the 1024x1024 vector render.
      function downsampleTo(sourceCanvas, targetSize) {
        if (sourceCanvas.width === targetSize) {
          return sourceCanvas;
        }
        let current = sourceCanvas;
        while (current.width / 2 >= targetSize * 1.5) {
          const nextSize = Math.round(current.width / 2);
          const { canvas, ctx } = createCanvas(nextSize);
          ctx.drawImage(current, 0, 0, nextSize, nextSize);
          current = canvas;
        }
        const { canvas, ctx } = createCanvas(targetSize);
        ctx.drawImage(current, 0, 0, targetSize, targetSize);
        return canvas;
      }

      function canvasToBase64Png(canvas) {
        const prefix = "data:image/png;base64,";
        const url = canvas.toDataURL("image/png");
        if (!url.startsWith(prefix)) {
          throw new Error("Unexpected canvas data URL format");
        }
        return url.slice(prefix.length);
      }

      async function run() {
        const [iconImg, templateImg] = await Promise.all([
          loadImage("/icon.svg"),
          loadImage("/menubar-template.svg"),
        ]);

        // Full-bleed master at 1024x1024 from canonical icon.svg.
        const fullMaster = createCanvas(1024);
        fullMaster.ctx.drawImage(iconImg, 0, 0, 1024, 1024);

        const fullBleed = {};
        for (const size of FULL_BLEED_SIZES) {
          const rendered = downsampleTo(fullMaster.canvas, size);
          fullBleed[String(size)] = canvasToBase64Png(rendered);
        }

        // macOS HIG master: 824x824 squircle centered in 1024x1024 canvas.
        const macMaster = createCanvas(MACOS_CANVAS);
        macMaster.ctx.drawImage(
          fullMaster.canvas,
          MACOS_MARGIN,
          MACOS_MARGIN,
          MACOS_INNER,
          MACOS_INNER,
        );

        const macos = {};
        for (const size of MACOS_SIZES) {
          const rendered = downsampleTo(macMaster.canvas, size);
          macos[String(size)] = canvasToBase64Png(rendered);
        }

        // Monochrome menu bar template: render vector directly at 44x44 and
        // enforce RGB=(0,0,0) across every pixel so shape lives strictly in alpha.
        const tpl = createCanvas(TEMPLATE_SIZE);
        tpl.ctx.drawImage(templateImg, 0, 0, TEMPLATE_SIZE, TEMPLATE_SIZE);
        const imgData = tpl.ctx.getImageData(0, 0, TEMPLATE_SIZE, TEMPLATE_SIZE);
        const data = imgData.data;
        for (let i = 0; i < data.length; i += 4) {
          data[i] = 0;
          data[i + 1] = 0;
          data[i + 2] = 0;
        }
        tpl.ctx.putImageData(imgData, 0, 0);

        const payload = {
          fullBleed,
          macos,
          template: canvasToBase64Png(tpl.canvas),
        };

        await fetch("/result", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify(payload),
        });
      }

      run().catch(async (err) => {
        await fetch("/error", {
          method: "POST",
          headers: { "Content-Type": "text/plain" },
          body: String(err && err.stack ? err.stack : err),
        });
      });
    </script>
  </body>
</html>`;
}

function encodeIco(frames) {
  // ICONDIR (6 bytes) + N * ICONDIRENTRY (16 bytes each) + PNG payloads
  const headerSize = 6 + frames.length * 16;
  const totalSize = frames.reduce((sum, f) => sum + f.png.length, headerSize);
  const out = Buffer.alloc(totalSize);

  out.writeUInt16LE(0, 0); // reserved
  out.writeUInt16LE(1, 2); // type: 1 = icon
  out.writeUInt16LE(frames.length, 4);

  let dataOffset = headerSize;
  for (let i = 0; i < frames.length; i++) {
    const { size, png } = frames[i];
    const entryOffset = 6 + i * 16;
    const dimByte = size >= 256 ? 0 : size;

    out.writeUInt8(dimByte, entryOffset + 0);
    out.writeUInt8(dimByte, entryOffset + 1);
    out.writeUInt8(0, entryOffset + 2); // color palette count
    out.writeUInt8(0, entryOffset + 3); // reserved
    out.writeUInt16LE(1, entryOffset + 4); // color planes
    out.writeUInt16LE(32, entryOffset + 6); // bits per pixel
    out.writeUInt32LE(png.length, entryOffset + 8);
    out.writeUInt32LE(dataOffset, entryOffset + 12);

    png.copy(out, dataOffset);
    dataOffset += png.length;
  }

  return out;
}

function encodeIcns(chunks) {
  const totalSize = chunks.reduce((sum, c) => sum + 8 + c.png.length, 8);
  const out = Buffer.alloc(totalSize);

  out.write("icns", 0, 4, "ascii");
  out.writeUInt32BE(totalSize, 4);

  let offset = 8;
  for (const { type, png } of chunks) {
    out.write(type, offset, 4, "ascii");
    out.writeUInt32BE(8 + png.length, offset + 4);
    png.copy(out, offset + 8);
    offset += 8 + png.length;
  }

  return out;
}

async function renderSvgs(browserPath, iconSvg, templateSvg) {
  const html = buildRendererHtml();
  let resolveResult;
  let rejectResult;
  const resultPromise = new Promise((resolve, reject) => {
    resolveResult = resolve;
    rejectResult = reject;
  });

  const server = http.createServer((req, res) => {
    if (req.method === "GET" && req.url === "/render.html") {
      res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
      res.end(html);
      return;
    }
    if (req.method === "GET" && req.url === "/icon.svg") {
      res.writeHead(200, { "Content-Type": "image/svg+xml; charset=utf-8" });
      res.end(iconSvg);
      return;
    }
    if (req.method === "GET" && req.url === "/menubar-template.svg") {
      res.writeHead(200, { "Content-Type": "image/svg+xml; charset=utf-8" });
      res.end(templateSvg);
      return;
    }
    if (req.method === "POST" && (req.url === "/result" || req.url === "/error")) {
      const chunks = [];
      req.on("data", (chunk) => chunks.push(chunk));
      req.on("end", () => {
        const body = Buffer.concat(chunks).toString("utf8");
        res.writeHead(200, { "Content-Type": "text/plain" });
        res.end("ok");
        if (req.url === "/result") {
          try {
            resolveResult(JSON.parse(body));
          } catch (err) {
            rejectResult(err);
          }
        } else {
          rejectResult(new Error(`Browser renderer failed:\n${body}`));
        }
      });
      return;
    }
    res.writeHead(404);
    res.end("not found");
  });

  await new Promise((resolve, reject) => {
    server.once("error", reject);
    server.listen(0, "127.0.0.1", resolve);
  });

  const { port } = server.address();
  const profileDir = fs.mkdtempSync(path.join(os.tmpdir(), "tile-icon-gen-"));
  const url = `http://127.0.0.1:${port}/render.html`;

  const child = spawn(
    browserPath,
    [
      "--headless=new",
      "--no-sandbox",
      "--disable-gpu",
      "--disable-dev-shm-usage",
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-extensions",
      "--disable-background-networking",
      "--disable-sync",
      "--metrics-recording-only",
      "--mute-audio",
      "--hide-scrollbars",
      "--force-color-profile=srgb",
      `--user-data-dir=${profileDir}`,
      url,
    ],
    { stdio: ["ignore", "pipe", "pipe"] },
  );

  let stderr = "";
  child.stderr.on("data", (chunk) => {
    stderr += chunk.toString("utf8");
  });

  const timeout = setTimeout(() => {
    rejectResult(
      new Error(`Timed out waiting for headless browser to render icons.\n${stderr}`),
    );
  }, 30_000);

  child.once("error", (err) => {
    rejectResult(err);
  });
  child.once("exit", (code) => {
    rejectResult(
      new Error(
        `Headless browser exited prematurely with code ${code}.\n${stderr}`,
      ),
    );
  });

  const onSignal = (signal) => {
    rejectResult(new Error(`Interrupted by ${signal} while rendering icons.`));
  };
  process.once("SIGINT", onSignal);
  process.once("SIGTERM", onSignal);

  try {
    return await resultPromise;
  } finally {
    process.off("SIGINT", onSignal);
    process.off("SIGTERM", onSignal);
    clearTimeout(timeout);
    server.closeAllConnections?.();
    server.close();
    if (!child.killed) {
      child.kill();
    }
    await new Promise((resolve) => {
      if (child.exitCode !== null || child.signalCode !== null) {
        resolve();
        return;
      }
      child.once("close", resolve);
      setTimeout(resolve, 2000);
    });
    try {
      fs.rmSync(profileDir, {
        recursive: true,
        force: true,
        maxRetries: 5,
        retryDelay: 100,
      });
    } catch {
      // Best-effort cleanup of temp browser profile.
    }
  }
}

async function main() {
  const checkMode = process.argv.includes("--check");
  const iconSvg = fs.readFileSync(ICON_SVG_PATH, "utf8");
  const templateSvg = fs.readFileSync(TEMPLATE_SVG_PATH, "utf8");
  const browserPath = findBrowser();

  const rendered = await renderSvgs(browserPath, iconSvg, templateSvg);

  const fullPng = (size) => Buffer.from(rendered.fullBleed[String(size)], "base64");
  const macPng = (size) => Buffer.from(rendered.macos[String(size)], "base64");
  const templatePng = Buffer.from(rendered.template, "base64");

  const icoBuffer = encodeIco(
    ICO_SIZES.map((size) => ({ size, png: fullPng(size) })),
  );
  const icnsBuffer = encodeIcns(
    ICNS_CHUNKS.map(([type, size]) => ({ type, png: macPng(size) })),
  );

  const icon512 = fullPng(512);
  const outputs = [
    [path.join(ICONS_DIR, "32x32.png"), fullPng(32)],
    [path.join(ICONS_DIR, "128x128.png"), fullPng(128)],
    [path.join(ICONS_DIR, "128x128@2x.png"), fullPng(256)],
    [path.join(ICONS_DIR, "icon.png"), icon512],
    [UI_PUBLIC_ICON, icon512],
    [path.join(ICONS_DIR, "menubar-template.png"), templatePng],
    [path.join(ICONS_DIR, "icon.ico"), icoBuffer],
    [path.join(ICONS_DIR, "icon.icns"), icnsBuffer],
  ];

  if (checkMode) {
    const mismatches = [];
    for (const [targetPath, expected] of outputs) {
      const actual = fs.existsSync(targetPath)
        ? fs.readFileSync(targetPath)
        : null;
      if (!actual || !actual.equals(expected)) {
        mismatches.push(path.relative(REPO_ROOT, targetPath));
      }
    }
    if (mismatches.length > 0) {
      console.error("Icon outputs are out of date:\n" + mismatches.join("\n"));
      process.exit(1);
    }
    console.log("All generated icon assets match canonical SVGs.");
    return;
  }

  for (const [targetPath, buffer] of outputs) {
    fs.writeFileSync(targetPath, buffer);
    console.log(
      `wrote ${path.relative(REPO_ROOT, targetPath)} (${buffer.length} bytes)`,
    );
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
