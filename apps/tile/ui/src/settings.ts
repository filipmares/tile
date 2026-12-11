// The settings screen: behaviour, motion and startup controls, restore
// defaults and its undo, the permission panel, and the notice shown when saved
// settings were unreadable. Every change goes through the write queue in
// `writes.ts`.

import { getVersion } from "@tauri-apps/api/app";
import { listen } from "@tauri-apps/api/event";
import {
  dismissConfigRecovery,
  getBuildInfo,
  getConfig,
  getAccessibilityHelp,
  getConfigRecovery,
  getPermissionStatus,
  openAccessibilitySettings,
  openWelcome,
  requestAccessibility,
  resetToDefaults,
  revealAppBundle,
  revealConfigBackup,
  setAnimation,
  setAnimationDuration,
  setCycling,
  setGaps,
  setLaunchOnLogin,
  undoResetToDefaults,
} from "./api";
import { confirmDialog } from "./confirm";
import { dom } from "./dom";
import { resetErrorMessage, settingsErrorMessage } from "./errors";
import { isMac, loginItemLabel } from "./hotkey";
import {
  listenForHotkeyStatus,
  refreshHotkeyStatus,
  renderBindings,
} from "./shortcuts";
import { config, setConfig } from "./state";
import {
  ACTIONS,
  BuildInfo,
  Config,
  ConfigRecovery,
  CYCLE_SIZES,
  CycleSize,
  Gaps,
  SubsequentExecutionMode,
} from "./types";
import {
  configureWrites,
  followChangesElsewhere,
  saveSetting,
  setFieldError as setSettingsError,
} from "./writes";

export { saveSetting };

/** User-facing copy for the settings screen. */
const STRINGS = {
  resetTitle: "Restore defaults?",
  resetMessage: (mac: boolean) =>
    `Every shortcut, the window gaps, animation, repeat-press behaviour, and ${mac ? "launch at login" : "start with Windows"} go back to their defaults. You can undo this for a few seconds afterwards.`,
  resetConfirm: "Restore defaults",
  defaultsRestored: "Defaults restored.",
  undoOffered: "Defaults restored. Undo is available for a few seconds.",
  undoExpired:
    "Settings changed after the reset, so it can no longer be undone.",
  undone: "Previous settings restored.",
  configDir: (dir: string) => `Settings are stored in ${dir}`,
  recoveryHeadingRecovered: "Settings recovered",
  recoveryHeadingNewer: "Newer settings file",
  recoveryCorrupt:
    "Tile could not read your settings, so it started from defaults.",
  recoveryPartialReset:
    "The following settings couldn't be read and were reset to their defaults (unreadable shortcuts were cleared).",
  recoveryPartialResetFallback:
    "Some settings couldn't be read: they were reset to their defaults, and any unreadable shortcuts were cleared.",
  recoveryNewerUntouched: (version: number | null) =>
    `Your settings were saved by a newer version of Tile${version !== null ? ` (v${version})` : ""}. What this version understands was loaded, and your file on disk has been left untouched until you change a setting here.`,
  recoveryNewerUntouchedWithResets: (version: number | null) =>
    `Your settings were saved by a newer version of Tile${version !== null ? ` (v${version})` : ""}. The following settings couldn't be read and fell back to defaults (unreadable shortcuts were cleared). Your file on disk has been left untouched until you change a setting here.`,
  recoveryNewerBackedUp: (version: number | null) =>
    `Your settings were saved by a newer version of Tile${version !== null ? ` (v${version})` : ""}. What this version understands was kept, and a backup of the ${version !== null ? `v${version} ` : "newer "}file was saved before applying your changes.`,
  recoveryNewerBackedUpWithResets: (version: number | null) =>
    `Your settings were saved by a newer version of Tile${version !== null ? ` (v${version})` : ""}. The following settings couldn't be read and fell back to defaults (unreadable shortcuts were cleared). A backup of the ${version !== null ? `v${version} ` : "newer "}file was saved before applying your changes.`,
  recoveredWithBackup: "A copy of the old file was kept.",
  recoveredWithoutBackup:
    "The old file could not be copied, so changes made now will not be saved until Tile restarts — that keeps the old file from being overwritten.",
  recoveryShowBackup: "Show backup",
  recoveryShowFile: "Show settings file",
  recoveryOpenFolder: "Open folder",
  openFolderFailed: (err: unknown) =>
    `Could not open the folder: ${String(err)}`,
  loadFailed: (err: unknown) => `Could not load settings: ${String(err)}`,
  grantPrompt: "Grant permission…",
  grantOpenSettings: "Open Accessibility settings…",
  accessibilityOpened:
    "Continue in the settings app that opened, using the steps above.",
  accessibilityFailed: (err: unknown) => String(err),
  revealFailed: (err: unknown) => `Could not show Tile in Finder: ${String(err)}`,
};

