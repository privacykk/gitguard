import type { MessageSchema } from "../zh-CN";

const settings = {
  title: "Settings",
  subtitle:
    "Application-level preferences: interface language, confirmation timeout and shortcuts.",
  backHint: "Press Esc or choose Back to return to the previous page.",
  languageTitle: "Interface language",
  languageHint:
    "Takes effect immediately and is remembered; the native menu follows.",
  behaviorTitle: "Confirmation behavior",
  timeoutLabel: "Confirmation timeout (seconds)",
  timeoutHint:
    "1–3600 seconds; both terminal and desktop confirmation use this limit.",
  timeoutSave: "Save",
  timeoutSaved: "Saved",
  shortcutsTitle: "Keyboard shortcuts",
  shortcutSettings: "Open settings",
  shortcutClose: "Close settings",
  shortcutConfirm:
    "Confirming a push always requires typing yes; there is no shortcut",
  configTitle: "Configuration file",
  configPathLabel: "Path",
  configPathHint:
    "Read-only. Change settings through the UI; GitGuard never overwrites a configuration file it cannot read.",
  aboutTitle: "About",
  aboutBody:
    "GitGuard is a local-first Git push protection tool. This is the push confirmation MVP and supports macOS / Linux only.",
} satisfies MessageSchema["settings"];

export default settings;
