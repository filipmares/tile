#!/usr/bin/env node
/**
 * Deterministic installer and distribution brand asset generator for Tile.
 *
 * Loads the canonical Morning Peach Prism SVG master
 * (`apps/tile/icons/source/icon.svg`) and the macOS DMG layout coordinates
 * from `apps/tile/tauri.conf.json`, then produces:
 *   - apps/tile/macos/dmg-background.png  (1320x800 @ 144 DPI = 660x400 pt @2x)
 *   - apps/tile/windows/header.bmp        (150x57 24-bit BI_RGB Windows BMP)
 *   - apps/tile/windows/sidebar.bmp       (164x314 24-bit BI_RGB Windows BMP)
 *   - docs/assets/social-preview.png      (1280x640 sRGB PNG)
 *
 * Uses only Node.js built-ins plus a locally installed Chromium/Chrome/Edge
 * browser in headless mode so no extra npm dependencies are required.
 * Set CHROME_PATH to override browser auto-detection.
 *
 * Note: `--check` verifies byte-for-byte determinism on the same host
 * environment (matching `scripts/generate-icons.mjs`); output bytes can vary
 * across OSes or browser versions due to system font rasterization.
 *
 * Usage:
 *   node scripts/generate-installer-assets.mjs
 *   node scripts/generate-installer-assets.mjs --check
 *   node scripts/generate-installer-assets.mjs --preview-dir <dir>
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
const TAURI_CONF_PATH = path.join(REPO_ROOT, "apps", "tile", "tauri.conf.json");
const ICON_SVG_PATH = path.join(
  REPO_ROOT,
  "apps",
  "tile",
  "icons",
  "source",
  "icon.svg",
);
const ALLO_FONT_PATH = path.join(
  REPO_ROOT,
  "apps",
  "tile",
  "ui",
  "src",
  "fonts",
  "AlloVariableFriendly.woff2",
);

const DMG_BACKGROUND_PATH = path.join(
  REPO_ROOT,
  "apps",
  "tile",
  "macos",
  "dmg-background.png",
);
const NSIS_HEADER_PATH = path.join(
  REPO_ROOT,
  "apps",
  "tile",
  "windows",
  "header.bmp",
);
const NSIS_SIDEBAR_PATH = path.join(
  REPO_ROOT,
  "apps",
  "tile",
  "windows",
  "sidebar.bmp",
);
const SOCIAL_PREVIEW_PATH = path.join(
  REPO_ROOT,
  "docs",
  "assets",
  "social-preview.png",
);

// Exact asset specifications
const DMG_RETINA_SCALE = 2;
const DMG_DPI_144_PPM = 5669; // Math.round(144 / 0.0254) = 5669 px/m (~144 DPI)
const NSIS_HEADER_WIDTH = 150;
const NSIS_HEADER_HEIGHT = 57;
const NSIS_SIDEBAR_WIDTH = 164;
const NSIS_SIDEBAR_HEIGHT = 314;
const SOCIAL_WIDTH = 1280;
const SOCIAL_HEIGHT = 640;

const PNG_SIGNATURE = Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]);

// Standard IEEE 802.3 CRC32 table for PNG chunks.
const CRC32_TABLE = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) {
      c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    }
    table[n] = c >>> 0;
  }
  return table;
})();

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC32_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

/**
 * Inserts (or replaces) a PNG `pHYs` chunk immediately after `IHDR` so macOS
 * Finder renders the 2x pixel canvas at its exact logical point size on Retina
 * and non-Retina displays alike.
 */
function setPngPhysChunk(pngBuffer, pixelsPerMeterX, pixelsPerMeterY) {
  if (pngBuffer.length < 33 || !pngBuffer.subarray(0, 8).equals(PNG_SIGNATURE)) {
    throw new Error("Invalid PNG buffer");
  }

  const chunks = [];
  let offset = 8;
  while (offset < pngBuffer.length) {
    const len = pngBuffer.readUInt32BE(offset);
    const type = pngBuffer.toString("ascii", offset + 4, offset + 8);
    const total = 12 + len;
    if (offset + total > pngBuffer.length) {
      throw new Error("Truncated PNG chunk");
    }
    if (type !== "pHYs") {
      chunks.push({ type, raw: pngBuffer.subarray(offset, offset + total) });
    }
    offset += total;
  }

  const physData = Buffer.alloc(9);
  physData.writeUInt32BE(pixelsPerMeterX, 0);
  physData.writeUInt32BE(pixelsPerMeterY, 4);
  physData.writeUInt8(1, 8); // unit: meter

  const physTypeAndData = Buffer.concat([Buffer.from("pHYs", "ascii"), physData]);
  const physChunk = Buffer.alloc(12 + 9);
  physChunk.writeUInt32BE(9, 0);
  physTypeAndData.copy(physChunk, 4);
  physChunk.writeUInt32BE(crc32(physTypeAndData), 17);

  const out = [PNG_SIGNATURE];
  let inserted = false;
  for (const chunk of chunks) {
    out.push(chunk.raw);
    if (chunk.type === "IHDR" && !inserted) {
      out.push(physChunk);
      inserted = true;
    }
  }
  if (!inserted) {
    throw new Error("PNG missing IHDR chunk");
  }
  return Buffer.concat(out);
}

/**
 * Encodes opaque top-down RGBA pixel bytes into a valid 24-bit uncompressed
 * bottom-up Windows BMP (`BITMAPFILEHEADER` + `BITMAPINFOHEADER`, `BI_RGB`)
 * compatible with NSIS MUI2 `MUI_HEADERIMAGE_BITMAP` and
 * `MUI_WELCOMEFINISHPAGE_BITMAP`.
 */
function encodeBmp24(width, height, rgbaBuffer) {
  if (rgbaBuffer.length !== width * height * 4) {
    throw new Error(
      `Expected ${width * height * 4} RGBA bytes for ${width}x${height}, got ${rgbaBuffer.length}`,
    );
  }

  const rowBytes = width * 3;
  const rowStride = (rowBytes + 3) & ~3;
  const pixelDataSize = rowStride * height;
  const fileSize = 54 + pixelDataSize;
  const out = Buffer.alloc(fileSize, 0);

  // BITMAPFILEHEADER (14 bytes)
  out.write("BM", 0, 2, "ascii");
  out.writeUInt32LE(fileSize, 2);
  out.writeUInt16LE(0, 6);
  out.writeUInt16LE(0, 8);
  out.writeUInt32LE(54, 10);

  // BITMAPINFOHEADER (40 bytes)
  out.writeUInt32LE(40, 14); // biSize
  out.writeInt32LE(width, 18); // biWidth
  out.writeInt32LE(height, 22); // biHeight (>0 = bottom-up DIB)
  out.writeUInt16LE(1, 26); // biPlanes
  out.writeUInt16LE(24, 28); // biBitCount (24-bit BGR)
  out.writeUInt32LE(0, 30); // biCompression = BI_RGB
  out.writeUInt32LE(pixelDataSize, 34); // biSizeImage
  out.writeInt32LE(3780, 38); // biXPelsPerMeter (96 DPI)
  out.writeInt32LE(3780, 42); // biYPelsPerMeter (96 DPI)
  out.writeUInt32LE(0, 46); // biClrUsed
  out.writeUInt32LE(0, 50); // biClrImportant

  for (let y = 0; y < height; y++) {
    const srcRow = (height - 1 - y) * width * 4;
    const dstRow = 54 + y * rowStride;
    for (let x = 0; x < width; x++) {
      const si = srcRow + x * 4;
      const di = dstRow + x * 3;
      const a = rgbaBuffer[si + 3];
      if (a === 255) {
        out[di + 0] = rgbaBuffer[si + 2]; // B
        out[di + 1] = rgbaBuffer[si + 1]; // G
        out[di + 2] = rgbaBuffer[si + 0]; // R
      } else {
        // Composite any stray semi-transparent pixel over pure white
        const inv = 255 - a;
        out[di + 0] = Math.round((rgbaBuffer[si + 2] * a + 255 * inv) / 255);
        out[di + 1] = Math.round((rgbaBuffer[si + 1] * a + 255 * inv) / 255);
        out[di + 2] = Math.round((rgbaBuffer[si + 0] * a + 255 * inv) / 255);
      }
    }
  }

  return out;
}

