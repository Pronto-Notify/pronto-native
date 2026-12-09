import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { UpdateStatus } from "./types";

// Mirrors `updater::RELEASES_URL` in Rust — manual fallback when an
// in-place install fails (e.g. the app is running from the mounted DMG).
export const RELEASES_URL = "https://github.com/pronto-notify/pronto-native/releases/latest";

export type UpdateAction = "check" | "install" | "download" | "none";

export interface UpdateDescription {
  message: string;
  action: UpdateAction;
}

/** User-facing text + next action for an update status. */
export function describeUpdate(status: UpdateStatus): UpdateDescription {
  const latest = status.latest_version;
  switch (status.phase) {
    case "up_to_date":
      return { message: `Pronto ${status.current_version} is up to date`, action: "check" };
    case "available":
      return {
        message: `Pronto ${latest} is available (you have ${status.current_version})`,
        action: "install",
      };
    case "installing":
      return { message: `Installing Pronto ${latest}…`, action: "none" };
    case "failed":
      return latest
        ? { message: `Couldn't install ${latest} automatically`, action: "download" }
        : { message: "Couldn't check for updates", action: "check" };
  }
}

function indicatorEl(): HTMLElement | null {
  return document.getElementById("update-indicator");
}

/** Footer indicator: visible only when there is something the user can do. */
export function renderUpdateIndicator(status: UpdateStatus | null): void {
  const el = indicatorEl();
  if (!el) return;
  const { action } = status ? describeUpdate(status) : { action: "none" as UpdateAction };
  const latest = status?.latest_version;

  if (action === "install" || action === "download") {
    el.textContent = action === "install" ? `↑ ${latest}` : `↓ Download ${latest}`;
    el.title = status ? describeUpdate(status).message : "";
    el.style.display = "";
    el.style.pointerEvents = "auto";
    el.classList.remove("updating");
    el.onclick = (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (action === "download") {
        openUrl(RELEASES_URL).catch((err) => console.error("Failed to open releases page:", err));
        return;
      }
      const label = el.textContent;
      el.textContent = "Updating…";
      el.classList.add("updating");
      el.style.pointerEvents = "none";
      invoke("install_update").catch((err) => {
        // Rust usually emits a `failed` status that re-renders this; restore
        // anyway for rejections that publish nothing (e.g. dev builds).
        console.error("Update install failed:", err);
        el.textContent = label;
        el.classList.remove("updating");
        el.style.pointerEvents = "auto";
      });
    };
    return;
  }

  el.style.display = "none";
  el.onclick = null;
}

/** Load the last known status and follow live changes from the Rust loop. */
export async function initUpdateIndicator(): Promise<void> {
  invoke<UpdateStatus | null>("get_update_status")
    .then(renderUpdateIndicator)
    .catch((err) => console.error("Failed to load update status:", err));
  await listen<UpdateStatus>("update-status", (event) => renderUpdateIndicator(event.payload));
}

/** Settings → Updates markup. */
export function updatesSettingsHtml(autoUpdateEnabled: boolean): string {
  return `
    <div class="settings-section">
      <div class="settings-section-title">Updates</div>
      <div class="settings-group">
        <label class="settings-label">
          <div>
            <span>Install updates automatically</span>
            <div class="settings-hint">Pronto updates itself in the background and restarts while the popup is closed</div>
          </div>
          <input type="checkbox" id="setting-auto-update" class="settings-toggle"${autoUpdateEnabled ? " checked" : ""} />
        </label>
      </div>
      <div class="settings-group" style="margin-top: 12px;">
        <label class="settings-label">
          <div>
            <span>Check now</span>
            <div class="settings-hint" id="update-check-result">Pronto checks every few hours</div>
          </div>
          <button id="btn-check-update" class="settings-action-btn">Check</button>
        </label>
      </div>
    </div>
  `;
}

const BUTTON_LABEL: Record<UpdateAction, string> = {
  check: "Check",
  install: "Install & restart",
  download: "Download",
  none: "Installing…",
};

/** Wire Settings → Updates. `onToggle` persists the auto-install setting. */
export function bindUpdatesSettings(onToggle: (enabled: boolean) => void): void {
  document.getElementById("setting-auto-update")?.addEventListener("change", (e) => {
    onToggle((e.target as HTMLInputElement).checked);
  });

  const btn = document.getElementById("btn-check-update") as HTMLButtonElement | null;
  const result = document.getElementById("update-check-result");
  if (!btn || !result) return;

  const show = (status: UpdateStatus) => {
    const { message, action } = describeUpdate(status);
    result.textContent = message;
    btn.textContent = BUTTON_LABEL[action];
    btn.dataset.action = action;
    btn.disabled = action === "none";
  };

  btn.addEventListener("click", async () => {
    const action = (btn.dataset.action as UpdateAction | undefined) ?? "check";
    if (action === "download") {
      openUrl(RELEASES_URL).catch((err) => console.error("Failed to open releases page:", err));
      return;
    }
    if (action === "install") {
      btn.disabled = true;
      btn.textContent = BUTTON_LABEL.none;
      invoke("install_update").catch((err) => {
        result.textContent = `Couldn't install the update: ${err}`;
        btn.textContent = BUTTON_LABEL.download;
        btn.dataset.action = "download";
        btn.disabled = false;
      });
      return;
    }
    btn.disabled = true;
    btn.textContent = "Checking…";
    result.textContent = "Checking for updates…";
    try {
      show(await invoke<UpdateStatus>("check_update_now"));
    } catch (err) {
      console.error("Update check failed:", err);
      result.textContent = "Couldn't check for updates";
      btn.textContent = BUTTON_LABEL.check;
      btn.disabled = false;
    }
  });
}