/** Emitted by the Rust side whenever the shared permission state changes. */
const PERMISSION_CHANGED_EVENT = "permission-changed";

/**
 * Whether Undo is on offer after a restore-defaults. The backend keeps the
 * snapshot and drops it on any other change from any window, so this only
 * decides whether to show the button.
 */
let undoAvailable = false;
let undoTimer: number | null = null;
const UNDO_WINDOW_MS = 10_000;

let permissionTimer: number | null = null;

function setResetStatus(text: string): void {
  dom.resetStatus.textContent = text;
}

/** Ends the chance to undo a reset, keeping focus off the vanishing button. */
function clearUndo(): void {
  if (undoTimer !== null) {
    window.clearTimeout(undoTimer);
    undoTimer = null;
  }
  if (!undoAvailable) return;
  undoAvailable = false;
  if (document.activeElement === dom.undoReset) dom.reset.focus();
  dom.undoReset.hidden = true;
  setResetStatus(STRINGS.defaultsRestored);
}

/**
 * Re-renders everything a whole-config change can touch. The behaviour
 * controls are skipped while a newer write is queued, since they already show
 * that newer choice; the shortcut list has no such pending edits.
 *
 * The write has already been saved by the time this runs, so a failed status
 * read must not surface as a failed save: the list still renders from the
 * saved config, with the last hotkey status it knew.
 */
export async function renderWholeConfig(latest: boolean): Promise<void> {
  try {
    await refreshHotkeyStatus();
  } catch (err) {
    console.error("could not refresh hotkey status", err);
  }
  renderBindings();
  if (latest) renderBehaviour();
}

async function restoreDefaults(): Promise<void> {
  // Every reset supersedes earlier feedback, including the half-success
  // where only launch at login stays put; `reset-error` reports the outcome.
  for (const target of [
    dom.bindingError,
    dom.cyclingError,
    dom.gapsError,
    dom.motionError,
    dom.launchError,
  ]) {
    setSettingsError(target, null);
  }
  setResetStatus("");
  // The backend keeps what the reset replaced, and keeps the first snapshot
  // if this is a repeat, so Undo always leads back to the user's settings.
  const saved = await saveSetting(
    dom.resetError,
    resetToDefaults,
    resetErrorMessage,
  );
  if (saved === false) return;
  // A newer change is already queued: it ends the undo and renders its own
  // reply.
  if (saved === null) {
    setResetStatus(STRINGS.defaultsRestored);
    await renderWholeConfig(false);
    return;
  }
  // Offered in the same turn the reply arrives, before any await, so a change
  // made right after the reset still finds the offer and ends it.
  undoAvailable = true;
  dom.undoReset.hidden = false;
  undoTimer = window.setTimeout(clearUndo, UNDO_WINDOW_MS);
  setResetStatus(STRINGS.undoOffered);
  await renderWholeConfig(true);
}

/** Rejection used when another window changed a setting after the reset. */
const UNDO_EXPIRED = Symbol("undo expired");

function undoErrorMessage(err: unknown): string {
  return err === UNDO_EXPIRED
    ? STRINGS.undoExpired
    : settingsErrorMessage(err);
}

async function undoRestoreDefaults(): Promise<void> {
  if (!undoAvailable) return;
  // Undo is one-shot: drop it before the write so a second press cannot
  // queue the same restore twice.
  clearUndo();
  setResetStatus("");
  setSettingsError(dom.resetError, null);
  const saved = await saveSetting(
    dom.resetError,
    async () => {
      const restored = await undoResetToDefaults();
      if (restored === null) throw UNDO_EXPIRED;
      return restored;
    },
    undoErrorMessage,
  );
  if (saved === false) return;
  setResetStatus(STRINGS.undone);
  await renderWholeConfig(saved !== null);
}

