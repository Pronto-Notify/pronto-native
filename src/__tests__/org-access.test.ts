import { describe, it, expect, vi, beforeEach } from "vitest";
import type { OrgAccessIssue } from "../types";

vi.mock("@tauri-apps/plugin-opener", () => ({
  openUrl: vi.fn(() => Promise.resolve()),
}));

import { openUrl } from "@tauri-apps/plugin-opener";
import { renderOrgAccessNotice, bindOrgAccessNotice } from "../org-access";

const APP_URL = "https://github.com/settings/connections/applications/abc";

function oauth(org: string): OrgAccessIssue {
  return { org, kind: "oauth_restricted", help_url: APP_URL };
}

function sso(org: string | null): OrgAccessIssue {
  return {
    org,
    kind: "sso_required",
    help_url: org
      ? `https://github.com/orgs/${org}/sso`
      : "https://prontonotify.com/docs/native/faq#some-of-my-organizations-prs-dont-show-up",
  };
}

function render(issues: OrgAccessIssue[]): HTMLElement {
  const container = document.createElement("div");
  container.innerHTML = renderOrgAccessNotice(issues);
  document.body.replaceChildren(container);
  return container;
}

describe("renderOrgAccessNotice", () => {
  beforeEach(() => vi.clearAllMocks());

  it("renders nothing without issues", () => {
    expect(renderOrgAccessNotice([])).toBe("");
  });

  it("explains an org that hasn't approved Pronto, with a Request access link", () => {
    const el = render([oauth("acme")]);
    const notice = el.querySelector(".org-access-notice")!;
    expect(notice.textContent).toContain("acme hasn't approved Pronto");
    const link = notice.querySelector<HTMLElement>('[data-action="open-org-access"]')!;
    expect(link.textContent).toBe("Request access");
    expect(link.dataset.url).toBe(APP_URL);
  });

  it("explains an org that needs single sign-on", () => {
    const el = render([sso("bigco")]);
    expect(el.textContent).toContain("bigco uses single sign-on");
    const link = el.querySelector<HTMLElement>('[data-action="open-org-access"]')!;
    expect(link.textContent).toBe("Open sign-on");
    expect(link.dataset.url).toBe("https://github.com/orgs/bigco/sso");
  });

  it("explains single sign-on when the org is unknown", () => {
    const el = render([sso(null)]);
    expect(el.textContent).toContain("An organization that uses single sign-on");
    expect(el.querySelector<HTMLElement>('[data-action="open-org-access"]')!.textContent).toBe(
      "Learn more",
    );
  });

  it("renders one line per issue", () => {
    const el = render([oauth("acme"), sso("bigco")]);
    expect(el.querySelectorAll(".org-access-line")).toHaveLength(2);
  });

  it("escapes org names", () => {
    const el = render([oauth("<img src=x>")]);
    expect(el.querySelector("img")).toBeNull();
    expect(el.textContent).toContain("<img src=x>");
  });
});

describe("bindOrgAccessNotice", () => {
  beforeEach(() => vi.clearAllMocks());

  it("opens the help URL on click", () => {
    const el = render([oauth("acme")]);
    bindOrgAccessNotice(el);
    el.querySelector<HTMLElement>('[data-action="open-org-access"]')!.click();
    expect(openUrl).toHaveBeenCalledWith(APP_URL);
  });

  it("refuses URLs outside GitHub and the Pronto site", () => {
    const el = render([{ ...oauth("acme"), help_url: "https://evil.example/x" }]);
    bindOrgAccessNotice(el);
    el.querySelector<HTMLElement>('[data-action="open-org-access"]')!.click();
    expect(openUrl).not.toHaveBeenCalled();
  });
});