/**
 * Decodes a 24-bit bottom-up BI_RGB BMP back into top-down RGBA bytes so
 * inspection previews verify the exact serialized BMP file bytes.
 */
function decodeBmp24(bmpBuffer) {
  if (bmpBuffer.length < 54 || bmpBuffer.toString("ascii", 0, 2) !== "BM") {
    throw new Error("Invalid BMP signature");
  }
  const dataOffset = bmpBuffer.readUInt32LE(10);
  const headerSize = bmpBuffer.readUInt32LE(14);
  const width = bmpBuffer.readInt32LE(18);
  const height = bmpBuffer.readInt32LE(22);
  const planes = bmpBuffer.readUInt16LE(26);
  const bitCount = bmpBuffer.readUInt16LE(28);
  const compression = bmpBuffer.readUInt32LE(30);

  if (
    headerSize !== 40 ||
    width <= 0 ||
    height <= 0 ||
    planes !== 1 ||
    bitCount !== 24 ||
    compression !== 0
  ) {
    throw new Error(
      `Unsupported BMP header: size=${headerSize} ${width}x${height} planes=${planes} bpp=${bitCount} comp=${compression}`,
    );
  }

  const rowStride = (width * 3 + 3) & ~3;
  if (dataOffset + rowStride * height > bmpBuffer.length) {
    throw new Error("Truncated BMP pixel data");
  }

  const rgba = Buffer.alloc(width * height * 4);
  for (let y = 0; y < height; y++) {
    const srcRow = dataOffset + (height - 1 - y) * rowStride;
    const dstRow = y * width * 4;
    for (let x = 0; x < width; x++) {
      const si = srcRow + x * 3;
      const di = dstRow + x * 4;
      rgba[di + 0] = bmpBuffer[si + 2]; // R
      rgba[di + 1] = bmpBuffer[si + 1]; // G
      rgba[di + 2] = bmpBuffer[si + 0]; // B
      rgba[di + 3] = 255;
    }
  }
  return { width, height, rgba };
}

function loadDmgLayout() {
  const conf = JSON.parse(fs.readFileSync(TAURI_CONF_PATH, "utf8"));
  const dmg = conf?.bundle?.macOS?.dmg;
  if (!dmg || !dmg.windowSize || !dmg.appPosition || !dmg.applicationFolderPosition) {
    throw new Error(
      "apps/tile/tauri.conf.json must define bundle.macOS.dmg.{windowSize, appPosition, applicationFolderPosition}",
    );
  }
  return {
    width: dmg.windowSize.width,
    height: dmg.windowSize.height,
    appX: dmg.appPosition.x,
    appY: dmg.appPosition.y,
    appsX: dmg.applicationFolderPosition.x,
    appsY: dmg.applicationFolderPosition.y,
  };
}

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
    "Could not find a Chromium/Chrome/Edge browser to render installer assets. " +
      "Set CHROME_PATH to a Chromium-based browser executable.",
  );
}