function renderBehaviour(): void {
  if (!config) return;
  const g = config.gap;
  dom.gapWindow.value = String(g.window);
  dom.gapEdgeTop.value = String(g.edgeTop);
  dom.gapEdgeBottom.value = String(g.edgeBottom);
  dom.gapEdgeLeft.value = String(g.edgeLeft);
  dom.gapEdgeRight.value = String(g.edgeRight);
  dom.cycleEnabled.checked = config.subsequentExecutionMode === "cycle-sizes";
  renderCycleSizes(config);
  dom.animate.checked = config.animation.enabled;
  mirrorAnimationDuration(String(config.animation.durationMs));
  setAnimationDurationEnabled(config.animation.enabled);
  dom.launch.checked = config.launchOnLogin;
}

/** Marks the window as a development build. Installed builds render nothing. */
function renderBuildInfo(info: BuildInfo): void {
  if (info.kind !== "development") return;
  dom.developmentPanel.hidden = false;
  // The launch-on-login toggle is the one control whose behaviour differs, so
  // it says so where it is, not only in the panel at the top.
  dom.launchDevelopmentNote.hidden = false;
  // Linked only here: a description can be read even while hidden, and an
  // installed build must not be told its login item is not applied.
  dom.launch.setAttribute("aria-describedby", dom.launchDevelopmentNote.id);
  if (info.configDir) {
    dom.developmentConfigDir.textContent = STRINGS.configDir(info.configDir);
    dom.developmentConfigDir.hidden = false;
  }
}

const ACTION_LABELS: Readonly<Record<string, string>> = Object.fromEntries(
  ACTIONS.map((action) => [action.id, action.label]),
);

/** Human-readable label for a known config field path, or `null` for raw fallback. */
function resetFieldLabel(field: string): string | null {
  if (field.startsWith("keys.") || field.startsWith("bindings.")) {
    const action = field.slice(field.indexOf(".") + 1);
    const label = ACTION_LABELS[action];
    return label ? `${label} shortcut` : null;
  }
  switch (field) {
    case "keys":
    case "bindings":
      return "Shortcuts";
    case "placementModifiers":
      return "Move & size modifier";
    case "displayModifiers":
      return "Switch display modifier";
    case "gap":
    case "gaps":
      return "Spacing";
    case "cycleSizes":
      return "Cycle sizes";
    case "subsequentExecutionMode":
      return "Repeat-press behaviour";
    case "animation":
      return "Animate snaps";
    case "launchOnLogin":
      return loginItemLabel();
    case "orientationShown":
      return "Welcome guide state";
    case "schemaVersion":
      return "Config schema version";
    default:
      return null;
  }
}

function renderResetFields(fields: readonly string[]): void {
  dom.recoveryFields.replaceChildren();
  dom.recoveryFields.hidden = fields.length === 0;
  for (const field of fields) {
    const item = document.createElement("li");
    const label = resetFieldLabel(field);
    if (label) {
      const name = document.createElement("span");
      name.className = "recovery-field__label";
      name.textContent = label;
      const key = document.createElement("code");
      key.className = "recovery-field__key";
      key.textContent = field;
      item.append(name, " ", key);
    } else {
      const key = document.createElement("code");
      key.className = "recovery-field__key";
      key.textContent = field;
      item.append(key);
    }
    dom.recoveryFields.append(item);
  }
}

let activeRecovery: ConfigRecovery | null = null;
let recoveryDismissed = false;

