// The About window: version, source link, diagnostics actions, and a hand-off
// to the update window.

import { getVersion } from "@tauri-apps/api/app";
import { openUrl } from "@tauri-apps/plugin-opener";
import { getDebugInfo, openLogFolder, openUpdateWindow } from "./api";
import { dom, showOnly } from "./dom";

/** User-facing copy for the About window. */
const STRINGS = {
  openUpdatesFailed: (err: unknown) =>
    `Could not open the update window: ${String(err)}`,
  copiedDebugInfo: "Copied",
  copyDebugInfoFailed: (err: unknown) =>
    `Could not copy debug info: ${String(err)}`,
  openLogsFailed: (err: unknown) =>
    `Could not open the log folder: ${String(err)}`,
  versionUnavailable: "Unavailable",
};

const GITHUB_URL = "https://github.com/filipmares/tile";
const COPIED_STATUS_MS = 2_500;

let booted = false;
let statusTimer: number | null = null;
let statusGeneration = 0;

function clearStatusTimer(): void {
  if (statusTimer !== null) {
    window.clearTimeout(statusTimer);
    statusTimer = null;
  }
}

function beginStatusOperation(): number {
  statusGeneration += 1;
  clearStatusTimer();
  dom.aboutUpdateStatus.textContent = "";
  return statusGeneration;
}

function setStatusIfCurrent(
  generation: number,
  text: string,
  autoClearMs?: number,
): void {
  if (generation !== statusGeneration) return;
  clearStatusTimer();
  dom.aboutUpdateStatus.textContent = text;
  if (autoClearMs !== undefined) {
    statusTimer = window.setTimeout(() => {
      statusTimer = null;
      if (generation === statusGeneration) {
        dom.aboutUpdateStatus.textContent = "";
      }
    }, autoClearMs);
  }
}

/**
 * Copies asynchronously fetched text while preserving WebKit's synchronous
 * user-gesture requirement via a promise-backed `ClipboardItem`, falling back
 * to `navigator.clipboard.writeText` when unavailable or unsupported.
 */
async function copyFromPromise(fetchText: () => Promise<string>): Promise<void> {
  const textPromise = fetchText();
  if (
    typeof ClipboardItem !== "undefined" &&
    typeof navigator.clipboard?.write === "function"
  ) {
    try {
      const item = new ClipboardItem({
        "text/plain": textPromise.then(
          (text) => new Blob([text], { type: "text/plain" }),
        ),
      });
      await navigator.clipboard.write([item]);
      return;
    } catch {
      // Fall through to `writeText` (and propagate any `fetchText` rejection).
    }
  }
  await navigator.clipboard.writeText(await textPromise);
}

/** Boots the About window. Runs once. */
export async function bootAbout(): Promise<void> {
  if (booted) return;
  booted = true;
  showOnly(dom.about, "app--about");
  // Wire the actions before awaiting anything, so a slow or failing
  // version lookup can never leave a button dead.
  dom.github.addEventListener("click", () => {
    void openUrl(GITHUB_URL).catch((err) =>
      console.error("could not open the source repository", err),
    );
  });
  // About never updates anything itself: it hands over to the window that
  // owns the whole flow, and asks it to start a check on arrival.
  dom.aboutCheckUpdate.addEventListener("click", async () => {
    dom.aboutCheckUpdate.disabled = true;
    const op = beginStatusOperation();
    try {
      await openUpdateWindow(true);
    } catch (err) {
      setStatusIfCurrent(op, STRINGS.openUpdatesFailed(err));
    } finally {
      dom.aboutCheckUpdate.disabled = false;
    }
  });
  dom.aboutCopyDebug.addEventListener("click", async () => {
    dom.aboutCopyDebug.disabled = true;
    const op = beginStatusOperation();
    try {
      await copyFromPromise(getDebugInfo);
      setStatusIfCurrent(op, STRINGS.copiedDebugInfo, COPIED_STATUS_MS);
    } catch (err) {
      setStatusIfCurrent(op, STRINGS.copyDebugInfoFailed(err));
    } finally {
      dom.aboutCopyDebug.disabled = false;
    }
  });
  dom.aboutOpenLogs.addEventListener("click", async () => {
    dom.aboutOpenLogs.disabled = true;
    const op = beginStatusOperation();
    try {
      await openLogFolder();
    } catch (err) {
      setStatusIfCurrent(op, STRINGS.openLogsFailed(err));
    } finally {
      dom.aboutOpenLogs.disabled = false;
    }
  });
  try {
    dom.aboutVersion.textContent = await getVersion();
  } catch (err) {
    console.error("could not read app version", err);
    dom.aboutVersion.textContent = STRINGS.versionUnavailable;
  } finally {
    dom.aboutVersion.removeAttribute("aria-busy");
  }
}
