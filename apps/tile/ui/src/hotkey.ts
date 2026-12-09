// Hotkey display and validation helpers for the shortcut groups.

import {
  ACTIONS,
  Config,
  groupModifiers,
  Hotkey,
  KeyCode,
  MOD,
  ShortcutGroup,
  WindowAction,
} from "./types";

export function isMac(): boolean {
  return /mac/i.test(navigator.userAgent) || /mac/i.test(navigator.platform);
}

export function loginItemLabel(): string {
  return isMac() ? "Launch Tile at login" : "Start with Windows";
}

export function windowsHotkeyProblem(hotkey: Hotkey): string | null {
  if (hotkey.key === "f12") {
    return "F12 is reserved by the Windows debugger.";
  }
  if (hotkey.key === "l" && (hotkey.modifiers & MOD.META) !== 0) {
    return "Win+L is reserved for locking Windows.";
  }
  if (
    hotkey.key === "delete" &&
    (hotkey.modifiers & (MOD.CONTROL | MOD.ALT)) ===
      (MOD.CONTROL | MOD.ALT)
  ) {
    return "Ctrl+Alt+Delete is reserved by Windows.";
  }
  return null;
}

export function hasAltGrRisk(hotkey: Hotkey): boolean {
  return (
    (hotkey.modifiers & (MOD.CONTROL | MOD.ALT)) ===
    (MOD.CONTROL | MOD.ALT)
  );
}

/**
 * Pairs `[inGroup, inOtherGroup]` that would collide if `group`'s modifier
 * were changed to `modifiers`.
 */
export function modifierCollisions(
  cfg: Config,
  group: ShortcutGroup,
  modifiers: number,
): Array<[WindowAction, WindowAction]> {
  const otherGroup: ShortcutGroup =
    group === "placement" ? "displays" : "placement";
  if (modifiers !== groupModifiers(cfg, otherGroup)) return [];

  const inGroup = ACTIONS.filter((a) => a.group === group);
  const inOther = ACTIONS.filter((a) => a.group === otherGroup);
  const collisions: Array<[WindowAction, WindowAction]> = [];
  for (const a of inGroup) {
    const key = cfg.keys[a.id];
    if (!key) continue;
    for (const b of inOther) {
      if (cfg.keys[b.id] === key) collisions.push([a.id, b.id]);
    }
  }
  return collisions;
}

export interface ModifierToggle {
  bit: number;
  label: string;
  ariaLabel: string;
}

/** Individual tactile modifier keycaps for each shortcut group. */
export function modifierToggles(mac = isMac()): readonly ModifierToggle[] {
  if (mac) {
    return [
      { bit: MOD.CONTROL, label: "⌃", ariaLabel: "Control" },
      { bit: MOD.ALT, label: "⌥", ariaLabel: "Option" },
      { bit: MOD.SHIFT, label: "⇧", ariaLabel: "Shift" },
      { bit: MOD.META, label: "⌘", ariaLabel: "Command" },
    ];
  }
  return [
    { bit: MOD.CONTROL, label: "Ctrl", ariaLabel: "Ctrl" },
    { bit: MOD.ALT, label: "Alt", ariaLabel: "Alt" },
    { bit: MOD.SHIFT, label: "Shift", ariaLabel: "Shift" },
    { bit: MOD.META, label: "Win", ariaLabel: "Win" },
  ];
}

const ALT_GR_WARNING =
  "Windows treats Ctrl+Alt as AltGr on many keyboard layouts. This modifier may prevent typing characters such as @, €, {, or }.";

/** Warnings for choosing `modifiers` for a group whose bound keys are `keys`. */
export function modifierWarnings(
  modifiers: number,
  keys: KeyCode[],
  mac = isMac(),
): string[] {
  const warnings = new Set<string>();
  if (modifiers === MOD.SHIFT) {
    warnings.add(
      "Shift alone interferes with capital letters and text selection.",
    );
  }
  if (!mac && (modifiers & (MOD.CONTROL | MOD.ALT)) === (MOD.CONTROL | MOD.ALT)) {
    warnings.add(ALT_GR_WARNING);
  }
  for (const key of keys) {
    for (const warning of hotkeyWarnings({ modifiers, key }, mac)) {
      warnings.add(warning);
    }
  }
  return [...warnings];
}

/**
 * A chord macOS or its built-in apps already use. Tile may still register
 * it, so this warns rather than refusing.
 */
export function macShortcutWarning(hotkey: Hotkey): string | null {
  const { modifiers: m, key } = hotkey;
  const arrows: KeyCode[] = ["left", "right", "up", "down"];
  if (m === MOD.META && key === "tab") {
    return "macOS uses ⌘Tab to switch apps.";
  }
  if (m === MOD.META && key === "space") {
    return "macOS uses ⌘Space for Spotlight.";
  }
  if (m === MOD.CONTROL && key === "space") {
    return "macOS uses ⌃Space to switch input sources.";
  }
  if (m === MOD.META && key === "backtick") {
    return "macOS uses ⌘` to switch between an app's windows.";
  }
  if (m === (MOD.META | MOD.SHIFT) && ["digit3", "digit4", "digit5"].includes(key)) {
    return "macOS uses this shortcut for screenshots.";
  }
  if (m === (MOD.CONTROL | MOD.META) && key === "q") {
    return "macOS uses ⌃⌘Q to lock the screen.";
  }
  if (m === (MOD.ALT | MOD.META) && key === "escape") {
    return "macOS uses ⌥⌘Esc to force quit apps.";
  }
  if (m === MOD.CONTROL && arrows.includes(key)) {
    return "macOS uses this shortcut for Mission Control and switching spaces.";
  }
  return null;
}