function renderConfigRecovery(recovery: ConfigRecovery): void {
  const hasResets = recovery.resetFields.length > 0;
  if (recovery.kind === "newer-version") {
    dom.recoveryHeading.textContent = STRINGS.recoveryHeadingNewer;
    if (recovery.backupPath !== null) {
      dom.recoveryMessage.textContent = hasResets
        ? STRINGS.recoveryNewerBackedUpWithResets(recovery.schemaVersion)
        : STRINGS.recoveryNewerBackedUp(recovery.schemaVersion);
    } else {
      dom.recoveryMessage.textContent = hasResets
        ? STRINGS.recoveryNewerUntouchedWithResets(recovery.schemaVersion)
        : STRINGS.recoveryNewerUntouched(recovery.schemaVersion);
    }
  } else {
    dom.recoveryHeading.textContent = STRINGS.recoveryHeadingRecovered;
    const reason =
      recovery.kind === "corrupt"
        ? STRINGS.recoveryCorrupt
        : hasResets
          ? STRINGS.recoveryPartialReset
          : STRINGS.recoveryPartialResetFallback;
    const backupNote =
      recovery.backupPath !== null
        ? STRINGS.recoveredWithBackup
        : STRINGS.recoveredWithoutBackup;
    dom.recoveryMessage.textContent = `${reason} ${backupNote}`;
  }

  renderResetFields(recovery.resetFields);

  if (recovery.backupPath !== null) {
    dom.recoveryPath.textContent = recovery.backupPath;
    dom.recoveryPath.hidden = false;
    dom.recoveryOpenFolder.textContent = STRINGS.recoveryShowBackup;
  } else {
    dom.recoveryPath.textContent = "";
    dom.recoveryPath.hidden = true;
    dom.recoveryOpenFolder.textContent =
      recovery.kind === "newer-version"
        ? STRINGS.recoveryShowFile
        : STRINGS.recoveryOpenFolder;
  }
  dom.recoveryPanel.hidden = false;
}

/**
 * Refreshes a visible untouched `newer-version` notice after a settings write,
 * so it switches from "left untouched on disk" to showing the backup that the
 * write just created.
 */
async function refreshPendingRecovery(): Promise<void> {
  if (
    recoveryDismissed ||
    !activeRecovery ||
    activeRecovery.kind !== "newer-version" ||
    activeRecovery.backupPath !== null
  ) {
    return;
  }
  let next: ConfigRecovery | null;
  try {
    next = await getConfigRecovery();
  } catch (err) {
    console.error("could not refresh the settings recovery notice", err);
    return;
  }
  if (recoveryDismissed) return;
  if (!next) {
    activeRecovery = null;
    dom.recoveryPanel.hidden = true;
    return;
  }
  activeRecovery = next;
  renderConfigRecovery(next);
}

/**
 * Tells the user, once, that this launch could not read their saved settings.
 * The panel is wired here rather than in `wireEvents` because it only exists
 * when there is something to say.
 */
async function bootConfigRecovery(): Promise<void> {
  let recovery: ConfigRecovery | null;
  try {
    recovery = await getConfigRecovery();
  } catch (err) {
    console.error("could not read the settings recovery notice", err);
    return;
  }
  if (!recovery) return;

  activeRecovery = recovery;
  renderConfigRecovery(recovery);

  dom.recoveryOpenFolder.addEventListener("click", async () => {
    dom.recoveryStatus.textContent = "";
    try {
      await revealConfigBackup();
    } catch (err) {
      dom.recoveryStatus.textContent = STRINGS.openFolderFailed(err);
    }
  });
  dom.recoveryDismiss.addEventListener("click", async () => {
    recoveryDismissed = true;
    activeRecovery = null;
    dom.recoveryPanel.hidden = true;
    try {
      await dismissConfigRecovery();
    } catch (err) {
      console.error("could not dismiss the settings recovery notice", err);
    }
  });
}

/** Builds the cycle-size pill toggles once, then reflects the saved selection. */
function renderCycleSizes(cfg: Config): void {
  if (dom.cycleSizesGrid.childElementCount === 0) {
    for (const size of CYCLE_SIZES) {
      const button = document.createElement("button");
      button.type = "button";
      button.id = `cycle-size-${size.id}`;
      button.className = "size-pill";
      button.dataset.size = size.id;
      button.textContent = size.label;
      button.setAttribute("aria-pressed", "false");
      button.setAttribute("aria-label", size.ariaLabel);
      button.title = size.ariaLabel;
      button.addEventListener("click", () => {
        const nextPressed = button.getAttribute("aria-pressed") !== "true";
        button.setAttribute("aria-pressed", String(nextPressed));
        button.classList.toggle("size-pill--on", nextPressed);
        void commitCycling();
      });
      dom.cycleSizesGrid.append(button);
    }
  }

  const selected = new Set(cfg.cycleSizes);
  for (const button of cycleSizeButtons()) {
    const on = selected.has(button.dataset.size as CycleSize);
    button.setAttribute("aria-pressed", String(on));
    button.classList.toggle("size-pill--on", on);
  }
  // With cycling switched off the sizes have no effect, so say so rather than
  // leaving controls that silently do nothing.
  dom.cycleSizes.disabled = cfg.subsequentExecutionMode !== "cycle-sizes";
}

