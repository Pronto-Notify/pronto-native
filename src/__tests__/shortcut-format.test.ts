import { describe, it, expect } from "vitest";
import { formatGlobalShortcut } from "../shortcut-format";

describe("formatGlobalShortcut", () => {
  it("renders the default toggle shortcut with Mac modifier glyphs", () => {
    expect(formatGlobalShortcut("Super+Ctrl+P")).toBe("⌃⌘P");
  });

  it("orders modifiers the Mac way (⌃⌥⇧⌘) whatever the stored order", () => {
    expect(formatGlobalShortcut("Super+Shift+Alt+Ctrl+K")).toBe("⌃⌥⇧⌘K");
    expect(formatGlobalShortcut("Ctrl+Super+R")).toBe("⌃⌘R");
  });

  it("uppercases a single-letter key", () => {
    expect(formatGlobalShortcut("Super+l")).toBe("⌘L");
  });

  it("shows Space as a word and Enter as the return glyph", () => {
    expect(formatGlobalShortcut("Super+Space")).toBe("⌘Space");
    expect(formatGlobalShortcut("Ctrl+Enter")).toBe("⌃↩");
  });

  it("returns a dash for an empty or missing shortcut", () => {
    expect(formatGlobalShortcut("")).toBe("—");
    expect(formatGlobalShortcut(undefined)).toBe("—");
  });
});
