import { describe, it, expect, vi, beforeEach, afterEach } from "vitest";
import {
  renderNotify,
  CLICK_SLOP_PX,
  DISMISS_DISTANCE_PX,
  DISMISS_ANIM_MS,
  WHEEL_DISMISS_PX,
} from "../notify-view";
import type { NotifyData } from "../types";

const data: NotifyData = {
  kind: "attention",
  title: "PR needs attention",
  message: "octocat/hello-world#42 — 2 review comments",
};

function setup(overrides: Partial<NotifyData> = {}) {
  const root = document.createElement("div");
  document.body.appendChild(root);
  const actions = { click: vi.fn(), dismiss: vi.fn() };
  renderNotify(root, { ...data, ...overrides }, actions);
  const popup = root.querySelector<HTMLElement>(".notify-popup")!;
  return { root, actions, popup };
}

function pointer(el: Element, type: string, x: number, y = 0) {
  el.dispatchEvent(
    new PointerEvent(type, { clientX: x, clientY: y, pointerId: 1, bubbles: true, button: 0 }),
  );
}

function drag(el: Element, dx: number, dy = 0) {
  pointer(el, "pointerdown", 100, 40);
  pointer(el, "pointermove", 100 + dx / 2, 40 + dy / 2);
  pointer(el, "pointermove", 100 + dx, 40 + dy);
  pointer(el, "pointerup", 100 + dx, 40 + dy);
}

beforeEach(() => {
  vi.useFakeTimers();
  document.body.innerHTML = "";
});

afterEach(() => {
  vi.useRealTimers();
});

describe("renderNotify: content", () => {
  it("renders title and message as plain text, never as HTML", () => {
    const evil = '<img src=x onerror="alert(1)">';
    const { root } = setup({ title: evil, message: `</div>${evil}` });
    expect(root.querySelector("img")).toBeNull();
    expect(root.querySelector(".notify-title")!.textContent).toBe(evil);
    expect(root.querySelector(".notify-message")!.textContent).toBe(`</div>${evil}`);
  });

  it("styles the banner by kind, ignoring anything that is not a plain kind name", () => {
    expect(setup({ kind: "error" }).popup.classList.contains("notify-error")).toBe(true);
    const { popup } = setup({ kind: 'x" onclick="alert(1)' });
    expect(popup.getAttribute("onclick")).toBeNull();
    expect([...popup.classList]).toEqual(["notify-popup"]);
  });

  it("replaces the previous banner when rendered again", () => {
    const { root, actions } = setup();
    renderNotify(root, { ...data, title: "Second" }, actions);
    expect(root.querySelectorAll(".notify-popup")).toHaveLength(1);
    expect(root.querySelector(".notify-title")!.textContent).toBe("Second");
  });
});

describe("renderNotify: click to open", () => {
  it("a press without movement is a click", () => {
    const { actions, popup } = setup();
    drag(popup, CLICK_SLOP_PX - 1);
    expect(actions.click).toHaveBeenCalledTimes(1);
    expect(actions.dismiss).not.toHaveBeenCalled();
  });

  it("the ✕ dismisses without counting as a click on the banner", () => {
    const { actions, root } = setup();
    const close = root.querySelector<HTMLButtonElement>(".notify-dismiss")!;
    pointer(close, "pointerdown", 320, 40);
    pointer(close, "pointerup", 320, 40);
    close.click();
    expect(actions.dismiss).toHaveBeenCalledTimes(1);
    expect(actions.click).not.toHaveBeenCalled();
  });
});

describe("renderNotify: swipe to dismiss", () => {
  it("a drag past the threshold slides the banner off, then dismisses", () => {
    const { actions, popup } = setup();
    drag(popup, DISMISS_DISTANCE_PX + 20);
    expect(actions.click).not.toHaveBeenCalled();
    expect(actions.dismiss).not.toHaveBeenCalled();
    expect(popup.style.transform).toMatch(/translateX\(\d+px\)/);
    vi.advanceTimersByTime(DISMISS_ANIM_MS);
    expect(actions.dismiss).toHaveBeenCalledTimes(1);
  });

  it("works in either direction", () => {
    const { actions, popup } = setup();
    drag(popup, -(DISMISS_DISTANCE_PX + 20));
    vi.advanceTimersByTime(DISMISS_ANIM_MS);
    expect(actions.dismiss).toHaveBeenCalledTimes(1);
  });

  it("follows the pointer while dragging", () => {
    const { popup } = setup();
    pointer(popup, "pointerdown", 100, 40);
    pointer(popup, "pointermove", 140, 40);
    expect(popup.style.transform).toBe("translateX(40px)");
  });

  it("a short drag springs back and does nothing", () => {
    const { actions, popup } = setup();
    drag(popup, DISMISS_DISTANCE_PX - 20);
    vi.advanceTimersByTime(DISMISS_ANIM_MS * 2);
    expect(actions.click).not.toHaveBeenCalled();
    expect(actions.dismiss).not.toHaveBeenCalled();
    expect(popup.style.transform).toBe("");
  });

  it("a cancelled pointer springs back", () => {
    const { actions, popup } = setup();
    pointer(popup, "pointerdown", 100, 40);
    pointer(popup, "pointermove", 200, 40);
    pointer(popup, "pointercancel", 200, 40);
    expect(popup.style.transform).toBe("");
    expect(actions.dismiss).not.toHaveBeenCalled();
  });

  it("a two-finger horizontal trackpad swipe dismisses", () => {
    const { actions, popup } = setup();
    for (let i = 0; i < 4; i++) {
      popup.dispatchEvent(new WheelEvent("wheel", { deltaX: WHEEL_DISMISS_PX / 3, bubbles: true }));
    }
    vi.advanceTimersByTime(DISMISS_ANIM_MS);
    expect(actions.dismiss).toHaveBeenCalledTimes(1);
  });

  it("ignores vertical wheel scrolling", () => {
    const { actions, popup } = setup();
    for (let i = 0; i < 6; i++) {
      popup.dispatchEvent(new WheelEvent("wheel", { deltaY: 40, bubbles: true }));
    }
    vi.advanceTimersByTime(DISMISS_ANIM_MS);
    expect(actions.dismiss).not.toHaveBeenCalled();
  });

  it("dismisses only once even if gestures overlap", () => {
    const { actions, popup } = setup();
    drag(popup, DISMISS_DISTANCE_PX + 20);
    popup.dispatchEvent(new WheelEvent("wheel", { deltaX: WHEEL_DISMISS_PX * 2, bubbles: true }));
    vi.advanceTimersByTime(DISMISS_ANIM_MS * 2);
    expect(actions.dismiss).toHaveBeenCalledTimes(1);
  });
});