function cycleSizeButtons(): HTMLButtonElement[] {
  return [...dom.cycleSizesGrid.querySelectorAll<HTMLButtonElement>("button")];
}

async function commitCycling(): Promise<void> {
  const mode: SubsequentExecutionMode = dom.cycleEnabled.checked
    ? "cycle-sizes"
    : "do-nothing";
  const sizes = cycleSizeButtons()
    .filter((button) => button.getAttribute("aria-pressed") === "true")
    .map((button) => button.dataset.size as CycleSize);
  if (await saveSetting(dom.cyclingError, () => setCycling(mode, sizes))) {
    renderBehaviour();
  }
}

function clampGap(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.min(200, Math.max(0, Math.round(value)));
}

/** Reads the current gap controls into a `Gaps` payload. */
function readGaps(): Gaps {
  return {
    window: clampGap(Number(dom.gapWindow.value)),
    edgeTop: clampGap(Number(dom.gapEdgeTop.value)),
    edgeBottom: clampGap(Number(dom.gapEdgeBottom.value)),
    edgeLeft: clampGap(Number(dom.gapEdgeLeft.value)),
    edgeRight: clampGap(Number(dom.gapEdgeRight.value)),
  };
}

async function commitGaps(): Promise<void> {
  const gaps = readGaps();
  if (await saveSetting(dom.gapsError, () => setGaps(gaps))) {
    renderBehaviour();
  }
}

/**
 * Clamps a duration into the range the core crate enforces on save. These
 * bounds match `MIN_ANIMATION_DURATION_MS` and `MAX_ANIMATION_DURATION_MS`,
 * but this is presentation only: `normalize` clamps again on the way to disk
 * and remains the real guard.
 */
function clampAnimationDuration(raw: string): number {
  const parsed = Number(raw.trim());
  if (raw.trim() === "" || !Number.isFinite(parsed)) {
    return config?.animation.durationMs ?? 220;
  }
  return Math.round(Math.min(1000, Math.max(40, parsed)));
}

/** Puts a settled duration into the slider and live readout. */
function mirrorAnimationDuration(raw: string): void {
  const ms = clampAnimationDuration(raw);
  dom.animationDuration.value = String(ms);
  const pct = ((ms - 40) / (1000 - 40)) * 100;
  dom.animationDuration.style.setProperty("--slider-pct", `${pct}%`);
  dom.animationDurationValue.textContent = `${ms} ms`;
}

/** Duration is meaningless while animation is off, so it follows the toggle. */
function setAnimationDurationEnabled(enabled: boolean): void {
  dom.animationDuration.disabled = !enabled;
  dom.animationDurationWrap.classList.toggle("slider-wrap--disabled", !enabled);
}

async function commitAnimationDuration(): Promise<void> {
  const durationMs = Number(dom.animationDuration.value);
  if (await saveSetting(dom.motionError, () => setAnimationDuration(durationMs))) {
    if (config) mirrorAnimationDuration(String(config.animation.durationMs));
  }
}

/**
 * Fits the panel to where the user is: every press of the primary button opens
 * the Privacy & Security pane, and the first one also asks macOS for its
 * prompt, which it only ever shows once. After that the separate "Open" button
 * would be a duplicate. Finder can only reveal a real app bundle.
 */
