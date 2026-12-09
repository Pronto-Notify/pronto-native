import { describe, it, expect, vi, beforeEach } from "vitest";
import type { UpdateStatus } from "../types";

const { mockInvoke, mockOpenUrl } = vi.hoisted(() => ({
  mockInvoke: vi.fn(),
  mockOpenUrl: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke: mockInvoke }));
vi.mock("@tauri-apps/plugin-opener", () => ({ openUrl: mockOpenUrl }));

import { describeUpdate, renderUpdateIndicator, RELEASES_URL } from "../updates";

function status(overrides: Partial<UpdateStatus> = {}): UpdateStatus {
  return {
    phase: "up_to_date",
    current_version: "0.12.0",
    latest_version: null,
    error: null,
    checked_at: "2026-12-09T00:00:00Z",
    ...overrides,
  };
}

describe("describeUpdate", () => {
  it("reports up to date", () => {
    expect(describeUpdate(status())).toEqual({ message: "Pronto 0.12.0 is up to date", action: "check" });
  });

  it("offers install when a version is available", () => {
    expect(describeUpdate(status({ phase: "available", latest_version: "0.13.0" }))).toEqual({
      message: "Pronto 0.13.0 is available (you have 0.12.0)",
      action: "install",
    });
  });

  it("shows progress while installing", () => {
    expect(describeUpdate(status({ phase: "installing", latest_version: "0.13.0" }))).toEqual({
      message: "Installing Pronto 0.13.0…",
      action: "none",
    });
  });

  it("falls back to manual download when install failed for a known version", () => {
    expect(
      describeUpdate(status({ phase: "failed", latest_version: "0.13.0", error: "permission denied" })),
    ).toEqual({ message: "Couldn't install 0.13.0 automatically", action: "download" });
  });

  it("lets the user retry when the check itself failed", () => {
    expect(describeUpdate(status({ phase: "failed", error: "offline" }))).toEqual({
      message: "Couldn't check for updates",
      action: "check",
    });
  });
});

describe("renderUpdateIndicator", () => {
  beforeEach(() => {
    document.body.innerHTML = '<span id="update-indicator" style="display:none"></span>';
    mockInvoke.mockReset();
    mockOpenUrl.mockReset();
    mockOpenUrl.mockResolvedValue(undefined);
  });

  const indicator = () => document.getElementById("update-indicator") as HTMLElement;

  it("stays hidden with no status or when up to date", () => {
    renderUpdateIndicator(null);
    expect(indicator().style.display).toBe("none");
    renderUpdateIndicator(status());
    expect(indicator().style.display).toBe("none");
  });

  it("shows the new version and installs on click", () => {
    mockInvoke.mockResolvedValue(undefined);
    renderUpdateIndicator(status({ phase: "available", latest_version: "0.13.0" }));
    expect(indicator().style.display).toBe("");
    expect(indicator().textContent).toBe("↑ 0.13.0");

    indicator().click();
    expect(mockInvoke).toHaveBeenCalledWith("install_update");
    expect(indicator().textContent).toBe("Updating…");
  });

  it("restores the indicator when the install command is rejected", async () => {
    mockInvoke.mockRejectedValue("not in dev builds");
    renderUpdateIndicator(status({ phase: "available", latest_version: "0.13.0" }));
    indicator().click();
    await vi.waitFor(() => {
      expect(indicator().textContent).toBe("↑ 0.13.0");
      expect(indicator().classList.contains("updating")).toBe(false);
      expect(indicator().style.pointerEvents).toBe("auto");
    });
  });

  it("opens the releases page when an install failed", () => {
    renderUpdateIndicator(status({ phase: "failed", latest_version: "0.13.0", error: "denied" }));
    expect(indicator().textContent).toBe("↓ Download 0.13.0");

    indicator().click();
    expect(mockOpenUrl).toHaveBeenCalledWith(RELEASES_URL);
    expect(mockInvoke).not.toHaveBeenCalled();
  });

  it("stays hidden when only the check failed", () => {
    renderUpdateIndicator(status({ phase: "failed", error: "offline" }));
    expect(indicator().style.display).toBe("none");
  });
});