function buildRendererHtml(dmgLayout, includePreviews) {
  return `<!doctype html>
<html>
  <head>
    <meta charset="utf-8" />
    <title>Tile Installer &amp; Distribution Asset Renderer</title>
  </head>
  <body>
    <script>
      const DMG = ${JSON.stringify(dmgLayout)};
      const DMG_SCALE = ${DMG_RETINA_SCALE};
      const HEADER_W = ${NSIS_HEADER_WIDTH};
      const HEADER_H = ${NSIS_HEADER_HEIGHT};
      const SIDEBAR_W = ${NSIS_SIDEBAR_WIDTH};
      const SIDEBAR_H = ${NSIS_SIDEBAR_HEIGHT};
      const SOCIAL_W = ${SOCIAL_WIDTH};
      const SOCIAL_H = ${SOCIAL_HEIGHT};
      const INCLUDE_PREVIEWS = ${JSON.stringify(includePreviews)};

      const SANS_MAC = '"Allo", -apple-system, BlinkMacSystemFont, "SF Pro Display", "SF Pro Text", "Segoe UI", "Helvetica Neue", Arial, sans-serif';
      const SANS_WIN = '"Allo", "Segoe UI Variable Text", "Segoe UI Variable", "Segoe UI", system-ui, sans-serif';
      const MONO = '"JetBrains Mono", "Cascadia Mono", ui-monospace, "SF Mono", Menlo, Consolas, monospace';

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

      function createCanvas(w, h) {
        const canvas = document.createElement("canvas");
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext("2d", { willReadFrequently: true });
        ctx.imageSmoothingEnabled = true;
        ctx.imageSmoothingQuality = "high";
        return { canvas, ctx };
      }

      // Progressive halving keeps downsampled icons razor-sharp without ringing.
      function downsampleSquare(sourceCanvas, targetSize) {
        if (sourceCanvas.width === targetSize && sourceCanvas.height === targetSize) {
          return sourceCanvas;
        }
        let current = sourceCanvas;
        while (current.width / 2 >= targetSize * 1.5) {
          const next = Math.round(current.width / 2);
          const { canvas, ctx } = createCanvas(next, next);
          ctx.drawImage(current, 0, 0, next, next);
          current = canvas;
        }
        const { canvas, ctx } = createCanvas(targetSize, targetSize);
        ctx.drawImage(current, 0, 0, targetSize, targetSize);
        return canvas;
      }

      function roundRectPath(ctx, x, y, w, h, r) {
        const rad = Math.min(r, w / 2, h / 2);
        ctx.beginPath();
        ctx.moveTo(x + rad, y);
        ctx.arcTo(x + w, y, x + w, y + h, rad);
        ctx.arcTo(x + w, y + h, x, y + h, rad);
        ctx.arcTo(x, y + h, x, y, rad);
        ctx.arcTo(x, y, x + w, y, rad);
        ctx.closePath();
      }

      function canvasToBase64Png(canvas) {
        const prefix = "data:image/png;base64,";
        const url = canvas.toDataURL("image/png");
        if (!url.startsWith(prefix)) {
          throw new Error("Unexpected canvas data URL format");
        }
        return url.slice(prefix.length);
      }

      function uint8ToBase64(bytes) {
        const chunkSize = 0x8000;
        let binary = "";
        for (let i = 0; i < bytes.length; i += chunkSize) {
          const slice = bytes.subarray(i, Math.min(i + chunkSize, bytes.length));
          binary += String.fromCharCode.apply(null, slice);
        }
        return btoa(binary);
      }

      function drawJewelIcon(ctx, iconMaster, x, y, size, shadowScale = 1) {
        const iconCanvas = downsampleSquare(iconMaster, Math.max(16, Math.round(size)));
        ctx.save();
        ctx.shadowColor = "rgba(120, 48, 152, 0.24)";
        ctx.shadowBlur = 13 * shadowScale;
        ctx.shadowOffsetX = 0;
        ctx.shadowOffsetY = 4.5 * shadowScale;
        ctx.drawImage(iconCanvas, x, y, size, size);
        ctx.restore();
      }

      function drawDirectionArrow(ctx, cx, cy, dir, halfLen, headSize, lineWidth, color) {
        ctx.save();
        ctx.translate(cx, cy);
        const angle =
          dir === "left" ? Math.PI :
          dir === "up" ? -Math.PI / 2 :
          dir === "down" ? Math.PI / 2 :
          0;
        ctx.rotate(angle);
        ctx.strokeStyle = color;
        ctx.lineWidth = lineWidth;
        ctx.lineCap = "round";
        ctx.lineJoin = "round";
        ctx.beginPath();
        ctx.moveTo(-halfLen, 0);
        ctx.lineTo(halfLen, 0);
        ctx.stroke();
        ctx.beginPath();
        ctx.moveTo(halfLen - headSize, -headSize);
        ctx.lineTo(halfLen, 0);
        ctx.lineTo(halfLen - headSize, headSize);
        ctx.stroke();
        ctx.restore();
      }

      // ======================================================================
      // 1. macOS DMG Background (660x400 pt logical @ 2x = 1320x800 px)
      // ======================================================================
      function renderDmgBackground() {
        const W = DMG.width;
        const H = DMG.height;
        const { canvas, ctx } = createCanvas(W * DMG_SCALE, H * DMG_SCALE);
        ctx.scale(DMG_SCALE, DMG_SCALE);

        // Visible Finder content height below the ~28pt macOS titlebar.
        const contentH = H - 28;

        // Warm-paper studio backdrop (#f7f6f2 -> #ebeae5)
        const bgGrad = ctx.createLinearGradient(0, 0, 0, H);
        bgGrad.addColorStop(0, "#f7f6f2");
        bgGrad.addColorStop(0.55, "#f2f1ed");
        bgGrad.addColorStop(1, "#eae9e4");
        ctx.fillStyle = bgGrad;
        ctx.fillRect(0, 0, W, H);

        // Subtle studio top highlight
        const glow = ctx.createRadialGradient(W / 2, 70, 20, W / 2, 130, 360);
        glow.addColorStop(0, "rgba(255, 255, 255, 0.85)");
        glow.addColorStop(1, "rgba(255, 255, 255, 0)");
        ctx.fillStyle = glow;
        ctx.fillRect(0, 0, W, H);

        // Specular inset studio card (echoing Tile's macOS 12px inset panes)
        const cardX = 28;
        const cardY = 22;
        const cardW = W - 56;
        const cardH = contentH - 44; // y: 22..350 (22pt safe bottom margin)

        ctx.save();
        ctx.shadowColor = "rgba(40, 20, 60, 0.065)";
        ctx.shadowBlur = 14;
        ctx.shadowOffsetX = 0;
        ctx.shadowOffsetY = 4;
        roundRectPath(ctx, cardX, cardY, cardW, cardH, 16);
        ctx.fillStyle = "#ffffff";
        ctx.fill();
        ctx.restore();

        roundRectPath(ctx, cardX + 0.5, cardY + 0.5, cardW - 1, cardH - 1, 15.5);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.095)";
        ctx.lineWidth = 1;
        ctx.stroke();

        // Top restrained brand header (calm monochrome; Finder's real Tile.app
        // icon at appPosition is the single chromatic jewel)
        ctx.save();
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillStyle = "#181d16";
        ctx.font = '600 17px ' + SANS_MAC;
        ctx.fillText("Tile", W / 2, 50);

        ctx.fillStyle = "#6c706a";
        ctx.font = '400 11.5px ' + SANS_MAC;
        ctx.fillText("Keyboard-driven window management", W / 2, 70);
        ctx.restore();

        // Generous drop-well frames centered on appPosition and applicationFolderPosition.
        // Sized to comfortably enclose both the 128pt Finder icon (y-64..y+64)
        // and the 16pt Finder filename label underneath (y+68..y+92) with margin.
        const wellW = 166;
        const wellH = 186;
        const wellTop = Math.min(DMG.appY, DMG.appsY) - 78;

        // Left well (source app cradle — subtle recessed warm paper)
        const leftWellX = DMG.appX - wellW / 2;
        roundRectPath(ctx, leftWellX, wellTop, wellW, wellH, 18);
        ctx.fillStyle = "#f7f6f2";
        ctx.fill();
        roundRectPath(ctx, leftWellX + 0.5, wellTop + 0.5, wellW - 1, wellH - 1, 17.5);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.075)";
        ctx.lineWidth = 1;
        ctx.stroke();

        // Right well (Applications drop target — Tile's dashed ghost snap slot)
        const rightWellX = DMG.appsX - wellW / 2;
        roundRectPath(ctx, rightWellX, wellTop, wellW, wellH, 18);
        ctx.fillStyle = "rgba(24, 29, 22, 0.022)";
        ctx.fill();
        ctx.save();
        ctx.setLineDash([5, 5]);
        roundRectPath(ctx, rightWellX + 0.75, wellTop + 0.75, wellW - 1.5, wellH - 1.5, 17.25);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.24)";
        ctx.lineWidth = 1.25;
        ctx.stroke();
        ctx.restore();

        // Center drag-to-Applications cue aligned on the icon centerline
        const midX = (DMG.appX + DMG.appsX) / 2;
        const midY = (DMG.appY + DMG.appsY) / 2;

        // Subtle recessed track pill behind arrow
        const pillW = 84;
        const pillH = 34;
        roundRectPath(ctx, midX - pillW / 2, midY - pillH / 2, pillW, pillH, 17);
        ctx.fillStyle = "rgba(24, 29, 22, 0.048)";
        ctx.fill();
        roundRectPath(ctx, midX - pillW / 2 + 0.5, midY - pillH / 2 + 0.5, pillW - 1, pillH - 1, 16.5);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.07)";
        ctx.lineWidth = 1;
        ctx.stroke();

        // Precision right arrow centered inside pill
        drawDirectionArrow(ctx, midX, midY, "right", 18, 6.5, 2, "#343932");

        // Quiet bottom instruction inside the studio card
        ctx.save();
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillStyle = "#525750";
        ctx.font = '500 12.5px ' + SANS_MAC;
        ctx.fillText("Drag Tile into Applications to install", W / 2, 318);
        ctx.restore();

        return canvas;
      }

      // ======================================================================
      // 2. Windows NSIS Header Bitmap (150x57 24-bit BI_RGB BMP)
      //
      // Verified against tauri-bundler installer.nsi:
      // Tauri defines MUI_HEADERIMAGE + MUI_HEADERIMAGE_BITMAP without
      // MUI_HEADERIMAGE_RIGHT, so NSIS MUI2 places this 150x57 bitmap on the
      // LEFT of the white (#ffffff) header bar and renders wizard page title
      // text to its RIGHT (x >= 160). Keeping the right edge pure #ffffff
      // ensures a seamless transition with zero box seam on both installer
      // and uninstaller pages.
      // ======================================================================
      function renderNsisHeader(iconMaster) {
        const { canvas, ctx } = createCanvas(HEADER_W, HEADER_H);

        // Pure white base matching NSIS MUI2 header bar, with a very subtle
        // warm-monochrome tint on the left that fades completely into #ffffff
        // well before x=150 so there is no visible edge seam.
        const bgGrad = ctx.createLinearGradient(0, 0, HEADER_W, 0);
        bgGrad.addColorStop(0, "#f5f4f0");
        bgGrad.addColorStop(0.55, "#fbfbfa");
        bgGrad.addColorStop(0.85, "#ffffff");
        bgGrad.addColorStop(1, "#ffffff");
        ctx.fillStyle = bgGrad;
        ctx.fillRect(0, 0, HEADER_W, HEADER_H);

        // Crisp 34x34 Morning Peach Prism mark (supersampled from 1024 master)
        const markSize = 34;
        const markX = 16;
        const markY = Math.round((HEADER_H - markSize) / 2);
        drawJewelIcon(ctx, iconMaster, markX, markY, markSize, 0.36);

        // Crisp Tile wordmark beside mark (neutral for install + uninstall)
        ctx.save();
        ctx.fillStyle = "#1a1a1a";
        ctx.font = '600 18px ' + SANS_WIN;
        ctx.textAlign = "left";
        ctx.textBaseline = "middle";
        ctx.fillText("Tile", markX + markSize + 11, HEADER_H / 2 + 0.5);
        ctx.restore();

        // Delicate fading separator tick near the right transition
        const sepGrad = ctx.createLinearGradient(0, 12, 0, HEADER_H - 12);
        sepGrad.addColorStop(0, "rgba(0, 0, 0, 0)");
        sepGrad.addColorStop(0.5, "rgba(0, 0, 0, 0.09)");
        sepGrad.addColorStop(1, "rgba(0, 0, 0, 0)");
        ctx.fillStyle = sepGrad;
        ctx.fillRect(HEADER_W - 14, 12, 1, HEADER_H - 24);

        return canvas;
      }

      // ======================================================================
      // 3. Windows NSIS Sidebar Bitmap (164x314 24-bit BI_RGB BMP)
      //
      // Displayed on the left of the Welcome and Finish wizard pages next to
      // the pure #ffffff content area. Uses Tile's Windows 11 Fluent 2 light
      // Mica-tinted surface (#eff2f7 -> #f3f3f3 -> #f1f0f5), single Morning
      // Peach Prism jewel mark, and calm monochrome tiling card.
      // ======================================================================
      function renderNsisSidebar(iconMaster) {
        const { canvas, ctx } = createCanvas(SIDEBAR_W, SIDEBAR_H);

        // Windows 11 Fluent 2 Mica-tinted light gradient (DESIGN.md)
        const bgGrad = ctx.createLinearGradient(0, 0, SIDEBAR_W, SIDEBAR_H);
        bgGrad.addColorStop(0, "#eff2f7");
        bgGrad.addColorStop(0.5, "#f3f3f3");
        bgGrad.addColorStop(1, "#f1f0f5");
        ctx.fillStyle = bgGrad;
        ctx.fillRect(0, 0, SIDEBAR_W, SIDEBAR_H);

        // Soft studio top sheen
        const topGlow = ctx.createRadialGradient(SIDEBAR_W / 2, 76, 8, SIDEBAR_W / 2, 76, 98);
        topGlow.addColorStop(0, "rgba(255, 255, 255, 0.85)");
        topGlow.addColorStop(1, "rgba(255, 255, 255, 0)");
        ctx.fillStyle = topGlow;
        ctx.fillRect(0, 0, SIDEBAR_W, 180);

        // Crisp 1px Fluent divider along the right edge meeting white page
        ctx.fillStyle = "#e2e2e6";
        ctx.fillRect(SIDEBAR_W - 1, 0, 1, SIDEBAR_H);

        // Morning Peach Prism jewel mark (64x64, unclipped superellipse)
        const markSize = 64;
        const markX = Math.round((SIDEBAR_W - markSize) / 2);
        const markY = 36;
        drawJewelIcon(ctx, iconMaster, markX, markY, markSize, 0.68);

        // Wordmark + concise subtitle
        ctx.save();
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillStyle = "#1a1a1a";
        ctx.font = '600 20px ' + SANS_WIN;
        ctx.fillText("Tile", SIDEBAR_W / 2, 121);

        ctx.fillStyle = "#5a5a5a";
        ctx.font = '400 11px ' + SANS_WIN;
        ctx.fillText("Window management", SIDEBAR_W / 2, 140);
        ctx.restore();

        // Calm monochrome Fluent 2 miniature tiling stage card (128x88)
        const cardW = 128;
        const cardH = 88;
        const cardX = Math.round((SIDEBAR_W - cardW) / 2);
        const cardY = 166;

        roundRectPath(ctx, cardX, cardY, cardW, cardH, 6);
        ctx.fillStyle = "rgba(255, 255, 255, 0.90)";
        ctx.fill();

        // Fluent card 1px border + subtle bottom bevel
        roundRectPath(ctx, cardX + 0.5, cardY + 0.5, cardW - 1, cardH - 1, 5.5);
        ctx.strokeStyle = "rgba(0, 0, 0, 0.08)";
        ctx.lineWidth = 1;
        ctx.stroke();

        ctx.fillStyle = "rgba(0, 0, 0, 0.06)";
        ctx.fillRect(cardX + 4, cardY + cardH - 1, cardW - 8, 1);

        // Inner recessed desktop frame inside the Fluent card
        const pad = 7;
        const scrX = cardX + pad;
        const scrY = cardY + pad;
        const scrW = cardW - pad * 2;
        const scrH = cardH - pad * 2;

        roundRectPath(ctx, scrX, scrY, scrW, scrH, 4);
        ctx.fillStyle = "#f2f3f5";
        ctx.fill();

        // Three-tile architectural motif (1/2 + 1/4 active + 1/4 ghost)
        const gap = 5;
        const innerX = scrX + gap;
        const innerY = scrY + gap;
        const innerW = scrW - gap * 2;
        const innerH = scrH - gap * 2 - 7; // room for subtle bottom taskbar
        const colW = Math.floor((innerW - gap) / 2);
        const rowH = Math.floor((innerH - gap) / 2);

        // Left 1/2 porcelain window pane
        roundRectPath(ctx, innerX, innerY, colW, innerH, 3.5);
        ctx.fillStyle = "#ffffff";
        ctx.fill();
        roundRectPath(ctx, innerX + 0.5, innerY + 0.5, colW - 1, innerH - 1, 3);
        ctx.strokeStyle = "rgba(0, 0, 0, 0.12)";
        ctx.lineWidth = 1;
        ctx.stroke();

        // Subtle titlebar accent lines inside left pane
        ctx.fillStyle = "rgba(0, 0, 0, 0.07)";
        ctx.fillRect(innerX + 6, innerY + 7, colW - 16, 2);
        ctx.fillStyle = "rgba(0, 0, 0, 0.045)";
        ctx.fillRect(innerX + 6, innerY + 13, colW - 22, 2);

        // Top-right 1/4 active snapped pane (Windows 11 Fluent accent #005fb8)
        const rx = innerX + colW + gap;
        roundRectPath(ctx, rx, innerY, colW, rowH, 3.5);
        ctx.fillStyle = "rgba(0, 95, 184, 0.11)";
        ctx.fill();
        roundRectPath(ctx, rx + 0.5, innerY + 0.5, colW - 1, rowH - 1, 3);
        ctx.strokeStyle = "#005fb8";
        ctx.lineWidth = 1;
        ctx.stroke();

        // Bottom-right 1/4 dashed ghost snap slot
        const by = innerY + rowH + gap;
        ctx.save();
        ctx.setLineDash([3, 3]);
        roundRectPath(ctx, rx + 0.5, by + 0.5, colW - 1, innerH - rowH - gap - 1, 3);
        ctx.strokeStyle = "rgba(0, 0, 0, 0.24)";
        ctx.lineWidth = 1;
        ctx.stroke();
        ctx.restore();

        // Subtle Windows bottom taskbar bar + emerald status LED
        const tbY = scrY + scrH - 6;
        ctx.fillStyle = "rgba(0, 0, 0, 0.055)";
        ctx.fillRect(scrX + 2, tbY, scrW - 4, 4);
        ctx.fillStyle = "#0f9f6e";
        ctx.beginPath();
        ctx.arc(scrX + scrW - 7, tbY + 2, 1.5, 0, Math.PI * 2);
        ctx.fill();

        // Sculpted Fluent 2 mini arrow keycaps (left, up, down, right) below the card
        const arrowDirs = ["left", "up", "down", "right"];
        const capW = 24;
        const capH = 21;
        const capGap = 6;
        const totalCapsW = arrowDirs.length * capW + (arrowDirs.length - 1) * capGap;
        const capsStartX = Math.round((SIDEBAR_W - totalCapsW) / 2);
        const capsY = 269;

        for (let i = 0; i < arrowDirs.length; i++) {
          const cx = capsStartX + i * (capW + capGap);
          roundRectPath(ctx, cx, capsY, capW, capH, 4);
          ctx.fillStyle = "rgba(255, 255, 255, 0.92)";
          ctx.fill();

          roundRectPath(ctx, cx + 0.5, capsY + 0.5, capW - 1, capH - 1, 3.5);
          ctx.strokeStyle = "rgba(0, 0, 0, 0.09)";
          ctx.lineWidth = 1;
          ctx.stroke();

          // Fluent bottom control bevel
          ctx.fillStyle = "rgba(0, 0, 0, 0.16)";
          ctx.fillRect(cx + 2, capsY + capH - 1, capW - 4, 1);

          drawDirectionArrow(
            ctx,
            cx + capW / 2,
            capsY + capH / 2 - 0.25,
            arrowDirs[i],
            4.2,
            2.6,
            1.35,
            "#3a3a3a",
          );
        }

        return canvas;
      }

      // ======================================================================
      // 4. GitHub Repository Social Preview (1280x640 PNG)
      //
      // Generous safe margins (>= 80px horizontal, >= 64px vertical) for
      // GitHub, Slack, Discord, and Open Graph card cropping.
      // Single-jewel discipline: Morning Peach Prism icon carries all brand
      // chromaticity; surfaces remain calm warm-paper monochrome with native
      // functional accents (#007aff active snap pane, #0f9f6e status LED).
      // ======================================================================
      function renderSocialPreview(iconMaster) {
        const { canvas, ctx } = createCanvas(SOCIAL_W, SOCIAL_H);

        // Warm-paper studio canvas matching Tile macOS Light (--shell-bg)
        const bgGrad = ctx.createLinearGradient(0, 0, SOCIAL_W, SOCIAL_H);
        bgGrad.addColorStop(0, "#f3f2ee");
        bgGrad.addColorStop(0.55, "#ebeae5");
        bgGrad.addColorStop(1, "#e5e4df");
        ctx.fillStyle = bgGrad;
        ctx.fillRect(0, 0, SOCIAL_W, SOCIAL_H);

        // Ultra-subtle architectural grid texture
        ctx.save();
        ctx.strokeStyle = "rgba(24, 29, 22, 0.028)";
        ctx.lineWidth = 1;
        for (let x = 64; x < SOCIAL_W; x += 64) {
          ctx.beginPath();
          ctx.moveTo(x + 0.5, 0);
          ctx.lineTo(x + 0.5, SOCIAL_H);
          ctx.stroke();
        }
        for (let y = 64; y < SOCIAL_H; y += 64) {
          ctx.beginPath();
          ctx.moveTo(0, y + 0.5);
          ctx.lineTo(SOCIAL_W, y + 0.5);
          ctx.stroke();
        }
        ctx.restore();

        // Soft studio lighting behind the hero card
        const studioLight = ctx.createRadialGradient(340, 210, 40, 340, 210, 460);
        studioLight.addColorStop(0, "rgba(255, 255, 255, 0.72)");
        studioLight.addColorStop(1, "rgba(255, 255, 255, 0)");
        ctx.fillStyle = studioLight;
        ctx.fillRect(0, 0, SOCIAL_W, SOCIAL_H);

        // Outer specular studio sheet with safe margins (56px H / 48px V)
        const sheetX = 56;
        const sheetY = 48;
        const sheetW = SOCIAL_W - 112; // 1168
        const sheetH = SOCIAL_H - 96; // 544

        ctx.save();
        ctx.shadowColor = "rgba(40, 20, 60, 0.085)";
        ctx.shadowBlur = 32;
        ctx.shadowOffsetX = 0;
        ctx.shadowOffsetY = 10;
        roundRectPath(ctx, sheetX, sheetY, sheetW, sheetH, 24);
        ctx.fillStyle = "#ffffff";
        ctx.fill();
        ctx.restore();

        roundRectPath(ctx, sheetX + 0.5, sheetY + 0.5, sheetW - 1, sheetH - 1, 23.5);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.095)";
        ctx.lineWidth = 1;
        ctx.stroke();

        // ---- Left column: Jewel lockup, tagline, tactile arrow-key motif ----
        const leftX = 112;

        // Morning Peach Prism jewel mark (104x104, unclipped superellipse)
        const markSize = 104;
        const markY = 122;
        drawJewelIcon(ctx, iconMaster, leftX, markY, markSize, 1.05);

        // Tile wordmark
        ctx.save();
        ctx.fillStyle = "#181d16";
        ctx.font = '700 76px ' + SANS_MAC;
        ctx.textAlign = "left";
        ctx.textBaseline = "middle";
        ctx.fillText("Tile", leftX + markSize + 26, markY + markSize / 2 + 2);
        ctx.restore();

        // Concise tagline (high contrast, legible even at 320px thumbnail scale)
        ctx.save();
        ctx.fillStyle = "#3a3f38";
        ctx.font = '500 28px ' + SANS_MAC;
        ctx.textAlign = "left";
        ctx.textBaseline = "top";
        ctx.fillText("Keyboard-driven window", leftX, 272);
        ctx.fillText("management for macOS", leftX, 312);
        ctx.fillText("and Windows.", leftX, 352);
        ctx.restore();

        // Tactile keycap strip echoing Tile's Settings chord row
        const stripY = 442;
        const trackPad = 6;
        const capH = 44;
        const capR = 10;

        // Modifier chip ("Base") + "+" + 4 frosted arrow caps
        const modW = 86;
        const arrowW = 46;
        const arrowGap = 6;
        const arrowsGroupW = 4 * arrowW + 3 * arrowGap; // 202
        const trackW = modW + 34 + arrowsGroupW + trackPad * 2; // 334
        const trackH = capH + trackPad * 2; // 56

        roundRectPath(ctx, leftX, stripY, trackW, trackH, 14);
        ctx.fillStyle = "rgba(24, 29, 22, 0.055)";
        ctx.fill();
        roundRectPath(ctx, leftX + 0.5, stripY + 0.5, trackW - 1, trackH - 1, 13.5);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.075)";
        ctx.lineWidth = 1;
        ctx.stroke();

        // Modifier keycap
        const modX = leftX + trackPad;
        const capY = stripY + trackPad;
        ctx.save();
        ctx.shadowColor = "rgba(24, 29, 22, 0.12)";
        ctx.shadowBlur = 4;
        ctx.shadowOffsetX = 0;
        ctx.shadowOffsetY = 1.5;
        roundRectPath(ctx, modX, capY, modW, capH, capR);
        ctx.fillStyle = "#ffffff";
        ctx.fill();
        ctx.restore();

        roundRectPath(ctx, modX + 0.5, capY + 0.5, modW - 1, capH - 1, capR - 0.5);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.10)";
        ctx.lineWidth = 1;
        ctx.stroke();

        ctx.fillStyle = "#181d16";
        ctx.font = '600 17px ' + SANS_MAC;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText("Base", modX + modW / 2, capY + capH / 2 + 0.5);

        // Plus sign
        ctx.fillStyle = "#6c706a";
        ctx.font = '500 18px ' + SANS_MAC;
        ctx.fillText("+", modX + modW + 17, capY + capH / 2 + 0.5);

        // Four frosted arrow keycaps (uniform geometric vector arrows)
        const arrowDirs = ["left", "up", "down", "right"];
        const arrowStartX = modX + modW + 34;
        for (let i = 0; i < arrowDirs.length; i++) {
          const ax = arrowStartX + i * (arrowW + arrowGap);
          const capGrad = ctx.createLinearGradient(0, capY, 0, capY + capH);
          capGrad.addColorStop(0, "rgba(255, 255, 255, 0.98)");
          capGrad.addColorStop(1, "rgba(246, 246, 243, 0.88)");

          ctx.save();
          ctx.shadowColor = "rgba(24, 29, 22, 0.09)";
          ctx.shadowBlur = 3;
          ctx.shadowOffsetX = 0;
          ctx.shadowOffsetY = 1;
          roundRectPath(ctx, ax, capY, arrowW, capH, capR);
          ctx.fillStyle = capGrad;
          ctx.fill();
          ctx.restore();

          roundRectPath(ctx, ax + 0.5, capY + 0.5, arrowW - 1, capH - 1, capR - 0.5);
          ctx.strokeStyle = "rgba(24, 29, 22, 0.11)";
          ctx.lineWidth = 1;
          ctx.stroke();

          drawDirectionArrow(
            ctx,
            ax + arrowW / 2,
            capY + capH / 2,
            arrowDirs[i],
            7,
            4.2,
            1.85,
            "#181d16",
          );
        }

        // Subtle platform & Rust metadata beneath keycaps
        ctx.save();
        ctx.fillStyle = "#6c706a";
        ctx.font = '500 15px ' + MONO;
        ctx.textAlign = "left";
        ctx.textBaseline = "top";
        ctx.fillText("Native Rust \u00b7 Zero friction", leftX + 2, 518);
        ctx.restore();

        // ---- Right column: Calm monochrome architectural tiling showcase ----
        const stageX = 636;
        const stageY = 104;
        const stageW = 532;
        const stageH = 432;

        // Recessed desktop bezel
        roundRectPath(ctx, stageX, stageY, stageW, stageH, 18);
        ctx.fillStyle = "#f1f0ec";
        ctx.fill();
        roundRectPath(ctx, stageX + 0.5, stageY + 0.5, stageW - 1, stageH - 1, 17.5);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.095)";
        ctx.lineWidth = 1;
        ctx.stroke();

        // Minimal desktop menu bar strip inside the stage
        const barH = 34;
        ctx.save();
        roundRectPath(ctx, stageX + 1, stageY + 1, stageW - 2, stageH - 2, 17);
        ctx.clip();
        ctx.fillStyle = "rgba(255, 255, 255, 0.78)";
        ctx.fillRect(stageX, stageY, stageW, barH);
        ctx.fillStyle = "rgba(24, 29, 22, 0.075)";
        ctx.fillRect(stageX, stageY + barH, stageW, 1);

        // Subtle neutral desktop menu dots on the left
        for (let i = 0; i < 3; i++) {
          ctx.fillStyle = "rgba(24, 29, 22, 0.16)";
          ctx.beginPath();
          ctx.arc(stageX + 22 + i * 14, stageY + barH / 2, 4, 0, Math.PI * 2);
          ctx.fill();
        }

        // Right-side Tile menu-bar status indicator (6px emerald LED + mono text)
        const ledX = stageX + stageW - 92;
        const ledY = stageY + barH / 2;
        ctx.fillStyle = "rgba(15, 159, 110, 0.18)";
        ctx.beginPath();
        ctx.arc(ledX, ledY, 7, 0, Math.PI * 2);
        ctx.fill();
        ctx.fillStyle = "#0f9f6e";
        ctx.beginPath();
        ctx.arc(ledX, ledY, 3.5, 0, Math.PI * 2);
        ctx.fill();

        ctx.fillStyle = "#525750";
        ctx.font = '500 12.5px ' + MONO;
        ctx.textAlign = "left";
        ctx.textBaseline = "middle";
        ctx.fillText("8 active", ledX + 12, ledY + 0.5);
        ctx.restore();

        // Inner desktop workspace area below menu bar
        const workPad = 20;
        const wx = stageX + workPad;
        const wy = stageY + barH + workPad;
        const ww = stageW - workPad * 2; // 492
        const wh = stageH - barH - workPad * 2 - 48; // 310 (room for size-cycle bar)
        const tileGap = 16;
        const colW = Math.floor((ww - tileGap) / 2); // 238
        const rowH = Math.floor((wh - tileGap) / 2); // 147

        // Tile 1: Left 1/2 elevated porcelain window
        ctx.save();
        ctx.shadowColor = "rgba(24, 29, 22, 0.08)";
        ctx.shadowBlur = 14;
        ctx.shadowOffsetX = 0;
        ctx.shadowOffsetY = 4;
        roundRectPath(ctx, wx, wy, colW, wh, 14);
        ctx.fillStyle = "#ffffff";
        ctx.fill();
        ctx.restore();

        roundRectPath(ctx, wx + 0.5, wy + 0.5, colW - 1, wh - 1, 13.5);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.11)";
        ctx.lineWidth = 1;
        ctx.stroke();

        // Left pane subtle window header + architectural wireframe lines
        ctx.fillStyle = "rgba(24, 29, 22, 0.055)";
        ctx.fillRect(wx + 1, wy + 34, colW - 2, 1);
        for (let i = 0; i < 3; i++) {
          ctx.fillStyle = "rgba(24, 29, 22, 0.14)";
          ctx.beginPath();
          ctx.arc(wx + 18 + i * 11, wy + 17, 3.2, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.fillStyle = "#6c706a";
        ctx.font = '600 13px ' + MONO;
        ctx.textAlign = "right";
        ctx.textBaseline = "middle";
        ctx.fillText("1/2", wx + colW - 14, wy + 17.5);

        // Minimalist calm monochrome content lines inside Left 1/2 window
        const lineY0 = wy + 58;
        const widths = [0.68, 0.84, 0.54, 0.78, 0.62, 0.44];
        for (let i = 0; i < widths.length; i++) {
          const ly = lineY0 + i * 24;
          const lw = Math.round((colW - 44) * widths[i]);
          roundRectPath(ctx, wx + 22, ly, lw, 8, 4);
          ctx.fillStyle = i === 0 ? "rgba(24, 29, 22, 0.12)" : "rgba(24, 29, 22, 0.065)";
          ctx.fill();
        }

        // Tile 2: Top-right 1/4 active snapped window (native #007aff accent)
        const rx = wx + colW + tileGap;
        ctx.save();
        ctx.shadowColor = "rgba(0, 122, 255, 0.14)";
        ctx.shadowBlur = 16;
        ctx.shadowOffsetX = 0;
        ctx.shadowOffsetY = 5;
        roundRectPath(ctx, rx, wy, colW, rowH, 14);
        ctx.fillStyle = "#e8f3ff";
        ctx.fill();
        ctx.restore();

        roundRectPath(ctx, rx + 1, wy + 1, colW - 2, rowH - 2, 13);
        ctx.strokeStyle = "#007aff";
        ctx.lineWidth = 2;
        ctx.stroke();

        // Active pane header bar
        ctx.save();
        roundRectPath(ctx, rx + 2, wy + 2, colW - 4, rowH - 4, 12);
        ctx.clip();
        ctx.fillStyle = "rgba(0, 122, 255, 0.10)";
        ctx.fillRect(rx, wy, colW, 34);
        ctx.restore();

        for (let i = 0; i < 3; i++) {
          ctx.fillStyle = "rgba(0, 122, 255, 0.35)";
          ctx.beginPath();
          ctx.arc(rx + 18 + i * 11, wy + 17, 3.2, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.fillStyle = "#0059b8";
        ctx.font = '600 13px ' + MONO;
        ctx.textAlign = "right";
        ctx.textBaseline = "middle";
        ctx.fillText("1/4", rx + colW - 14, wy + 17.5);

        // Active pane subtle inner lines
        roundRectPath(ctx, rx + 22, wy + 56, colW - 64, 8, 4);
        ctx.fillStyle = "rgba(0, 98, 204, 0.22)";
        ctx.fill();
        roundRectPath(ctx, rx + 22, wy + 76, colW - 96, 8, 4);
        ctx.fillStyle = "rgba(0, 98, 204, 0.13)";
        ctx.fill();

        // Tile 3: Bottom-right 1/4 dashed ghost snap target
        const by = wy + rowH + tileGap;
        const bh = wh - rowH - tileGap;
        roundRectPath(ctx, rx, by, colW, bh, 14);
        ctx.fillStyle = "rgba(24, 29, 22, 0.025)";
        ctx.fill();

        ctx.save();
        ctx.setLineDash([7, 6]);
        roundRectPath(ctx, rx + 1, by + 1, colW - 2, bh - 2, 13);
        ctx.strokeStyle = "rgba(24, 29, 22, 0.28)";
        ctx.lineWidth = 1.75;
        ctx.stroke();
        ctx.restore();

        // Centered subtle target reticle / label inside ghost slot
        ctx.fillStyle = "#6c706a";
        ctx.font = '500 14px ' + MONO;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText("1/4", rx + colW / 2, by + bh / 2);

        // Bottom size-cycle pill footer inside stage
        const footY = stageY + stageH - 44;
        ctx.fillStyle = "#6c706a";
        ctx.font = '500 13px ' + SANS_MAC;
        ctx.textAlign = "left";
        ctx.textBaseline = "middle";
        ctx.fillText("Repeat to cycle", wx + 2, footY + 12);

        const fractions = ["\u00bd", "\u2154", "\u2153"];
        const pillW = 36;
        const pillH = 26;
        const pillGap = 6;
        const pillsW = fractions.length * pillW + (fractions.length - 1) * pillGap + 8;
        const pillsX = wx + ww - pillsW;

        roundRectPath(ctx, pillsX, footY - 1, pillsW, pillH + 6, 9);
        ctx.fillStyle = "rgba(24, 29, 22, 0.06)";
        ctx.fill();

        for (let i = 0; i < fractions.length; i++) {
          const px = pillsX + 4 + i * (pillW + pillGap);
          const py = footY + 2;
          if (i === 0) {
            ctx.save();
            ctx.shadowColor = "rgba(24, 29, 22, 0.12)";
            ctx.shadowBlur = 3;
            ctx.shadowOffsetY = 1;
            roundRectPath(ctx, px, py, pillW, pillH, 6.5);
            ctx.fillStyle = "#ffffff";
            ctx.fill();
            ctx.restore();
          }
          ctx.fillStyle = i === 0 ? "#181d16" : "#6c706a";
          ctx.font = (i === 0 ? "600" : "500") + ' 15px ' + SANS_MAC;
          ctx.textAlign = "center";
          ctx.textBaseline = "middle";
          ctx.fillText(fractions[i], px + pillW / 2, py + pillH / 2 + 0.5);
        }

        return canvas;
      }

      // ======================================================================
      // Optional visual-inspection composite previews (never committed to repo)
      // ======================================================================
      function renderDmgSimulatedPreview(dmgCanvas, iconMaster) {
        const W = DMG.width;
        const H = DMG.height;
        const titleH = 28;
        const scale = 2;
        const { canvas, ctx } = createCanvas(W * scale, H * scale);
        ctx.scale(scale, scale);

        // Simulated Finder content area anchored below 28pt titlebar
        ctx.drawImage(dmgCanvas, 0, titleH, W, H);

        // Simulated macOS Finder titlebar
        const tbGrad = ctx.createLinearGradient(0, 0, 0, titleH);
        tbGrad.addColorStop(0, "#f5f5f5");
        tbGrad.addColorStop(1, "#e6e6e6");
        ctx.fillStyle = tbGrad;
        ctx.fillRect(0, 0, W, titleH);
        ctx.fillStyle = "rgba(0, 0, 0, 0.12)";
        ctx.fillRect(0, titleH - 1, W, 1);

        const lights = ["#ff5f57", "#febc2e", "#28c840"];
        for (let i = 0; i < 3; i++) {
          ctx.fillStyle = lights[i];
          ctx.beginPath();
          ctx.arc(18 + i * 20, titleH / 2, 6, 0, Math.PI * 2);
          ctx.fill();
        }
        ctx.fillStyle = "#333333";
        ctx.font = '600 13px ' + SANS_MAC;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText("Tile", W / 2, titleH / 2 + 0.5);

        // Simulated Tile.app icon (128pt HIG box with 824/1024 squircle) at appPosition
        const appCx = DMG.appX;
        const appCy = titleH + DMG.appY;
        const higSize = Math.round(128 * (824 / 1024));
        drawJewelIcon(ctx, iconMaster, appCx - higSize / 2, appCy - higSize / 2, higSize, 0.85);

        ctx.fillStyle = "#181d16";
        ctx.font = '500 16px ' + SANS_MAC;
        ctx.textAlign = "center";
        ctx.textBaseline = "top";
        ctx.fillText("Tile", appCx, appCy + 68);

        // Simulated macOS Applications folder icon (128pt box) at applicationFolderPosition
        const appsCx = DMG.appsX;
        const appsCy = titleH + DMG.appsY;
        const fw = 104;
        const fh = 84;
        const fx = appsCx - fw / 2;
        const fy = appsCy - fh / 2 + 4;

        ctx.save();
        ctx.shadowColor = "rgba(0, 0, 0, 0.16)";
        ctx.shadowBlur = 12;
        ctx.shadowOffsetY = 4;
        roundRectPath(ctx, fx, fy - 10, 42, 22, 6);
        ctx.fillStyle = "#5cb6f9";
        ctx.fill();
        const folderGrad = ctx.createLinearGradient(0, fy, 0, fy + fh);
        folderGrad.addColorStop(0, "#7ac7fc");
        folderGrad.addColorStop(1, "#3b99ec");
        roundRectPath(ctx, fx, fy, fw, fh, 10);
        ctx.fillStyle = folderGrad;
        ctx.fill();
        ctx.restore();

        // Subtle 'A' emblem on simulated Applications folder
        ctx.fillStyle = "rgba(255, 255, 255, 0.72)";
        ctx.font = '600 32px ' + SANS_MAC;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText("A", appsCx, fy + fh / 2 + 2);

        ctx.fillStyle = "#181d16";
        ctx.font = '500 16px ' + SANS_MAC;
        ctx.textAlign = "center";
        ctx.textBaseline = "top";
        ctx.fillText("Applications", appsCx, appsCy + 68);

        return canvas;
      }

      function renderSocialThumb(socialCanvas) {
        const { canvas, ctx } = createCanvas(400, 200);
        ctx.drawImage(socialCanvas, 0, 0, 400, 200);
        return canvas;
      }

      async function run() {
        const alloFace = new FontFace(
          "Allo",
          'url("/allo.woff2") format("woff2")',
          { weight: "100 900", style: "normal" },
        );
        document.fonts.add(await alloFace.load());
        await document.fonts.ready;

        const iconImg = await loadImage("/icon.svg");
        const iconMaster = createCanvas(1024, 1024);
        iconMaster.ctx.drawImage(iconImg, 0, 0, 1024, 1024);

        const dmgCanvas = renderDmgBackground();
        const headerCanvas = renderNsisHeader(iconMaster.canvas);
        const sidebarCanvas = renderNsisSidebar(iconMaster.canvas);
        const socialCanvas = renderSocialPreview(iconMaster.canvas);

        const headerRgba = headerCanvas
          .getContext("2d")
          .getImageData(0, 0, HEADER_W, HEADER_H).data;
        const sidebarRgba = sidebarCanvas
          .getContext("2d")
          .getImageData(0, 0, SIDEBAR_W, SIDEBAR_H).data;

        const payload = {
          dmgPng: canvasToBase64Png(dmgCanvas),
          headerRgba: uint8ToBase64(headerRgba),
          sidebarRgba: uint8ToBase64(sidebarRgba),
          socialPng: canvasToBase64Png(socialCanvas),
        };

        if (INCLUDE_PREVIEWS) {
          payload.previews = {
            dmgSimulatedPng: canvasToBase64Png(
              renderDmgSimulatedPreview(dmgCanvas, iconMaster.canvas),
            ),
            socialThumbPng: canvasToBase64Png(renderSocialThumb(socialCanvas)),
          };
        }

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

function buildBmpPreviewHtml(decodedHeader, decodedSidebar) {
  return `<!doctype html>
<html>
  <head>
    <meta charset="utf-8" />
    <title>Tile BMP Preview Verifier</title>
  </head>
  <body>
    <script>
      const HEADER = {
        w: ${decodedHeader.width},
        h: ${decodedHeader.height},
        b64: ${JSON.stringify(decodedHeader.rgba.toString("base64"))},
      };
      const SIDEBAR = {
        w: ${decodedSidebar.width},
        h: ${decodedSidebar.height},
        b64: ${JSON.stringify(decodedSidebar.rgba.toString("base64"))},
      };
      const SANS_WIN = '"Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif';

      function b64ToImageData(b64, w, h) {
        const bin = atob(b64);
        const arr = new Uint8ClampedArray(bin.length);
        for (let i = 0; i < bin.length; i++) arr[i] = bin.charCodeAt(i);
        return new ImageData(arr, w, h);
      }

      function imageDataToCanvas(imgData) {
        const c = document.createElement("canvas");
        c.width = imgData.width;
        c.height = imgData.height;
        c.getContext("2d").putImageData(imgData, 0, 0);
        return c;
      }

      function canvasToB64Png(c) {
        return c.toDataURL("image/png").slice("data:image/png;base64,".length);
      }

      async function run() {
        const headerBmpCanvas = imageDataToCanvas(b64ToImageData(HEADER.b64, HEADER.w, HEADER.h));
        const sidebarBmpCanvas = imageDataToCanvas(b64ToImageData(SIDEBAR.b64, SIDEBAR.w, SIDEBAR.h));

        // Simulate NSIS MUI2 wizard header (497x57 white bar, 150x57 BMP on left)
        const hSim = document.createElement("canvas");
        hSim.width = 497 * 2;
        hSim.height = (57 + 28) * 2;
        const hCtx = hSim.getContext("2d");
        hCtx.scale(2, 2);
        hCtx.fillStyle = "#f0f0f0";
        hCtx.fillRect(0, 0, 497, 85);
        hCtx.fillStyle = "#ffffff";
        hCtx.fillRect(0, 0, 497, 57);
        hCtx.imageSmoothingEnabled = false;
        hCtx.drawImage(headerBmpCanvas, 0, 0);
        hCtx.fillStyle = "#d0d0d0";
        hCtx.fillRect(0, 57, 497, 1);
        hCtx.fillStyle = "#1a1a1a";
        hCtx.font = '600 12px ' + SANS_WIN;
        hCtx.fillText("Choose Install Location", 162, 22);
        hCtx.fillStyle = "#5a5a5a";
        hCtx.font = '400 11px ' + SANS_WIN;
        hCtx.fillText("Choose the folder in which to install Tile.", 172, 39);

        // Simulate NSIS MUI2 Welcome page (497x314, 164x314 BMP on left)
        const sSim = document.createElement("canvas");
        sSim.width = 497 * 2;
        sSim.height = 314 * 2;
        const sCtx = sSim.getContext("2d");
        sCtx.scale(2, 2);
        sCtx.fillStyle = "#ffffff";
        sCtx.fillRect(0, 0, 497, 314);
        sCtx.imageSmoothingEnabled = false;
        sCtx.drawImage(sidebarBmpCanvas, 0, 0);
        sCtx.fillStyle = "#1a1a1a";
        sCtx.font = '600 17px ' + SANS_WIN;
        sCtx.fillText("Welcome to Tile Setup", 184, 38);
        sCtx.fillStyle = "#3a3a3a";
        sCtx.font = '400 12px ' + SANS_WIN;
        sCtx.fillText("Setup will guide you through the installation", 184, 72);
        sCtx.fillText("of Tile on your computer.", 184, 90);
        sCtx.fillText("Click Next to continue.", 184, 128);

        await fetch("/result", {
          method: "POST",
          headers: { "Content-Type": "application/json" },
          body: JSON.stringify({
            headerDecodedPng: canvasToB64Png(headerBmpCanvas),
            sidebarDecodedPng: canvasToB64Png(sidebarBmpCanvas),
            headerSimulatedPng: canvasToB64Png(hSim),
            sidebarSimulatedPng: canvasToB64Png(sSim),
          }),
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

async function runHeadlessPage(browserPath, html, extraRoutes = {}) {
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
    if (req.method === "GET" && extraRoutes[req.url]) {
      const route = extraRoutes[req.url];
      res.writeHead(200, { "Content-Type": route.contentType });
      res.end(route.body);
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
  const profileDir = fs.mkdtempSync(path.join(os.tmpdir(), "tile-installer-gen-"));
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
      new Error(
        `Timed out waiting for headless browser to render installer assets.\n${stderr}`,
      ),
    );
  }, 30_000);

  child.once("error", (err) => rejectResult(err));
  child.once("exit", (code) => {
    rejectResult(
      new Error(
        `Headless browser exited prematurely with code ${code}.\n${stderr}`,
      ),
    );
  });

  const onSignal = (signal) => {
    rejectResult(new Error(`Interrupted by ${signal} while rendering assets.`));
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

function parseArgs(argv) {
  const checkMode = argv.includes("--check");
  let previewDir = null;
  const idx = argv.indexOf("--preview-dir");
  if (idx !== -1) {
    previewDir = argv[idx + 1];
    if (!previewDir) {
      throw new Error("--preview-dir requires a directory path argument");
    }
  }
  return { checkMode, previewDir };
}

async function main() {
  const { checkMode, previewDir } = parseArgs(process.argv.slice(2));
  const iconSvg = fs.readFileSync(ICON_SVG_PATH, "utf8");
  const alloFont = fs.readFileSync(ALLO_FONT_PATH);
  const dmgLayout = loadDmgLayout();
  const browserPath = findBrowser();

  const rendered = await runHeadlessPage(
    browserPath,
    buildRendererHtml(dmgLayout, Boolean(previewDir)),
    {
      "/icon.svg": {
        contentType: "image/svg+xml; charset=utf-8",
        body: iconSvg,
      },
      "/allo.woff2": {
        contentType: "font/woff2",
        body: alloFont,
      },
    },
  );

  const rawDmgPng = Buffer.from(rendered.dmgPng, "base64");
  const dmgPng = setPngPhysChunk(rawDmgPng, DMG_DPI_144_PPM, DMG_DPI_144_PPM);

  const headerRgba = Buffer.from(rendered.headerRgba, "base64");
  const headerBmp = encodeBmp24(NSIS_HEADER_WIDTH, NSIS_HEADER_HEIGHT, headerRgba);

  const sidebarRgba = Buffer.from(rendered.sidebarRgba, "base64");
  const sidebarBmp = encodeBmp24(
    NSIS_SIDEBAR_WIDTH,
    NSIS_SIDEBAR_HEIGHT,
    sidebarRgba,
  );

  // Self-verify round-trip BMP decoding before writing.
  const decodedHeader = decodeBmp24(headerBmp);
  const decodedSidebar = decodeBmp24(sidebarBmp);

  const socialPng = Buffer.from(rendered.socialPng, "base64");

  const outputs = [
    [DMG_BACKGROUND_PATH, dmgPng],
    [NSIS_HEADER_PATH, headerBmp],
    [NSIS_SIDEBAR_PATH, sidebarBmp],
    [SOCIAL_PREVIEW_PATH, socialPng],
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
      console.error(
        "Installer/distribution assets are out of date:\n" +
          mismatches.join("\n"),
      );
      process.exit(1);
    }
    console.log(
      "All generated installer and distribution assets match canonical sources.",
    );
    return;
  }

  for (const [targetPath, buffer] of outputs) {
    fs.mkdirSync(path.dirname(targetPath), { recursive: true });
    fs.writeFileSync(targetPath, buffer);
    console.log(
      `wrote ${path.relative(REPO_ROOT, targetPath)} (${buffer.length} bytes)`,
    );
  }

  if (previewDir) {
    fs.mkdirSync(previewDir, { recursive: true });
    const bmpPreviews = await runHeadlessPage(
      browserPath,
      buildBmpPreviewHtml(decodedHeader, decodedSidebar),
    );
    const previewFiles = [
      ["dmg-simulated.png", Buffer.from(rendered.previews.dmgSimulatedPng, "base64")],
      ["social-preview-thumb.png", Buffer.from(rendered.previews.socialThumbPng, "base64")],
      ["header-decoded.png", Buffer.from(bmpPreviews.headerDecodedPng, "base64")],
      ["sidebar-decoded.png", Buffer.from(bmpPreviews.sidebarDecodedPng, "base64")],
      ["nsis-header-simulated.png", Buffer.from(bmpPreviews.headerSimulatedPng, "base64")],
      ["nsis-sidebar-simulated.png", Buffer.from(bmpPreviews.sidebarSimulatedPng, "base64")],
    ];
    for (const [name, buf] of previewFiles) {
      const p = path.join(previewDir, name);
      fs.writeFileSync(p, buf);
      console.log(`wrote preview ${p} (${buf.length} bytes)`);
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
