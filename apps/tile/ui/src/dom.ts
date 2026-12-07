// Element lookups shared by every screen. All screens live in the one
// index.html, so every lookup resolves on every screen.

/** Non-null `querySelector`, throwing at boot if the markup is wrong. */
function el<T extends HTMLElement>(selector: string): T {
  const node = document.querySelector<T>(selector);
  if (!node) throw new Error(`missing element: ${selector}`);
  return node;
}

export const dom = {
  app: el<HTMLElement>("#app"),
  about: el<HTMLElement>("#about"),
  aboutVersion: el<HTMLParagraphElement>("#about-version"),
  aboutCheckUpdate: el<HTMLButtonElement>("#about-check-update"),
  aboutUpdateStatus: el<HTMLParagraphElement>("#about-update-status"),
  github: el<HTMLButtonElement>("#github"),
  shortcutGroups: el<HTMLDivElement>("#shortcut-groups"),
  shortcutsStatus: el<HTMLSpanElement>("#shortcuts-status"),
  shortcutsStatusLed: el<HTMLSpanElement>("#shortcuts-status-led"),
  shortcutsStatusText: el<HTMLSpanElement>("#shortcuts-status-text"),
  hotkeyHookWarning: el<HTMLParagraphElement>("#hotkey-hook-warning"),
  hotkeyApplyError: el<HTMLParagraphElement>("#hotkey-apply-error"),
  bindingError: el<HTMLParagraphElement>("#binding-error"),
  cyclingError: el<HTMLParagraphElement>("#cycling-error"),
  gapsError: el<HTMLParagraphElement>("#gaps-error"),
  motionError: el<HTMLParagraphElement>("#motion-error"),
  launchError: el<HTMLParagraphElement>("#launch-error"),
  resetError: el<HTMLParagraphElement>("#reset-error"),
  gapUnit: el<HTMLSpanElement>("#gap-unit"),
  gapEdgesFieldset: el<HTMLFieldSetElement>("#gap-edges-fieldset"),
  gapWindow: el<HTMLInputElement>("#gap-window"),
  gapEdgeTop: el<HTMLInputElement>("#gap-edge-top"),
  gapEdgeBottom: el<HTMLInputElement>("#gap-edge-bottom"),
  gapEdgeLeft: el<HTMLInputElement>("#gap-edge-left"),
  gapEdgeRight: el<HTMLInputElement>("#gap-edge-right"),
  gapSkipTop: el<HTMLInputElement>("#gap-skip-top"),
  gapMainOnly: el<HTMLInputElement>("#gap-main-only"),
  cycleEnabled: el<HTMLInputElement>("#cycle-enabled"),
  cycleSizes: el<HTMLFieldSetElement>("#cycle-sizes"),
  cycleSizesGrid: el<HTMLDivElement>("#cycle-sizes-grid"),
  animate: el<HTMLInputElement>("#animate-moves"),
  animationDurationWrap: el<HTMLDivElement>("#animation-duration-wrap"),
  animationDuration: el<HTMLInputElement>("#animation-duration"),
  animationDurationValue: el<HTMLOutputElement>("#animation-duration-value"),
  launch: el<HTMLInputElement>("#launch-on-login"),
  launchLabel: el<HTMLSpanElement>("#launch-on-login-label"),
  settingsVersion: el<HTMLSpanElement>("#settings-version"),
  reset: el<HTMLButtonElement>("#reset"),
  resetStatus: el<HTMLParagraphElement>("#reset-status"),
  undoReset: el<HTMLButtonElement>("#undo-reset"),
  showWelcome: el<HTMLButtonElement>("#show-welcome"),
  permissionPanel: el<HTMLElement>("#permission-panel"),
  welcome: el<HTMLElement>("#welcome"),
  welcomeHome: el<HTMLSpanElement>("#welcome-home"),
  welcomeStage: el<HTMLDivElement>("#welcome-stage"),
  welcomeScreens: el<HTMLDivElement>("#welcome-screens"),
  welcomeGhost: el<HTMLDivElement>("#welcome-ghost"),
  welcomePane: el<HTMLDivElement>("#welcome-pane"),
  welcomeTrack: el<HTMLDivElement>("#welcome-track"),
  welcomeEnd: el<HTMLDivElement>("#welcome-end"),
  welcomeEndLine: el<HTMLParagraphElement>("#welcome-end-line"),
  welcomeLede: el<HTMLParagraphElement>("#welcome-lede"),
  welcomeEndAside: el<HTMLParagraphElement>("#welcome-end-aside"),
  welcomeDots: el<HTMLDivElement>("#welcome-dots"),
  welcomeSkip: el<HTMLButtonElement>("#welcome-skip"),
  welcomeSkipKey: el<HTMLSpanElement>("#welcome-skip-key"),
  welcomeProgress: el<HTMLParagraphElement>("#welcome-progress"),
  welcomeNote: el<HTMLParagraphElement>("#welcome-note"),
  welcomeDismiss: el<HTMLButtonElement>("#welcome-dismiss"),
  welcomeLaunch: el<HTMLInputElement>("#welcome-launch-on-login"),
  welcomeLaunchLabel: el<HTMLSpanElement>("#welcome-launch-on-login-label"),
  welcomeLaunchError: el<HTMLParagraphElement>("#welcome-launch-error"),
  grant: el<HTMLButtonElement>("#grant-permission"),
  openAccessibility: el<HTMLButtonElement>("#open-accessibility"),
  revealApp: el<HTMLButtonElement>("#reveal-app"),
  permissionPrompted: el<HTMLParagraphElement>("#permission-prompted"),
  permissionUnbundled: el<HTMLParagraphElement>("#permission-unbundled"),
  permissionStatus: el<HTMLParagraphElement>("#permission-status"),
  developmentPanel: el<HTMLElement>("#development-panel"),
  developmentLoginLabel: el<HTMLSpanElement>("#development-login-label"),
  developmentConfigDir: el<HTMLParagraphElement>("#development-config-dir"),
  recoveryPanel: el<HTMLElement>("#recovery-panel"),
  recoveryMessage: el<HTMLParagraphElement>("#recovery-message"),
  recoveryPath: el<HTMLParagraphElement>("#recovery-path"),
  recoveryOpenFolder: el<HTMLButtonElement>("#recovery-open-folder"),
  recoveryDismiss: el<HTMLButtonElement>("#recovery-dismiss"),
  recoveryStatus: el<HTMLParagraphElement>("#recovery-status"),
  launchDevelopmentNote: el<HTMLParagraphElement>("#launch-development-note"),
  updates: el<HTMLElement>("#updates"),
  updateVersion: el<HTMLParagraphElement>("#update-version"),
  updateStatusLed: el<HTMLSpanElement>("#update-status-led"),
  updateStatus: el<HTMLParagraphElement>("#update-status"),
  updateNotes: el<HTMLParagraphElement>("#update-notes"),
  updateProgress: el<HTMLProgressElement>("#update-progress"),
  updateProgressDetail: el<HTMLParagraphElement>("#update-progress-detail"),
  checkUpdate: el<HTMLButtonElement>("#check-update"),
  installUpdate: el<HTMLButtonElement>("#install-update"),
  updateConfirmation: el<HTMLDialogElement>("#update-confirmation"),
  updateConfirmationMessage: el<HTMLParagraphElement>(
    "#update-confirmation-message",
  ),
  confirmUpdate: el<HTMLButtonElement>("#confirm-update"),
  cancelUpdate: el<HTMLButtonElement>("#cancel-update"),
};

/** Hides every screen except `screen`, which becomes the whole window. */
export function showOnly(screen: HTMLElement, modifier: string): void {
  dom.app.classList.add(modifier);
  for (const child of dom.app.children) {
    if (child !== screen) (child as HTMLElement).hidden = true;
  }
  screen.hidden = false;
}