async function renderAccessibilityHelp(): Promise<void> {
  let help;
  try {
    help = await getAccessibilityHelp();
  } catch (err) {
    console.error("could not read accessibility help", err);
    return;
  }
  const prompted = help.grantStep === "open-settings";
  dom.grant.textContent = prompted
    ? STRINGS.grantOpenSettings
    : STRINGS.grantPrompt;
  dom.openAccessibility.hidden = prompted;
  dom.permissionPrompted.hidden = !prompted;
  dom.revealApp.hidden = help.appBundle === null;
  dom.permissionUnbundled.hidden = help.appBundle !== null;
}

function setPermissionStatus(text: string): void {
  dom.permissionStatus.textContent = text;
}

async function grantPermission(): Promise<void> {
  setPermissionStatus("");
  let message: string;
  try {
    await requestAccessibility();
    message = STRINGS.accessibilityOpened;
  } catch (err) {
    message = STRINGS.accessibilityFailed(err);
  }
  await renderAccessibilityHelp();
  await refreshPermission();
  // Granted meanwhile: the panel is gone and there is nothing left to say.
  if (!dom.permissionPanel.hidden) setPermissionStatus(message);
}

/**
 * Refreshes the permission panel, polling while permission is denied.
 *
 * Startup, the poll and `permission-changed` can overlap, so each call takes a
 * ticket and only the newest one may change the panel. Otherwise an older
 * "granted" reply landing after a revocation would hide the panel and stop
 * the poll for good.
 */
let permissionTicket = 0;

async function refreshPermission(): Promise<void> {
  const ticket = ++permissionTicket;
  let status;
  try {
    status = await getPermissionStatus(false);
  } catch (err) {
    // An unreadable status is not a denial: the Rust side applies hotkeys
    // anyway in that case, so the panel stays quiet rather than accusing.
    console.error("permission check failed", err);
    return;
  }
  if (ticket !== permissionTicket) return;

  const denied = status === "denied";
  if (denied && dom.permissionPanel.hidden) {
    await renderAccessibilityHelp();
    if (ticket !== permissionTicket) return;
  }
  dom.permissionPanel.hidden = !denied;

  if (denied && permissionTimer === null) {
    permissionTimer = window.setInterval(() => void refreshPermission(), 2000);
  } else if (!denied && permissionTimer !== null) {
    window.clearInterval(permissionTimer);
    permissionTimer = null;
    setPermissionStatus("");
    // Permission just became available: surface any late hotkey status.
    await refreshHotkeyStatus();
    renderBindings();
  }
}

function wireEvents(): void {
  for (const input of [
    dom.gapWindow,
    dom.gapEdgeTop,
    dom.gapEdgeBottom,
    dom.gapEdgeLeft,
    dom.gapEdgeRight,
  ]) {
    input.addEventListener("change", () => void commitGaps());
  }
  dom.cycleEnabled.addEventListener("change", () => void commitCycling());
  dom.animate.addEventListener("change", async () => {
    const enabled = dom.animate.checked;
    if (await saveSetting(dom.motionError, () => setAnimation(enabled))) {
      if (config) setAnimationDurationEnabled(config.animation.enabled);
    }
  });

  dom.animationDuration.addEventListener("input", () =>
    mirrorAnimationDuration(dom.animationDuration.value),
  );
  dom.animationDuration.addEventListener(
    "change",
    () => void commitAnimationDuration(),
  );

  dom.launch.addEventListener("change", () => {
    const enabled = dom.launch.checked;
    void saveSetting(dom.launchError, () => setLaunchOnLogin(enabled));
  });

  dom.reset.addEventListener("click", () => {
    void confirmDialog({
      title: STRINGS.resetTitle,
      message: STRINGS.resetMessage(isMac()),
      confirmLabel: STRINGS.resetConfirm,
      danger: true,
      returnFocus: () => dom.reset,
    }).then((ok) => {
      if (ok) void restoreDefaults();
    });
  });
  dom.undoReset.addEventListener("click", () => void undoRestoreDefaults());

  dom.grant.addEventListener("click", () => void grantPermission());
  dom.showWelcome.addEventListener("click", () => {
    void openWelcome().catch((err) =>
      console.error("could not open the welcome window", err),
    );
  });
  dom.openAccessibility.addEventListener("click", async () => {
    setPermissionStatus("");
    try {
      await openAccessibilitySettings();
      setPermissionStatus(STRINGS.accessibilityOpened);
    } catch (err) {
      setPermissionStatus(STRINGS.accessibilityFailed(err));
    }
  });
  dom.revealApp.addEventListener("click", async () => {
    setPermissionStatus("");
    try {
      await revealAppBundle();
    } catch (err) {
      setPermissionStatus(STRINGS.revealFailed(err));
    }
  });
}

