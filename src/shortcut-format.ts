// Display formatting for global shortcuts.
//
// Global shortcuts are stored as Tauri accelerator strings ("Super+Ctrl+P"),
// which is what the Rust side parses (`parse_shortcut_string` in lib.rs). That
// stored form must not change; this module only turns it into the Mac
// convention for display ("⌃⌘P").

type Modifier = "Ctrl" | "Alt" | "Shift" | "Super";

// Apple's canonical modifier order: Control, Option, Shift, Command.
const MODIFIER_GLYPHS: ReadonlyArray<readonly [Modifier, string]> = [
  ["Ctrl", "⌃"],
  ["Alt", "⌥"],
  ["Shift", "⇧"],
  ["Super", "⌘"],
];

const KEY_GLYPHS: Readonly<Record<string, string>> = {
  ENTER: "↩",
  SPACE: "Space",
};

const EMPTY_SHORTCUT = "—";

export function formatGlobalShortcut(accelerator: string | undefined): string {
  if (!accelerator) return EMPTY_SHORTCUT;

  const parts = accelerator.split("+");
  const modifiers = new Set(parts.slice(0, -1));
  const key = parts[parts.length - 1].toUpperCase();

  const glyphs = MODIFIER_GLYPHS.filter(([name]) => modifiers.has(name))
    .map(([, glyph]) => glyph)
    .join("");

  return glyphs + (KEY_GLYPHS[key] ?? key);
}
