// Explains PRs hidden by an organization's GitHub access rules: OAuth App
// access restrictions (the org hasn't approved Pronto) or SAML single sign-on.
// Rust detects these from GitHub's errors and sends them in FetchResult.

import { openUrl } from "@tauri-apps/plugin-opener";
import type { OrgAccessIssue } from "./types";

const ALLOWED_URL_PREFIXES = ["https://github.com/", "https://prontonotify.com/"];

function escapeHtml(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
}

interface NoticeCopy {
  message: string;
  linkLabel: string;
}

function noticeCopy(issue: OrgAccessIssue): NoticeCopy {
  const org = issue.org ? `<strong>${escapeHtml(issue.org)}</strong>` : null;
  if (issue.kind === "oauth_restricted") {
    return {
      message: `${org ?? "An organization"} hasn't approved Pronto, so its private PRs are hidden.`,
      linkLabel: "Request access",
    };
  }
  if (org) {
    return {
      message: `${org} uses single sign-on. Sign in to it on GitHub, then sign in to Pronto again.`,
      linkLabel: "Open sign-on",
    };
  }
  return {
    message: "An organization that uses single sign-on is hiding some PRs.",
    linkLabel: "Learn more",
  };
}

function renderLine(issue: OrgAccessIssue): string {
  const { message, linkLabel } = noticeCopy(issue);
  return `<div class="org-access-line">${message} <a class="tab-hint-link" href="#" data-action="open-org-access" data-url="${escapeHtml(issue.help_url)}">${linkLabel}</a></div>`;
}

export function renderOrgAccessNotice(issues: readonly OrgAccessIssue[]): string {
  if (issues.length === 0) return "";
  return `<div class="tab-hint org-access-notice">${issues.map(renderLine).join("")}</div>`;
}

function isAllowedUrl(url: string): boolean {
  return ALLOWED_URL_PREFIXES.some((prefix) => url.startsWith(prefix));
}

export function bindOrgAccessNotice(container: HTMLElement): void {
  container
    .querySelectorAll<HTMLElement>('[data-action="open-org-access"]')
    .forEach((link) => {
      link.addEventListener("click", (e) => {
        e.preventDefault();
        const url = link.dataset.url ?? "";
        if (!isAllowedUrl(url)) {
          console.error("[pronto] Refused to open org access URL:", url);
          return;
        }
        openUrl(url).catch((err: unknown) => console.error("[pronto] Failed to open URL:", err));
      });
    });
}
