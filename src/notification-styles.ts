import type { NotificationKind } from "./notification-types";

export interface KindStyle {
  readonly color: string;
  readonly bgColor: string;
  readonly icon: string;
  readonly cssClass: string;
}

export const KIND_STYLES: Record<NotificationKind, KindStyle> = {
  pr_attention: {
    color: "var(--color-attention-text)",
    bgColor: "var(--color-attention-bg)",
    icon: "!",
    cssClass: "attention",
  },
  follow: {
    color: "var(--color-success-text)",
    bgColor: "var(--color-success-bg)",
    icon: "\u2713",
    cssClass: "success",
  },
  unfollow: {
    color: "var(--color-neutral-text)",
    bgColor: "var(--color-neutral-bg)",
    icon: "\u2014",
    cssClass: "neutral",
  },
  version: {
    color: "var(--color-info-text)",
    bgColor: "var(--color-info-bg)",
    icon: "\u2191",
    cssClass: "info",
  },
  workflow_success: {
    color: "var(--color-success-text)",
    bgColor: "var(--color-success-bg)",
    icon: "\u2713",
    cssClass: "success",
  },
  workflow_failure: {
    color: "var(--color-danger-text)",
    bgColor: "var(--color-danger-bg)",
    icon: "\u2717",
    cssClass: "danger",
  },
  error: {
    color: "var(--color-danger-text)",
    bgColor: "var(--color-danger-bg)",
    icon: "\u2717",
    cssClass: "danger",
  },
};
