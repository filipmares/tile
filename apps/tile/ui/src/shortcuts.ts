// The shortcut editor: two modifier groups (Move & size and Switch display),
// each with inline tactile modifier keycap toggles paired with fixed arrow
// keys, plus a live composed-gesture note.

import { listen } from "@tauri-apps/api/event";
import { getHotkeyStatus, setGroupModifiers } from "./api";
import { confirmDialog } from "./confirm";
import { dom } from "./dom";
import {
  formatHotkey,
  formatModifiers,
  hotkeyProblem,
  isMac,
  modifierCollisions,
  modifierToggles,
  modifierWarnings,
} from "./hotkey";
import { renderWholeConfig, saveSetting } from "./settings";
import { config } from "./state";
import {
  ACTIONS,
  bindingFor,
  Config,
  groupModifiers,
  Hotkey,
  HotkeyStatus,
  KeyCode,
  ShortcutGroup,
  WindowAction,
} from "./types";
import { setFieldError } from "./writes";

const CHORD_ROWS: ReadonlyArray<{
  id: ShortcutGroup;
  label: string;
  ariaLabel: string;
}> = [
  {
    id: "placement",
    label: "Move & size",
    ariaLabel: "Move and size modifier keys",
  },
  {
    id: "displays",
    label: "Switch display",
    ariaLabel: "Switch display modifier keys",
  },
];

const ARROW_GLYPHS = ["←", "↑", "↓", "→"] as const;

/** User-facing copy for the shortcut editor. */
const STRINGS = {
  applyError: (error: string) =>
    `Windows could not apply the latest shortcut change. A previously active shortcut may still be in effect. ${error}`,
  hookUnavailable:
    "Some shortcuts aren't working right now. Tile will keep retrying.",
  unavailable: (chord: string, reason: string | null | undefined) =>
    `${chord} is unavailable: ${reason ?? "Windows rejected it."}`,
  warningTitle: (label: string) => `Use ${label} anyway?`,
  saveAnyway: "Use it anyway",
  modifierCollision: (pairs: string) =>
    `Both groups cannot share this modifier while ${pairs} use the same key. Pick a different modifier.`,
  modifierImpossible: (chord: string, reason: string) =>
    `Cannot use this modifier because ${chord} is unavailable: ${reason}`,
};

function listLabels(labels: string[]): string {
  if (labels.length <= 1) return labels.join("");
  return `${labels.slice(0, -1).join(", ")} and ${labels[labels.length - 1]}`;
}

function labelFor(action: WindowAction): string {
  return ACTIONS.find((a) => a.id === action)?.label ?? action;
}

let hotkeyStatus: HotkeyStatus = {
  bindings: [],
  hookInstalled: false,
  hookUnavailable: false,
  applyError: null,
};

let permissionDenied = false;

export async function refreshHotkeyStatus(): Promise<void> {
  hotkeyStatus = await getHotkeyStatus();
}

function renderHotkeyHealth(): void {
  dom.hotkeyHookWarning.hidden = !hotkeyStatus.hookUnavailable;
  dom.hotkeyHookWarning.textContent = hotkeyStatus.hookUnavailable
    ? STRINGS.hookUnavailable
    : "";
}

function renderHotkeyApplyError(): void {
  const error = hotkeyStatus.applyError;
  dom.hotkeyApplyError.hidden = error === null;
  dom.hotkeyApplyError.textContent =
    error === null ? "" : STRINGS.applyError(error);
}

/** Updates the quiet semantic status chip beside the Shortcuts heading. */
export function renderShortcutsStatus(denied?: boolean): void {
  if (denied !== undefined) permissionDenied = denied;
  if (!config) {
    dom.shortcutsStatus.hidden = true;
    return;
  }

  const unavailableCount = hotkeyStatus.bindings.filter(
    (b) => b.route === "unavailable",
  ).length;
  const activeCount = ACTIONS.filter(
    (a) => bindingFor(config!, a.id) !== null,
  ).length;

  let tone: "emerald" | "amber" | "coral" = "emerald";
  let text = `${activeCount} ${activeCount === 1 ? "chord" : "chords"} active`;

  if (hotkeyStatus.applyError !== null) {
    tone = "coral";
    text = "Shortcut issue";
  } else if (unavailableCount > 0) {
    tone = "coral";
    text = `${unavailableCount} unavailable`;
  } else if (hotkeyStatus.hookUnavailable) {
    tone = "amber";
    text = "Retrying shortcuts";
  } else if (permissionDenied) {
    tone = "amber";
    text = "Permission needed";
  }

  const ledClass = `led led--${tone}`;
  if (dom.shortcutsStatusLed.className !== ledClass) {
    dom.shortcutsStatusLed.className = ledClass;
  }
  if (dom.shortcutsStatusText.textContent !== text) {
    dom.shortcutsStatusText.textContent = text;
  }
  dom.shortcutsStatus.hidden = false;
}

export async function listenForHotkeyStatus(): Promise<void> {
  await listen<HotkeyStatus>("hotkey-status-changed", ({ payload }) => {
    const routesChanged =
      JSON.stringify(payload.bindings) !==
        JSON.stringify(hotkeyStatus.bindings) ||
      payload.applyError !== hotkeyStatus.applyError;
    hotkeyStatus = payload;
    renderHotkeyHealth();
    renderHotkeyApplyError();
    renderShortcutsStatus();
    if (routesChanged && config) renderBindings();
  });
}

export function renderBindings(): void {
  if (!config) return;
  renderHotkeyHealth();
  renderHotkeyApplyError();
  renderShortcutsStatus();

  const active = document.activeElement;
  const focusedId =
    active instanceof HTMLElement &&
    active.id &&
    dom.shortcutGroups.contains(active)
      ? active.id
      : null;

  renderChordList(config);
  if (focusedId) document.getElementById(focusedId)?.focus();
}