/** A chord the OS will not let Tile have. The recorder refuses these. */
export function hotkeyProblem(hotkey: Hotkey, mac: boolean): string | null {
  return mac ? null : windowsHotkeyProblem(hotkey);
}

/** OS behaviour a chord would interfere with. Each one needs a yes to save. */
export function hotkeyWarnings(hotkey: Hotkey, mac: boolean): string[] {
  if (mac) {
    const warning = macShortcutWarning(hotkey);
    return warning ? [warning] : [];
  }
  const warnings: string[] = [];
  if (hasAltGrRisk(hotkey)) {
    warnings.push(ALT_GR_WARNING);
  }
  const known = knownWindowsShortcutWarning(hotkey);
  if (known) warnings.push(known);
  return warnings;
}

export function knownWindowsShortcutWarning(hotkey: Hotkey): string | null {
  const arrows: KeyCode[] = ["left", "right", "up", "down"];
  if (
    hotkey.modifiers === MOD.META &&
    arrows.includes(hotkey.key)
  ) {
    return "Windows uses this shortcut for snapping or maximizing windows. Tile will intercept it so the Tile action takes precedence.";
  }
  if (
    hotkey.modifiers === (MOD.META | MOD.ALT) &&
    (arrows.includes(hotkey.key) ||
      ["b", "d", "g", "m", "r", "t", "w"].includes(hotkey.key))
  ) {
    return "Windows or Game Bar commonly uses this shortcut. Tile may need to intercept it, or it may remain unavailable.";
  }
  return null;
}

const KEY_LABELS: Readonly<Record<KeyCode, string>> = {
  // navigation and editing
  left: "Left",
  right: "Right",
  up: "Up",
  down: "Down",
  enter: "Enter",
  space: "Space",
  backspace: "Backspace",
  delete: "Delete",
  escape: "Esc",
  tab: "Tab",
  insert: "Insert",
  home: "Home",
  end: "End",
  "page-up": "PageUp",
  "page-down": "PageDown",
  // letters
  a: "A",
  b: "B",
  c: "C",
  d: "D",
  e: "E",
  f: "F",
  g: "G",
  h: "H",
  i: "I",
  j: "J",
  k: "K",
  l: "L",
  m: "M",
  n: "N",
  o: "O",
  p: "P",
  q: "Q",
  r: "R",
  s: "S",
  t: "T",
  u: "U",
  v: "V",
  w: "W",
  x: "X",
  y: "Y",
  z: "Z",
  // top-row digits
  digit0: "0",
  digit1: "1",
  digit2: "2",
  digit3: "3",
  digit4: "4",
  digit5: "5",
  digit6: "6",
  digit7: "7",
  digit8: "8",
  digit9: "9",
  // Punctuation is shown as the US-layout symbol here, which is friendlier in
  // the UI than the word used by `KeyCode::label()`. The two never have to
  // agree: this string is display-only, and the config stores the `KeyCode`.
  backtick: "`",
  minus: "-",
  equals: "=",
  "left-bracket": "[",
  "right-bracket": "]",
  backslash: "\\",
  semicolon: ";",
  quote: "'",
  comma: ",",
  period: ".",
  slash: "/",
  // function keys
  f1: "F1",
  f2: "F2",
  f3: "F3",
  f4: "F4",
  f5: "F5",
  f6: "F6",
  f7: "F7",
  f8: "F8",
  f9: "F9",
  f10: "F10",
  f11: "F11",
  f12: "F12",
  f13: "F13",
  f14: "F14",
  f15: "F15",
  f16: "F16",
  f17: "F17",
  f18: "F18",
  f19: "F19",
  f20: "F20",
  f21: "F21",
  f22: "F22",
  f23: "F23",
  f24: "F24",
  // numeric keypad
  numpad0: "Num0",
  numpad1: "Num1",
  numpad2: "Num2",
  numpad3: "Num3",
  numpad4: "Num4",
  numpad5: "Num5",
  numpad6: "Num6",
  numpad7: "Num7",
  numpad8: "Num8",
  numpad9: "Num9",
  // Numpad operators keep their word labels (matching `KeyCode::label()`)
  // rather than symbols, so no rendered hotkey ever contains a `+`.
  "numpad-add": "NumAdd",
  "numpad-subtract": "NumSubtract",
  "numpad-multiply": "NumMultiply",
  "numpad-divide": "NumDivide",
  "numpad-decimal": "NumDecimal",
  "numpad-enter": "NumEnter",
};

/** Renders a modifier bitmask with platform-correct symbols. */
export function formatModifiers(modifiers: number, mac = isMac()): string {
  const parts: string[] = [];
  if (mac) {
    if (modifiers & MOD.CONTROL) parts.push("⌃");
    if (modifiers & MOD.ALT) parts.push("⌥");
    if (modifiers & MOD.SHIFT) parts.push("⇧");
    if (modifiers & MOD.META) parts.push("⌘");
    return parts.join("");
  }
  if (modifiers & MOD.CONTROL) parts.push("Ctrl");
  if (modifiers & MOD.ALT) parts.push("Alt");
  if (modifiers & MOD.SHIFT) parts.push("Shift");
  if (modifiers & MOD.META) parts.push("Win");
  return parts.join("+");
}

/** Renders a single key label. */
export function formatKey(key: KeyCode): string {
  return KEY_LABELS[key];
}

/** Renders a hotkey with platform-correct modifier symbols. */
export function formatHotkey(hk: Hotkey): string {
  const mac = isMac();
  const mods = formatModifiers(hk.modifiers, mac);
  const key = KEY_LABELS[hk.key];
  if (!mods) return key;
  return mac ? mods + key : `${mods}+${key}`;
}
