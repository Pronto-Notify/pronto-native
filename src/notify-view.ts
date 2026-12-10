/**
 * The custom notification banner (the `notify` window).
 *
 * Content is always rendered as text: titles and messages include PR titles,
 * which anyone can write, and this webview can call Tauri commands.
 *
 * Gestures:
 * - a press with (almost) no movement is a click → `actions.click()`. Rust
 *   decides what a click does (open the PR, open the popup, or just close).
 * - dragging the banner sideways past DISMISS_DISTANCE_PX, or a two-finger
 *   horizontal trackpad swipe, slides it off and then `actions.dismiss()`.
 *   A shorter drag springs back.
 * - ✕ dismisses.
 */
import type { NotifyData } from "./types";

/** Movement (px) below which a press still counts as a click. */
export const CLICK_SLOP_PX = 5;
/** Horizontal drag (px) that dismisses the 340px-wide banner. */
export const DISMISS_DISTANCE_PX = 80;
/** Accumulated horizontal wheel delta (px) that dismisses (trackpad swipe). */
export const WHEEL_DISMISS_PX = 120;
/** Length of the slide-off animation before the window is closed. */
export const DISMISS_ANIM_MS = 180;
/** Wheel events further apart than this (ms) start a new swipe. */
const WHEEL_GESTURE_GAP_MS = 200;
/** How far off screen the banner slides when dismissed. */
const SLIDE_OFF_PX = 400;

export interface NotifyActions {
  click: () => void;
  dismiss: () => void;
}

const KIND_PATTERN = /^[a-z_]+$/;

function buildBanner(data: NotifyData): {
  popup: HTMLElement;
  close: HTMLButtonElement;
} {
  const popup = document.createElement("div");
  popup.classList.add("notify-popup");
  if (KIND_PATTERN.test(data.kind)) popup.classList.add(`notify-${data.kind}`);

  const content = document.createElement("div");
  content.className = "notify-content";
  const title = document.createElement("div");
  title.className = "notify-title";
  title.textContent = data.title;
  const message = document.createElement("div");
  message.className = "notify-message";
  message.textContent = data.message;
  content.append(title, message);

  const close = document.createElement("button");
  close.className = "notify-dismiss";
  close.type = "button";
  close.setAttribute("aria-label", "Dismiss");
  close.textContent = "✕";

  popup.append(content, close);
  return { popup, close };
}

/** Render (or re-render) the banner into `root` and wire its gestures. */
export function renderNotify(
  root: HTMLElement,
  data: NotifyData,
  actions: NotifyActions,
): void {
  const { popup, close } = buildBanner(data);
  root.replaceChildren(popup);
  attachGestures(popup, close, actions);
}

function attachGestures(
  popup: HTMLElement,
  close: HTMLButtonElement,
  actions: NotifyActions,
): void {
  let dismissed = false;
  let drag: { id: number; startX: number; startY: number; dx: number; moved: boolean } | null =
    null;
  let wheel = { total: 0, lastAt: -Infinity };

  const setOffset = (dx: number, animate: boolean) => {
    popup.style.transition = animate
      ? `transform ${DISMISS_ANIM_MS}ms ease-out, opacity ${DISMISS_ANIM_MS}ms ease-out`
      : "none";
    popup.style.transform = dx === 0 ? "" : `translateX(${dx}px)`;
  };

  const slideOff = (direction: number) => {
    if (dismissed) return;
    dismissed = true;
    drag = null;
    setOffset(direction < 0 ? -SLIDE_OFF_PX : SLIDE_OFF_PX, true);
    popup.style.opacity = "0";
    setTimeout(actions.dismiss, DISMISS_ANIM_MS);
  };

  close.addEventListener("pointerdown", (e) => e.stopPropagation());
  close.addEventListener("pointerup", (e) => e.stopPropagation());
  close.addEventListener("click", (e) => {
    e.stopPropagation();
    if (dismissed) return;
    dismissed = true;
    actions.dismiss();
  });

  popup.addEventListener("pointerdown", (e) => {
    if (dismissed || e.button !== 0) return;
    drag = { id: e.pointerId, startX: e.clientX, startY: e.clientY, dx: 0, moved: false };
    popup.setPointerCapture?.(e.pointerId);
  });

  popup.addEventListener("pointermove", (e) => {
    if (!drag || e.pointerId !== drag.id) return;
    const dx = e.clientX - drag.startX;
    const dy = e.clientY - drag.startY;
    if (!drag.moved && Math.hypot(dx, dy) < CLICK_SLOP_PX) return;
    drag = { ...drag, dx, moved: true };
    setOffset(dx, false);
  });

  popup.addEventListener("pointerup", (e) => {
    if (!drag || e.pointerId !== drag.id) return;
    const { dx, moved } = drag;
    drag = null;
    if (!moved) {
      dismissed = true;
      actions.click();
    } else if (Math.abs(dx) >= DISMISS_DISTANCE_PX) {
      slideOff(dx);
    } else {
      setOffset(0, true);
    }
  });

  popup.addEventListener("pointercancel", () => {
    if (!drag) return;
    drag = null;
    setOffset(0, true);
  });

  popup.addEventListener(
    "wheel",
    (e) => {
      if (dismissed || Math.abs(e.deltaX) <= Math.abs(e.deltaY)) return;
      e.preventDefault();
      const now = performance.now();
      const total = now - wheel.lastAt > WHEEL_GESTURE_GAP_MS ? e.deltaX : wheel.total + e.deltaX;
      wheel = { total, lastAt: now };
      if (Math.abs(total) >= WHEEL_DISMISS_PX) slideOff(total);
    },
    { passive: false },
  );
}