function renderChordList(cfg: Config): void {
  const mac = isMac();
  const toggles = modifierToggles(mac);

  dom.shortcutGroups.replaceChildren();

  for (const rowMeta of CHORD_ROWS) {
    const mods = groupModifiers(cfg, rowMeta.id);
    const activeBits = toggles.filter((t) => (mods & t.bit) !== 0).length;

    const row = document.createElement("div");
    row.className = "chord-row";

    const name = document.createElement("span");
    name.className = "chord-row__name";
    name.textContent = rowMeta.label;

    const formula = document.createElement("div");
    formula.className = "chord-row__formula";

    const strip = document.createElement("div");
    strip.className = "mod-strip";
    strip.setAttribute("role", "group");
    strip.setAttribute("aria-label", rowMeta.ariaLabel);

    for (const toggle of toggles) {
      const isOn = (mods & toggle.bit) !== 0;
      const isLocked = isOn && activeBits <= 1;
      const button = document.createElement("button");
      button.type = "button";
      button.id = `mod-toggle-${rowMeta.id}-${toggle.bit}`;
      button.className = mac
        ? "keycap-toggle"
        : "keycap-toggle keycap-toggle--wide";
      if (isOn) button.classList.add("keycap-toggle--on");
      button.setAttribute("aria-pressed", String(isOn));
      button.setAttribute("aria-label", toggle.ariaLabel);
      button.title = isLocked
        ? `${toggle.ariaLabel} (at least one modifier required)`
        : toggle.ariaLabel;
      button.append(document.createTextNode(toggle.label));
      // Keep at least one modifier selected for each group.
      if (isLocked) {
        button.disabled = true;
        const lock = document.createElement("span");
        lock.className = "keycap-toggle__lock";
        lock.setAttribute("aria-hidden", "true");
        button.append(lock);
      }
      button.addEventListener("click", () => {
        const nextMods = isOn ? mods & ~toggle.bit : mods | toggle.bit;
        if (nextMods === 0) return;
        void confirmAndApplyModifiers(
          rowMeta.id,
          nextMods,
          () => document.getElementById(button.id),
        );
      });
      strip.append(button);
    }

    const plus = document.createElement("span");
    plus.className = "chord-row__plus";
    plus.setAttribute("aria-hidden", "true");
    plus.textContent = "+";

    const arrows = document.createElement("span");
    arrows.className = "arrows-fixed";
    arrows.setAttribute("role", "img");
    arrows.setAttribute("aria-label", "Arrow keys");
    for (const glyph of ARROW_GLYPHS) {
      const span = document.createElement("span");
      span.setAttribute("aria-hidden", "true");
      span.textContent = glyph;
      arrows.append(span);
    }

    formula.append(strip, plus, arrows);
    row.append(name, formula);
    dom.shortcutGroups.append(row);
  }

  dom.shortcutGroups.append(renderGestureNote(cfg, mac));

  const unavailable = hotkeyStatus.bindings.filter(
    (b) => b.route === "unavailable",
  );
  if (unavailable.length > 0) {
    const first = unavailable[0];
    const p = document.createElement("p");
    p.className = "field__error";
    p.setAttribute("role", "alert");
    p.textContent = STRINGS.unavailable(
      formatHotkey(first.hotkey),
      first.reason,
    );
    dom.shortcutGroups.append(p);
  }
}

function renderGestureNote(cfg: Config, mac: boolean): HTMLParagraphElement {
  const p = document.createElement("p");
  p.className = "chord-note";

  const mods = formatModifiers(cfg.placementModifiers, mac);

  const cornersStrong = document.createElement("strong");
  cornersStrong.textContent = "Corners:";

  const centerStrong = document.createElement("strong");
  centerStrong.textContent = "Center column:";

  p.append(
    cornersStrong,
    ` hold ${mods}, press ←/→ then ↑/↓ · `,
    centerStrong,
    " press ↑ twice.",
  );
  return p;
}

async function confirmAndApplyModifiers(
  group: ShortcutGroup,
  modifiers: number,
  returnFocus: () => HTMLElement | null,
): Promise<void> {
  if (!config) return;
  setFieldError(dom.bindingError, null);
  const mac = isMac();

  const collisions = modifierCollisions(config, group, modifiers);
  if (collisions.length > 0) {
    const pairs = listLabels(
      collisions.map(([a, b]) => `${labelFor(a)} and ${labelFor(b)}`),
    );
    setFieldError(dom.bindingError, STRINGS.modifierCollision(pairs));
    renderBindings();
    returnFocus()?.focus();
    return;
  }

  const groupKeys = ACTIONS.filter((a) => a.group === group)
    .map((a) => config?.keys[a.id])
    .filter((k): k is KeyCode => Boolean(k));

  for (const key of groupKeys) {
    const hk: Hotkey = { modifiers, key };
    const problem = hotkeyProblem(hk, mac);
    if (problem) {
      setFieldError(
        dom.bindingError,
        STRINGS.modifierImpossible(formatHotkey(hk), problem),
      );
      renderBindings();
      returnFocus()?.focus();
      return;
    }
  }

  const label = formatModifiers(modifiers, mac);
  for (const warning of modifierWarnings(modifiers, groupKeys, mac)) {
    const ok = await confirmDialog({
      title: STRINGS.warningTitle(label),
      message: warning,
      confirmLabel: STRINGS.saveAnyway,
      returnFocus,
    });
    if (!ok) {
      renderBindings();
      return;
    }
  }

  const saved = await saveSetting(dom.bindingError, () =>
    setGroupModifiers(group, modifiers),
  );
  if (saved === false) {
    renderBindings();
    return;
  }
  await renderWholeConfig(saved !== null);
}
