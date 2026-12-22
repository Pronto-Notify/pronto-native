import { describe, it, expect, beforeEach } from "vitest";
import { createQueue, type NotificationQueue } from "../notifications";
import type { NotificationEvent } from "../notification-types";

function makeEvent(overrides: Partial<NotificationEvent> = {}): NotificationEvent {
  return {
    id: "test-1",
    kind: "pr_attention",
    title: "Test PR",
    body: "State changed",
    url: "https://github.com/org/repo/pull/1",
    pr_urls: ["https://github.com/org/repo/pull/1"],
    actions: [],
    auto_dismiss_ms: null,
    timestamp: Date.now(),
    ...overrides,
  };
}

describe("NotificationQueue", () => {
  let queue: NotificationQueue;

  beforeEach(() => {
    queue = createQueue({ durationSec: 5 });
  });

  describe("add", () => {
    it("adds a notification to the queue", () => {
      queue.add(makeEvent());
      expect(queue.getItems()).toHaveLength(1);
    });

    it("resolves null auto_dismiss_ms to default for kind", () => {
      queue.add(makeEvent({ auto_dismiss_ms: null, kind: "pr_attention" }));
      expect(queue.getItems()[0].autoDismissMs).toBe(5000);
    });

    it("uses explicit auto_dismiss_ms when provided", () => {
      queue.add(makeEvent({ auto_dismiss_ms: 10000 }));
      expect(queue.getItems()[0].autoDismissMs).toBe(10000);
    });

    it("uses user duration setting for configurable kinds", () => {
      const q = createQueue({ durationSec: 10 });
      q.add(makeEvent({ auto_dismiss_ms: null, kind: "pr_attention" }));
      expect(q.getItems()[0].autoDismissMs).toBe(10000);
    });

    it("ignores user duration setting for fixed kinds", () => {
      const q = createQueue({ durationSec: 10 });
      q.add(makeEvent({ auto_dismiss_ms: null, kind: "follow" }));
      expect(q.getItems()[0].autoDismissMs).toBe(3000);
    });

    it("uses user duration for workflow kinds", () => {
      const q = createQueue({ durationSec: 8 });
      q.add(makeEvent({ auto_dismiss_ms: null, kind: "workflow_success" }));
      expect(q.getItems()[0].autoDismissMs).toBe(8000);
    });

    it("version has auto_dismiss_ms of 0 (no auto-dismiss)", () => {
      queue.add(makeEvent({ auto_dismiss_ms: null, kind: "version" }));
      expect(queue.getItems()[0].autoDismissMs).toBe(0);
    });

    it("error has auto_dismiss_ms of 7000", () => {
      queue.add(makeEvent({ auto_dismiss_ms: null, kind: "error" }));
      expect(queue.getItems()[0].autoDismissMs).toBe(7000);
    });
  });

  describe("deduplication", () => {
    it("replaces existing notification with same PR URL", () => {
      queue.add(makeEvent({ id: "pr-1", url: "https://github.com/org/repo/pull/1", body: "old" }));
      queue.add(makeEvent({ id: "pr-1-v2", url: "https://github.com/org/repo/pull/1", body: "new" }));
      const items = queue.getItems();
      expect(items).toHaveLength(1);
      expect(items[0].body).toBe("new");
    });

    it("does not deduplicate different PR URLs", () => {
      queue.add(makeEvent({ id: "pr-1", url: "https://github.com/org/repo/pull/1" }));
      queue.add(makeEvent({ id: "pr-2", url: "https://github.com/org/repo/pull/2" }));
      expect(queue.getItems()).toHaveLength(2);
    });

    it("does not deduplicate non-PR notifications", () => {
      queue.add(makeEvent({ id: "err-1", kind: "error", url: null }));
      queue.add(makeEvent({ id: "err-2", kind: "error", url: null }));
      expect(queue.getItems()).toHaveLength(2);
    });

    it("does not deduplicate null URLs", () => {
      queue.add(makeEvent({ id: "v1", kind: "version", url: null }));
      queue.add(makeEvent({ id: "v2", kind: "version", url: null }));
      expect(queue.getItems()).toHaveLength(2);
    });
  });

  describe("coalescing", () => {
    it("coalesces 3+ pr_attention into summary", () => {
      queue.add(makeEvent({ id: "1", url: "https://github.com/a/b/pull/1" }));
      queue.add(makeEvent({ id: "2", url: "https://github.com/a/b/pull/2" }));
      queue.add(makeEvent({ id: "3", url: "https://github.com/a/b/pull/3" }));
      const display = queue.getDisplayItems();
      const summaries = display.filter((i) => i.isSummary);
      expect(summaries).toHaveLength(1);
      expect(summaries[0].title).toContain("3 PRs");
    });

    it("does not coalesce fewer than 3 pr_attention", () => {
      queue.add(makeEvent({ id: "1", url: "https://github.com/a/b/pull/1" }));
      queue.add(makeEvent({ id: "2", url: "https://github.com/a/b/pull/2" }));
      const display = queue.getDisplayItems();
      expect(display.every((i) => !i.isSummary)).toBe(true);
    });

    it("never coalesces non-PR notifications", () => {
      queue.add(makeEvent({ id: "1", kind: "error", url: null }));
      queue.add(makeEvent({ id: "2", kind: "error", url: null }));
      queue.add(makeEvent({ id: "3", kind: "error", url: null }));
      queue.add(makeEvent({ id: "4", kind: "error", url: null }));
      const display = queue.getDisplayItems();
      expect(display.every((i) => !i.isSummary)).toBe(true);
    });

    it("keeps non-PR items alongside summary", () => {
      queue.add(makeEvent({ id: "1", url: "https://github.com/a/b/pull/1" }));
      queue.add(makeEvent({ id: "2", url: "https://github.com/a/b/pull/2" }));
      queue.add(makeEvent({ id: "3", url: "https://github.com/a/b/pull/3" }));
      queue.add(makeEvent({ id: "v1", kind: "version", url: null }));
      const display = queue.getDisplayItems();
      expect(display).toHaveLength(2); // summary + version
    });

    it("summary contains all PR URLs", () => {
      queue.add(makeEvent({ id: "1", url: "https://github.com/a/b/pull/1", pr_urls: ["https://github.com/a/b/pull/1"] }));
      queue.add(makeEvent({ id: "2", url: "https://github.com/a/b/pull/2", pr_urls: ["https://github.com/a/b/pull/2"] }));
      queue.add(makeEvent({ id: "3", url: "https://github.com/a/b/pull/3", pr_urls: ["https://github.com/a/b/pull/3"] }));
      const display = queue.getDisplayItems();
      const summary = display.find((i) => i.isSummary)!;
      expect(summary.prUrls).toHaveLength(3);
    });
  });

  describe("dismiss", () => {
    it("removes item by id", () => {
      queue.add(makeEvent({ id: "pr-1" }));
      queue.dismiss("pr-1");
      expect(queue.getItems()).toHaveLength(0);
    });

    it("dissolves summary when count drops below 3", () => {
      queue.add(makeEvent({ id: "1", url: "https://github.com/a/b/pull/1" }));
      queue.add(makeEvent({ id: "2", url: "https://github.com/a/b/pull/2" }));
      queue.add(makeEvent({ id: "3", url: "https://github.com/a/b/pull/3" }));
      queue.dismiss("1");
      const display = queue.getDisplayItems();
      expect(display.every((i) => !i.isSummary)).toBe(true);
      expect(display).toHaveLength(2);
    });

    it("no-op for non-existent id", () => {
      queue.add(makeEvent({ id: "pr-1" }));
      queue.dismiss("nonexistent");
      expect(queue.getItems()).toHaveLength(1);
    });
  });

  describe("max queue size", () => {
    it("evicts oldest non-version when full", () => {
      for (let i = 0; i < 10; i++) {
        queue.add(makeEvent({ id: `pr-${i}`, url: `https://github.com/a/b/pull/${i}` }));
      }
      queue.add(makeEvent({ id: "pr-10", url: "https://github.com/a/b/pull/10" }));
      expect(queue.getItems().length).toBeLessThanOrEqual(10);
      expect(queue.getItems().find((i) => i.id === "pr-0")).toBeUndefined();
    });

    it("does not evict version notifications", () => {
      queue.add(makeEvent({ id: "ver-1", kind: "version", url: null }));
      for (let i = 1; i < 10; i++) {
        queue.add(makeEvent({ id: `pr-${i}`, kind: "pr_attention", url: `https://github.com/a/b/pull/${i}` }));
      }
      queue.add(makeEvent({ id: "pr-10", url: "https://github.com/a/b/pull/10" }));
      expect(queue.getItems().find((i) => i.id === "ver-1")).toBeDefined();
    });
  });

  describe("setDurationSec", () => {
    it("updates duration for future notifications", () => {
      queue.setDurationSec(10);
      queue.add(makeEvent({ auto_dismiss_ms: null, kind: "pr_attention" }));
      expect(queue.getItems()[0].autoDismissMs).toBe(10000);
    });
  });
});
