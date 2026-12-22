import { listen } from "@tauri-apps/api/event";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { NotificationEvent } from "./notification-types";
import type { NotificationStyle } from "./notification-renderer";
import { createQueue } from "./notifications";
import { renderNotifications } from "./notification-renderer";

/** Tauri commands that action buttons are allowed to invoke */
const ALLOWED_ACTIONS = new Set(["update_brew", "show_popup"]);

async function main(): Promise<void> {
  console.log("[notifications] window loaded, initializing...");

  const container = document.getElementById("notification-stack");
  if (!container) {
    console.error("[notifications] #notification-stack not found");
    return;
  }

  const settings = await invoke<{
    notification_style: string;
    notification_duration_sec: number;
  }>("get_settings");

  let style: NotificationStyle =
    settings.notification_style === "compact" ? "compact" : "glass";

  const queue = createQueue({ durationSec: settings.notification_duration_sec });

  // Timer state: tracks elapsed time properly across pause/resume
  const timers = new Map<string, number>();
  const paused = new Set<string>();
  const timerState = new Map<string, { startTime: number; durationMs: number; elapsedBeforePause: number }>();

  function startTimer(id: string, durationMs: number): void {
    if (durationMs <= 0) return;

    timerState.set(id, { startTime: Date.now(), durationMs, elapsedBeforePause: 0 });

    const tick = (): void => {
      const state = timerState.get(id);
      if (!state) return;

      if (paused.has(id)) {
        timers.set(id, requestAnimationFrame(tick));
        return;
      }

      const elapsed = state.elapsedBeforePause + (Date.now() - state.startTime);
      const remaining = Math.max(0, state.durationMs - elapsed);
      const progress = remaining / state.durationMs;

      queue.updateProgress(id, progress);

      if (remaining <= 0) {
        dismissNotification(id);
      } else {
        timers.set(id, requestAnimationFrame(tick));
        render();
      }
    };
    timers.set(id, requestAnimationFrame(tick));
  }

  function pauseTimer(id: string): void {
    paused.add(id);
    const state = timerState.get(id);
    if (state) {
      // Capture elapsed time so far
      const elapsed = state.elapsedBeforePause + (Date.now() - state.startTime);
      timerState.set(id, { ...state, elapsedBeforePause: elapsed });
    }
  }

  function resumeTimer(id: string): void {
    paused.delete(id);
    const state = timerState.get(id);
    if (state) {
      // Reset startTime so elapsed calculation is correct
      timerState.set(id, { ...state, startTime: Date.now() });
    }
  }

  function stopTimer(id: string): void {
    const timer = timers.get(id);
    if (timer !== undefined) {
      cancelAnimationFrame(timer);
      timers.delete(id);
    }
    timerState.delete(id);
  }

  function dismissNotification(id: string): void {
    stopTimer(id);
    paused.delete(id);
    queue.dismiss(id);
    render();

    if (queue.getItems().length === 0) {
      invoke("hide_notifications", {});
    }
  }

  function render(): void {
    renderNotifications(container!, queue.getDisplayItems(), style, {
      onDismiss: dismissNotification,
      onClick(item) {
        if (item.url) {
          openUrl(item.url);
        } else {
          invoke("show_popup", {});
        }
        dismissNotification(item.id);
      },
      onAction(item, action) {
        if (action === "dismiss") {
          dismissNotification(item.id);
        } else if (action === "open_url" && item.url) {
          openUrl(item.url);
          dismissNotification(item.id);
        } else if (ALLOWED_ACTIONS.has(action)) {
          invoke(action, {}).catch(console.error);
        }
      },
      onHover(id) {
        pauseTimer(id);
      },
      onLeave(id) {
        resumeTimer(id);
      },
    });
  }

  console.log("[notifications] listening for events...");

  await listen<NotificationEvent>("notification", (event) => {
    console.log("[notifications] received:", event.payload.kind, event.payload.title);
    queue.add(event.payload);
    render();
    invoke("show_notifications", {});

    const item = queue.getItems().find((i) => i.id === event.payload.id);
    if (item && item.autoDismissMs > 0) {
      startTimer(item.id, item.autoDismissMs);
    }
  });

  await listen<{ notification_style: string; notification_duration_sec: number }>(
    "settings-changed",
    (event) => {
      style = event.payload.notification_style === "compact" ? "compact" : "glass";
      queue.setDurationSec(event.payload.notification_duration_sec);
      render();
    },
  );

  await listen("prs-updated", () => {
    render();
  });
}

document.addEventListener("DOMContentLoaded", main);
