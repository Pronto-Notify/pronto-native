import type {
  NotificationEvent,
  NotificationItem,
  NotificationKind,
} from "./notification-types";
import {
  DEFAULT_TIMEOUTS,
  CONFIGURABLE_TIMEOUT_KINDS,
  MAX_QUEUE_SIZE,
  COALESCE_THRESHOLD,
} from "./notification-types";

export interface QueueConfig {
  readonly durationSec: number;
}

export interface NotificationQueue {
  add(event: NotificationEvent): void;
  dismiss(id: string): void;
  updateProgress(id: string, progress: number): void;
  getItems(): readonly NotificationItem[];
  getDisplayItems(): readonly NotificationItem[];
  setDurationSec(sec: number): void;
}

const PR_KINDS: ReadonlySet<NotificationKind> = new Set(["pr_attention"]);

function isPrKind(kind: NotificationKind): boolean {
  return PR_KINDS.has(kind);
}

function resolveTimeout(
  event: NotificationEvent,
  durationSec: number,
): number {
  if (event.auto_dismiss_ms !== null) {
    return event.auto_dismiss_ms;
  }
  if (CONFIGURABLE_TIMEOUT_KINDS.has(event.kind)) {
    return durationSec * 1000;
  }
  return DEFAULT_TIMEOUTS[event.kind];
}

function eventToItem(
  event: NotificationEvent,
  durationSec: number,
): NotificationItem {
  return {
    id: event.id,
    kind: event.kind,
    title: event.title,
    body: event.body,
    url: event.url,
    prUrls: [...event.pr_urls],
    actions: [...event.actions],
    autoDismissMs: resolveTimeout(event, durationSec),
    timestamp: event.timestamp,
    isSummary: false,
    styleOverride: event._style,
    progress: 1,
    dismissing: false,
  };
}

function buildSummary(prItems: readonly NotificationItem[]): NotificationItem {
  const allPrUrls = prItems.flatMap((i) => [...i.prUrls]);
  return {
    id: "summary",
    kind: "pr_attention",
    title: `${prItems.length} PRs need attention`,
    body: prItems.map((i) => i.title).join("\n"),
    url: null,
    prUrls: allPrUrls,
    actions: [],
    autoDismissMs: 0,
    timestamp: Math.max(...prItems.map((i) => i.timestamp)),
    isSummary: true,
    progress: 1,
    dismissing: false,
  };
}

export function createQueue(config: QueueConfig): NotificationQueue {
  let items: NotificationItem[] = [];
  let durationSec = config.durationSec;

  function findExistingIndex(event: NotificationEvent): number {
    if (!isPrKind(event.kind) || !event.url) return -1;
    return items.findIndex(
      (item) => isPrKind(item.kind) && item.url === event.url,
    );
  }

  function evictIfNeeded(): void {
    while (items.length > MAX_QUEUE_SIZE) {
      const evictIdx = items.findIndex((i) => i.kind !== "version");
      if (evictIdx === -1) break;
      items = [...items.slice(0, evictIdx), ...items.slice(evictIdx + 1)];
    }
  }

  return {
    add(event: NotificationEvent): void {
      const newItem = eventToItem(event, durationSec);
      const existingIdx = findExistingIndex(event);

      if (existingIdx !== -1) {
        items = [
          ...items.slice(0, existingIdx),
          newItem,
          ...items.slice(existingIdx + 1),
        ];
      } else {
        items = [...items, newItem];
      }

      evictIfNeeded();
    },

    dismiss(id: string): void {
      items = items.filter((item) => item.id !== id);
    },

    updateProgress(id: string, progress: number): void {
      items = items.map((item) =>
        item.id === id ? { ...item, progress } : item,
      );
    },

    getItems(): readonly NotificationItem[] {
      return items;
    },

    getDisplayItems(): readonly NotificationItem[] {
      const prItems = items.filter((i) => isPrKind(i.kind));
      const nonPrItems = items.filter((i) => !isPrKind(i.kind));

      if (prItems.length >= COALESCE_THRESHOLD) {
        return [buildSummary(prItems), ...nonPrItems];
      }

      return [...items];
    },

    setDurationSec(sec: number): void {
      durationSec = sec;
    },
  };
}