function applyPlatformCopy(): void {
  const mac = isMac();
  const unit = mac ? "pt" : "px";
  const unitWord = mac ? "points" : "pixels";
  const loginLabel = loginItemLabel();

  dom.gapUnit.textContent = unit;
  dom.gapWindow.setAttribute(
    "aria-label",
    `Gap between windows in ${unitWord}`,
  );
  dom.gapEdgesFieldset.setAttribute(
    "aria-label",
    `Screen-edge gaps in ${unitWord}`,
  );
  dom.gapEdgeTop.setAttribute(
    "aria-label",
    `Top screen-edge gap in ${unitWord}`,
  );
  dom.gapEdgeBottom.setAttribute(
    "aria-label",
    `Bottom screen-edge gap in ${unitWord}`,
  );
  dom.gapEdgeLeft.setAttribute(
    "aria-label",
    `Left screen-edge gap in ${unitWord}`,
  );
  dom.gapEdgeRight.setAttribute(
    "aria-label",
    `Right screen-edge gap in ${unitWord}`,
  );
  dom.launchLabel.textContent = loginLabel;
  dom.developmentLoginLabel.textContent = loginLabel;
}

let booted = false;

/** Boots the settings screen, the window's default. Runs once. */
export async function bootSettings(): Promise<void> {
  if (booted) return;
  booted = true;
  dom.app.classList.add("app--settings");
  applyPlatformCopy();
  void getVersion()
    .then((version) => {
      dom.settingsVersion.textContent = `v${version}`;
      dom.settingsVersion.hidden = false;
    })
    .catch((err) => console.error("could not read app version", err));
  // Every write, from this window or another, ends the backend's undo
  // snapshot, so the offer goes with it.
  configureWrites({
    beforeWrite: clearUndo,
    afterWrite: () => void refreshPendingRecovery(),
    changedElsewhere: clearUndo,
    render: () => {
      renderBehaviour();
      renderBindings();
    },
    renderElsewhere: () => {
      // A field mid-edit only commits on change, so nothing is queued for it
      // yet; keep what the user is typing rather than resetting it.
      const active = document.activeElement;
      const editing =
        active instanceof HTMLInputElement && active.type !== "checkbox"
          ? active.value
          : null;
      renderBehaviour();
      renderBindings();
      if (editing !== null) {
        const field = active as HTMLInputElement;
        field.value = editing;
        // Paired controls (slider and number) follow the field through its
        // input listener; re-run it so a later commit reads the edit.
        field.dispatchEvent(new Event("input", { bubbles: true }));
      }
    },
  });
  wireEvents();
  // Subscribed before the first read below, so no change is missed between.
  await followChangesElsewhere();
  // Build provenance is fetched first and separately: if it fails, the rest of
  // the settings UI should still load.
  try {
    renderBuildInfo(await getBuildInfo());
  } catch (err) {
    console.error("could not read build info", err);
  }
  await bootConfigRecovery();
  // A grant or revocation noticed in the background (or by a failed action)
  // shows here straight away, even while the panel is hidden and not polling.
  // Awaited before the first permission check below, so a change in between
  // is not lost.
  try {
    await listen(PERMISSION_CHANGED_EVENT, () => void refreshPermission());
  } catch (err) {
    console.error("could not listen for permission changes", err);
  }
  // Subscribed before the first fetch, so a change in between is not lost.
  try {
    await listenForHotkeyStatus();
  } catch (err) {
    console.error("could not follow hotkey status changes", err);
  }
  try {
    setConfig(await getConfig());
    await refreshHotkeyStatus();
  } catch (err) {
    setSettingsError(dom.bindingError, STRINGS.loadFailed(err));
    return;
  }
  await refreshPermission();
  renderBindings();
  renderBehaviour();
}
