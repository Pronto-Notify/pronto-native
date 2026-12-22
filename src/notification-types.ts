export type NotificationKind =
  | "pr_attention"
  | "follow"
  | "unfollow"
  | "version"
  | "workflow_success"
  | "workflow_failure"
  | "error";

export interface NotificationAction {
  readonly label: string;
  readonly action: string;
}

/** Raw event from Rust backend */
export interface NotificationEvent {
  readonly id: string;
  readonly kind: NotificationKind;
  readonly title: string;
  readonly body: string;
  readonly url: string | null;
  readonly pr_urls: string[];
  readonly actions: readonly NotificationAction[];
  readonly auto_dismiss_ms: number | null;
  readonly timestamp: number;
  readonly _style?: "glass" | "compact"; // dev-only: override style per notification
}

/** Frontend queue item — enriched with display state */
export interface NotificationItem {
  readonly id: string;
  readonly kind: NotificationKind;
  readonly title: string;
  readonly body: string;
  readonly url: string | null;
  readonly prUrls: readonly string[];
  readonly actions: readonly NotificationAction[];
  readonly autoDismissMs: number;
  readonly timestamp: number;
  readonly isSummary: boolean;
  readonly styleOverride?: "glass" | "compact"; // dev-only
  progress: number;
  dismissing: boolean;
}

/** Default auto-dismiss timeouts per kind (milliseconds). 0 = no auto-dismiss. */
export const DEFAULT_TIMEOUTS: Record<NotificationKind, number> = {
  pr_attention: 5000,
  follow: 3000,
  unfollow: 3000,
  version: 0,
  workflow_success: 5000,
  workflow_failure: 5000,
  error: 7000,
};

/** Kinds that use the user-configurable duration setting */
export const CONFIGURABLE_TIMEOUT_KINDS: ReadonlySet<NotificationKind> = new Set([
  "pr_attention",
  "workflow_success",
  "workflow_failure",
]);

export const MAX_QUEUE_SIZE = 10;
export const COALESCE_THRESHOLD = 3;
