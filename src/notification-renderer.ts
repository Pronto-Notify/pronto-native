import type { NotificationItem } from "./notification-types";
import { KIND_STYLES } from "./notification-styles";

export type NotificationStyle = "glass" | "compact";

export interface RendererCallbacks {
  onDismiss(id: string): void;
  onClick(item: NotificationItem): void;
  onAction(item: NotificationItem, action: string): void;
  onHover(id: string): void;
  onLeave(id: string): void;
}

function formatTime(timestamp: number): string {
  const diff = Math.floor((Date.now() - timestamp) / 1000);
  if (diff < 5) return "now";
  if (diff < 60) return `${diff}s`;
  if (diff < 3600) return `${Math.floor(diff / 60)}m`;
  return `${Math.floor(diff / 3600)}h`;
}

function renderCard(
  item: NotificationItem,
  style: NotificationStyle,
  callbacks: RendererCallbacks,
): HTMLElement {
  const kindStyle = KIND_STYLES[item.kind];
  const effectiveStyle = item.styleOverride ?? style;
  const card = document.createElement("div");
  card.className = `notification-card ${effectiveStyle} ${kindStyle.cssClass} entering`;
  card.dataset.id = item.id;

  // Swipe gesture state
  let startX = 0;
  let currentX = 0;
  let swiping = false;

  card.addEventListener("pointerdown", (e) => {
    startX = e.clientX;
    currentX = 0;
    swiping = true;
    card.style.transition = "none"; // disable transition while dragging
    card.setPointerCapture(e.pointerId);
  });

  card.addEventListener("pointermove", (e) => {
    if (!swiping) return;
    currentX = e.clientX - startX;
    if (currentX > 0) {
      // Slight resistance curve for natural feel
      const dampened = Math.pow(currentX, 0.85);
      card.style.transform = `translateX(${dampened}px)`;
      card.style.opacity = `${Math.max(0.2, 1 - currentX / 250)}`;
    }
  });

  card.addEventListener("pointerup", (e) => {
    if (!swiping) return;
    swiping = false;
    card.releasePointerCapture(e.pointerId);
    // Re-enable smooth transitions
    card.style.transition = "transform 0.3s cubic-bezier(0.2, 0.9, 0.3, 1), opacity 0.3s ease";
    if (currentX > 80) {
      // Slide out completely then dismiss
      card.style.transform = "translateX(120%)";
      card.style.opacity = "0";
      card.addEventListener("transitionend", () => {
        callbacks.onDismiss(item.id);
      }, { once: true });
    } else {
      // Snap back smoothly
      card.style.transform = "";
      card.style.opacity = "";
    }
  });

  card.addEventListener("click", (e) => {
    if (currentX > 10) return;
    const target = e.target as HTMLElement;
    if (target.closest(".notif-dismiss")) return;
    if (target.closest(".notif-actions button")) return;
    callbacks.onClick(item);
  });

  card.addEventListener("mouseenter", () => callbacks.onHover(item.id));
  card.addEventListener("mouseleave", () => callbacks.onLeave(item.id));

  // Icon
  const icon = document.createElement("div");
  icon.className = `notif-icon ${kindStyle.cssClass}`;
  icon.textContent = item.isSummary ? String(item.prUrls.length) : kindStyle.icon;
  card.appendChild(icon);

  // Body
  const body = document.createElement("div");
  body.className = "notif-body";

  const title = document.createElement("div");
  title.className = "notif-title";
  title.textContent = item.title;
  body.appendChild(title);

  const message = document.createElement("div");
  message.className = "notif-message";
  message.textContent = item.body;
  body.appendChild(message);

  if (item.actions.length > 0) {
    const actions = document.createElement("div");
    actions.className = "notif-actions";
    item.actions.forEach((action, i) => {
      const btn = document.createElement("button");
      btn.textContent = action.label;
      if (i === 0) btn.className = "primary";
      btn.addEventListener("click", (e) => {
        e.stopPropagation();
        callbacks.onAction(item, action.action);
      });
      actions.appendChild(btn);
    });
    body.appendChild(actions);
  }

  card.appendChild(body);

  // Time + Dismiss (inline, vertically aligned)
  const trailing = document.createElement("div");
  trailing.className = "notif-trailing";

  const time = document.createElement("div");
  time.className = "notif-time";
  time.textContent = formatTime(item.timestamp);
  trailing.appendChild(time);

  const dismiss = document.createElement("button");
  dismiss.className = "notif-dismiss";
  dismiss.textContent = "\u2715";
  dismiss.addEventListener("click", (e) => {
    e.stopPropagation();
    callbacks.onDismiss(item.id);
  });
  trailing.appendChild(dismiss);

  card.appendChild(trailing);

  // Progress bar
  if (item.autoDismissMs > 0) {
    const progress = document.createElement("div");
    progress.className = `notif-progress ${kindStyle.cssClass}`;
    progress.style.width = `${item.progress * 100}%`;
    card.appendChild(progress);
  }

  card.addEventListener("animationend", () => {
    card.classList.remove("entering");
  }, { once: true });

  return card;
}

export function renderNotifications(
  container: HTMLElement,
  items: readonly NotificationItem[],
  style: NotificationStyle,
  callbacks: RendererCallbacks,
): void {
  const existingIds = new Set(
    Array.from(container.children).map((el) => (el as HTMLElement).dataset.id),
  );
  const newIds = new Set(items.map((i) => i.id));

  for (const child of Array.from(container.children)) {
    const el = child as HTMLElement;
    const id = el.dataset.id;
    if (id && !newIds.has(id) && !el.classList.contains("exiting")) {
      el.classList.add("exiting");
      el.addEventListener("animationend", () => el.remove(), { once: true });
    }
  }

  for (const item of items) {
    const existing = container.querySelector(`[data-id="${item.id}"]`) as HTMLElement | null;
    if (existing && !existing.classList.contains("exiting")) {
      const progressEl = existing.querySelector(".notif-progress") as HTMLElement | null;
      if (progressEl) {
        progressEl.style.width = `${item.progress * 100}%`;
      }
      const timeEl = existing.querySelector(".notif-time") as HTMLElement | null;
      if (timeEl) {
        timeEl.textContent = formatTime(item.timestamp);
      }
    } else if (!existingIds.has(item.id)) {
      const card = renderCard(item, style, callbacks);
      container.appendChild(card);
    }
  }
}
