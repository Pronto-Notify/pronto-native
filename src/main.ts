import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";
import type { FetchResult, WorkflowStatus, TabName, Settings, NotifyData } from "./types";
import { renderNotify, type NotifyActions } from "./notify-view";
import { initUpdateIndicator } from "./updates";
import {
  currentAttentionUrls,
  setCurrentAttentionUrls,
  setCurrentResult,
  clearPendingUnhide,
  kbDismissTimer,
  setKbDismissTimer,
  focusIndex,
  setFocusIndex,
  activeTab,
  workflowHasAttention,
  setWorkflowHasAttention,
  lastWorkflowConclusion,
  setLastWorkflowConclusion,
  currentResult,
  keybindings,
  setKeybindings,
  setShowRecentlyMerged,
  setShowClosed,
  setShowRequests,
  viewerLogin,
  setViewerLogin,
  sidebarFocus,
  setSidebarFocus,
  popoverFocusIndex,
  setPopoverFocusIndex,
  settingsNavIndex,
  settingsGroupIndex,
  setSettingsGroupIndex,
  releaseNotesOpen,
  isAuthenticated,
  setIsAuthenticated,
  autoWatchedPrUrls,
  unseenRequestUrls,
  addUnseenRequestUrl,
  removeUnseenRequestUrl,
} from "./state";
import { loadUserPrefs, initPrefs } from "./prefs";
import { renderActiveTab, setActiveTab, updateTabBadges, hideCurrentFocusPr, initTabs, applyTabOrder, initTabDragDrop } from "./tabs";
import { showSettings, hideSettings, initSettings, loadNotifPrefsFromSettings } from "./settings";
import { showLogin, initAuth } from "./auth";
import { showReleaseNotes, hideReleaseNotes, initReleaseNotes, navigateReleaseNotes, openFocusedRelease } from "./release-notes";
import { tabForNumber, getVisibleGroups, getGroupControl } from "./settings-nav";

// ── Polling indicators ────────────────────────────────────────────────────────

let lastCheckedAt: Date | null = null;
let pollIntervalSecs = 60;

// ── PR loading ────────────────────────────────────────────────────────────────

export async function loadPrs() {
  const content = document.getElementById("content")!;
  try {
    const result = await invoke<FetchResult>("fetch_all_prs");
    renderPrView(result);
  } catch (e: unknown) {
    if (typeof e === "string" && (e.includes("not_authenticated") || e.includes("auth_expired"))) {
      showLogin();
    } else {
      content.innerHTML = `<div class="empty">Failed to load PRs</div>`;
      console.error(e);
    }
  }
}

function renderPrView(result: FetchResult) {
  setIsAuthenticated(true);
  document.getElementById("signout-btn")!.style.display = "";
  document.getElementById("main-nav")!.style.display = "";

  // Update viewer info (avatar + login)
  if (result.viewer_login) {
    setViewerLogin(result.viewer_login);
  }
  if (result.viewer_avatar_url) {
    const avatarImg = document.getElementById("avatar-img") as HTMLImageElement | null;
    if (avatarImg) {
      const url = new URL(result.viewer_avatar_url);
      url.searchParams.set("s", "72");
      avatarImg.src = url.toString();
    }
  }

  // Detect PRs that just left the current tab (merged/closed while viewing)
  const content = document.getElementById("content")!;
  const visibleUrls = new Set<string>();
  content.querySelectorAll(".pr-card[data-url]").forEach((card) => {
    visibleUrls.add(card.getAttribute("data-url")!);
  });

  const newOpenUrls = new Set([
    ...result.open.map((pr) => pr.url),
    ...result.watched_open.map((pr) => pr.url),
  ]);
  const newMergedUrls = new Set([
    ...result.recently_merged.map((pr) => pr.url),
    ...(result.watched_recently_merged || []).map((pr) => pr.url),
  ]);
  const newClosedUrls = new Set([
    ...result.recently_closed.map((pr) => pr.url),
    ...(result.watched_recently_closed || []).map((pr) => pr.url),
  ]);

  // Find cards that were visible but are no longer open (they got merged or closed)
  const exitingCards: { el: Element; kind: "merged" | "closed" }[] = [];
  if (activeTab === "mine" || activeTab === "watched") {
    for (const url of visibleUrls) {
      if (!newOpenUrls.has(url)) {
        const card = content.querySelector(`.pr-card[data-url="${CSS.escape(url)}"]`);
        if (card) {
          const kind = newMergedUrls.has(url) ? "merged" : newClosedUrls.has(url) ? "closed" : null;
          if (kind) exitingCards.push({ el: card, kind });
        }
      }
    }
  }

  // Track newly arrived review requests so their cards highlight until hovered
  const newRequestUrls = new Set((result.review_requests || []).map((pr) => pr.url));
  if (currentResult !== null) {
    const prevRequestUrls = new Set((currentResult.review_requests || []).map((pr) => pr.url));
    for (const url of newRequestUrls) {
      if (!prevRequestUrls.has(url)) addUnseenRequestUrl(url);
    }
  }
  for (const url of unseenRequestUrls) {
    if (!newRequestUrls.has(url)) removeUnseenRequestUrl(url);
  }

  const finishRender = () => {
    setCurrentAttentionUrls([...result.attention_urls, ...unseenRequestUrls]);
    setCurrentResult(result);
    clearPendingUnhide();
    updateWorkflowIndicator(result.workflow_status);
    // Dismiss workflow attention when popup is visible — the user sees the status directly
    if (workflowHasAttention) {
      setWorkflowHasAttention(false);
      document.getElementById("workflow-indicator")?.classList.remove("wf-attention");
      invoke("dismiss_workflow");
    }
    renderActiveTab();
    lastCheckedAt = new Date();
    updatePollStatus();
  };

  if (exitingCards.length > 0) {
    for (const { el, kind } of exitingCards) {
      el.classList.add(`card-exit-${kind}`);
    }
    setTimeout(finishRender, 400);
  } else {
    finishRender();
  }
}

// ── Workflow indicator ────────────────────────────────────────────────────────

function formatWorkflowStatus(status: string): string {
  return status
    .split("_")
    .map(word => word.charAt(0).toUpperCase() + word.slice(1))
    .join(" ");
}

function updateWorkflowIndicator(status: WorkflowStatus | null) {
  const indicator = document.getElementById("workflow-indicator")!;
  if (!status) {
    indicator.style.display = "none";
    return;
  }

  const cls =
    status.conclusion === "success" ? "wf-success"
    : status.conclusion === "failure" ? "wf-failure"
    : "wf-other";

  const changed = lastWorkflowConclusion !== null && lastWorkflowConclusion !== status.conclusion;
  if (changed) setWorkflowHasAttention(true);
  setLastWorkflowConclusion(status.conclusion);

  const attentionCls = workflowHasAttention ? " wf-attention" : "";
  indicator.className = `workflow-indicator ${cls}${attentionCls}`;
  const prettyStatus = formatWorkflowStatus(status.status);
  indicator.innerHTML = `<span class="wf-dot"></span><span class="wf-label">${prettyStatus}</span>`;
  indicator.title = `${status.repo} — ${status.workflow_name}\n${prettyStatus}\n${new Date(status.updated_at).toLocaleString()}`;
  indicator.style.display = "";
}

// ── Polling status indicators ─────────────────────────────────────────────────

function updatePollStatus() {
  const el = document.getElementById("poll-status");
  if (!el || !lastCheckedAt) return;
  const elapsedSecs = Math.floor((Date.now() - lastCheckedAt.getTime()) / 1000);
  const remaining = pollIntervalSecs - elapsedSecs;
  if (remaining > 0) {
    el.textContent = `Polling in ${remaining}s`;
  } else {
    const mins = Math.floor(Math.abs(remaining) / 60);
    el.textContent = mins > 0 ? `Last checked ${mins}m ago` : `Last checked just now`;
  }
}

// ── Keyboard focus ────────────────────────────────────────────────────────────

function getFocusables(): Element[] {
  const content = document.getElementById("content")!;
  return [
    ...content.querySelectorAll(
      "#pr-search-input, .watch-filter-btn[data-filter], summary.accordion-header, .pr-card"
    ),
  ];
}

function clearKbDismiss() {
  if (kbDismissTimer) {
    clearTimeout(kbDismissTimer);
    setKbDismissTimer(null);
  }
}

function clearSidebarFocus() {
  if (sidebarFocus) {
    document.getElementById("avatar-btn")?.classList.remove("tab-focus");
    document.getElementById("quit-btn")?.classList.remove("tab-focus");
    setSidebarFocus(null);
  }
}

function getPopoverItems(): HTMLElement[] {
  return [...document.querySelectorAll<HTMLElement>(
    "#avatar-popover .avatar-popover-item"
  )].filter((el) => el.offsetParent !== null); // only visible items
}

function isPopoverOpen(): boolean {
  return document.getElementById("avatar-menu")?.classList.contains("open") ?? false;
}

function setPopoverFocus(index: number) {
  const items = getPopoverItems();
  if (items.length === 0) return;
  document.querySelector(".popover-kb-focus")?.classList.remove("popover-kb-focus");
  const clamped = Math.max(0, Math.min(index, items.length - 1));
  setPopoverFocusIndex(clamped);
  items[clamped].classList.add("popover-kb-focus");
}

/** Close the avatar popover and return sidebar focus to the avatar button.
 *  The popover is only reachable via the avatar, so restoring focus there
 *  (rather than clearing it) lets the user continue Tab-cycling from the
 *  same position. */
function closePopoverKeyboard() {
  document.getElementById("avatar-menu")?.classList.remove("open");
  document.querySelector(".popover-kb-focus")?.classList.remove("popover-kb-focus");
  setPopoverFocusIndex(-1);
  setSidebarFocus("avatar");
  document.getElementById("avatar-btn")?.classList.add("tab-focus");
}

function setFocus(index: number) {
  const items = getFocusables();
  if (items.length === 0) return;

  clearKbDismiss();
  document.querySelector(".kb-focus")?.classList.remove("kb-focus");

  const newIndex = Math.max(0, Math.min(index, items.length - 1));
  setFocusIndex(newIndex);
  const el = items[newIndex];
  el.classList.add("kb-focus");
  el.scrollIntoView({ block: "nearest" });

  // Auto-focus the search input so typing works immediately
  if (el instanceof HTMLInputElement) {
    el.focus();
    return;
  }

  if (el.classList.contains("pr-card")) {
    const url = el.getAttribute("data-url");
    // Clear element highlights on keyboard focus
    if (url && currentResult?.element_changes) {
      delete currentResult.element_changes[url];
    }
    if (url && el.classList.contains("auto-watched-new")) autoWatchedPrUrls.delete(url);
    el.classList.remove("auto-watched-new");
    el.querySelectorAll<HTMLElement>(".status-detail.highlight-attention")
      .forEach((e) => e.classList.remove("highlight-attention"));
    el.querySelectorAll<HTMLElement>(".highlight-changed")
      .forEach((e) => e.classList.remove("highlight-changed"));

    if (el.classList.contains("attention")) {
      setKbDismissTimer(
        setTimeout(() => {
          el.classList.remove("attention");
          if (url) {
            setCurrentAttentionUrls(currentAttentionUrls.filter((u) => u !== url));
            invoke("dismiss_pr", { url });
          }
          updateTabBadges();
        }, 300)
      );
    }
  }
}

// ── Confirmation click pattern ────────────────────────────────────────────────

function addConfirmedClickHandler(btn: HTMLElement, action: () => Promise<void>) {
  let confirming = false;
  let cancelTimeout: ReturnType<typeof setTimeout> | null = null;
  const labelEl = btn.querySelector<HTMLElement>(".nav-label") ?? btn;
  const originalLabel = labelEl.textContent ?? "";

  const cancelConfirm = () => {
    confirming = false;
    btn.classList.remove("confirming");
    labelEl.textContent = originalLabel;
    if (cancelTimeout) clearTimeout(cancelTimeout);
    cancelTimeout = null;
  };

  btn.addEventListener("click", async () => {
    if (!confirming) {
      confirming = true;
      btn.classList.add("confirming");
      labelEl.textContent = "Sure?";
      cancelTimeout = setTimeout(cancelConfirm, 3000);
    } else {
      cancelConfirm();
      await action();
    }
  });

  document.addEventListener("click", (e) => {
    if (confirming && !btn.contains(e.target as Node)) {
      cancelConfirm();
    }
  });
}

// ── Notification window ───────────────────────────────────────────────────────

/** Called by Rust (`render_notify_js`) to replace the banner in an open notify window. */
declare global {
  interface Window {
    __prontoRenderNotify?: (data: NotifyData) => void;
  }
}

const notifyActions: NotifyActions = {
  click: () => void invoke("notification_clicked"),
  dismiss: () => void invoke("dismiss_notification"),
};

async function initNotificationView() {
  window.__prontoRenderNotify = (data) => renderNotify(document.body, data, notifyActions);

  const items = await invoke<NotifyData[]>("get_notification_data");
  if (!items || items.length === 0) return;
  renderNotify(document.body, items[items.length - 1], notifyActions);
}

// ── Watch toast ──────────────────────────────────────────────────────────────

function showWatchToast(prUrl: string, added: boolean) {
  document.getElementById("watch-toast")?.remove();
  const match = prUrl.match(/github\.com\/([^/]+)\/([^/]+)\/pull\/(\d+)/);
  const label = match ? `${match[1]}/${match[2]} #${match[3]}` : prUrl;
  const toast = document.createElement("div");
  toast.id = "watch-toast";
  toast.className = "watch-toast" + (added ? "" : " watch-toast-removed");
  toast.textContent = added ? `Watching ${label}` : `Unwatched ${label}`;
  document.body.appendChild(toast);
  setTimeout(() => toast.remove(), 3000);
}

// ── Boot ──────────────────────────────────────────────────────────────────────

window.addEventListener("DOMContentLoaded", async () => {
  if (getCurrentWindow().label === "notify") {
    await initNotificationView();
    return;
  }

  // Load and display app version, check for update cue
  invoke<string>("get_app_version").then(async (version) => {
    const versionEl = document.getElementById("version-text");
    if (!versionEl) return;

    versionEl.textContent = `v${version}`;
    versionEl.addEventListener("click", () => {
      versionEl.classList.remove("version-new");
      showReleaseNotes();
    });

    const isNew = await invoke<boolean>("check_version_update");
    if (isNew) {
      versionEl.classList.add("version-new");
      versionEl.addEventListener("mouseenter", () => {
        versionEl.classList.remove("version-new");
      }, { once: true });
    }
  }).catch(() => {
    // Silently fail if version can't be loaded
  });

  // Wire up inter-module callbacks
  initPrefs(
    () => renderActiveTab(),
    () => loadPrs()
  );
  initTabs((tab, focusId) => showSettings(tab, focusId));
  initSettings(async () => {
    const updated = await invoke<Settings>("get_settings");
    pollIntervalSecs = updated.poll_interval_secs;
    setActiveTab("mine");
    loadPrs();
  });
  initAuth(() => loadPrs());
  initReleaseNotes(() => {
    if (isAuthenticated) {
      renderActiveTab();
    } else {
      showLogin();
    }
  });

  await loadUserPrefs();

  // Load keybindings and notification prefs from settings
  const settings = await invoke<Settings>("get_settings");
  applyTabOrder(settings.tab_order ?? []);
  initTabDragDrop();
  if (settings?.keybindings) {
    setKeybindings(settings.keybindings);
  }
  loadNotifPrefsFromSettings(settings);

  // Initialize polling indicators
  pollIntervalSecs = settings.poll_interval_secs;
  lastCheckedAt = new Date();
  updatePollStatus();

  // Only update poll status when window is visible
  const window = getCurrentWindow();
  let pollStatusInterval: ReturnType<typeof setInterval> | null = null;

  const startPollStatusUpdates = () => {
    if (!pollStatusInterval) {
      updatePollStatus(); // Update immediately when focused
      pollStatusInterval = setInterval(updatePollStatus, 5000);
    }
  };

  const stopPollStatusUpdates = () => {
    if (pollStatusInterval) {
      clearInterval(pollStatusInterval);
      pollStatusInterval = null;
    }
  };

  window.listen('tauri://focus', () => startPollStatusUpdates());
  window.listen('tauri://blur', () => stopPollStatusUpdates());

  // Start updates if window is currently visible
  if (await window.isFocused()) {
    startPollStatusUpdates();
  }

  // Toggle merged tab visibility based on settings
  const mergedBtn = document.querySelector('[data-tab="merged"]') as HTMLElement | null;
  if (mergedBtn) {
    if (settings?.show_recently_merged) {
      setShowRecentlyMerged(true);
      mergedBtn.style.display = "";
    } else {
      setShowRecentlyMerged(false);
      mergedBtn.style.display = "none";
    }
  }

  // Toggle closed tab visibility based on settings
  const closedBtn = document.querySelector('[data-tab="closed"]') as HTMLElement | null;
  if (closedBtn) {
    if (settings?.show_closed) {
      setShowClosed(true);
      closedBtn.style.display = "";
    } else {
      setShowClosed(false);
      closedBtn.style.display = "none";
    }
  }

  // Toggle requests tab visibility based on settings
  const requestsBtn = document.querySelector('[data-tab="requests"]') as HTMLElement | null;
  if (requestsBtn) {
    const show = settings?.show_requests ?? true;
    setShowRequests(show);
    requestsBtn.style.display = show ? "" : "none";
  }

  const isAuthed = await invoke<boolean>("check_auth");
  if (isAuthed) {
    loadPrs();
  } else {
    showLogin();
  }

  await listen<{ url: string; added: boolean }>("pr-watch-toggled", async (event) => {
    await loadUserPrefs();
    loadPrs();
    showWatchToast(event.payload.url, event.payload.added);
  });

  await listen<FetchResult>("prs-updated", (event) => {
    if (event.payload) {
      renderPrView(event.payload);
    } else {
      loadPrs();
    }
  });

  await listen<string[]>("prs-auto-watched", async (event) => {
    const urls = event.payload ?? [];
    if (urls.length === 0) return;
    urls.forEach((url) => autoWatchedPrUrls.add(url));
    await loadUserPrefs();
    loadPrs();
  });

  // Token expired during background polling — redirect to login
  await listen("auth-expired", () => {
    showLogin();
  });

  // Polling event listeners
  await listen("polling-started", () => {
    document.querySelector<HTMLImageElement>(".panel-logo")?.classList.add("polling");
    document.getElementById("spinner")!.style.display = "";
    document.getElementById("poll-status")!.textContent = "Polling...";
  });

  await listen("polling-complete", () => {
    document.querySelector<HTMLImageElement>(".panel-logo")?.classList.remove("polling");
    document.getElementById("spinner")!.style.display = "none";
    lastCheckedAt = new Date();
    updatePollStatus();
  });

  await initUpdateIndicator();

  // Nav tab buttons
  document.querySelectorAll("#main-nav .nav-item[data-tab]").forEach((btn) => {
    btn.addEventListener("click", () => {
      setActiveTab(btn.getAttribute("data-tab") as TabName);
    });
  });

  // Workflow indicator
  const wfIndicator = document.getElementById("workflow-indicator")!;
  wfIndicator.addEventListener("click", () => {
    if (currentResult?.workflow_status) {
      const { repo, workflow_name } = currentResult.workflow_status;
      const workflowUrl = `https://github.com/${repo}/actions/workflows/${workflow_name}`;
      openUrl(workflowUrl);
      if (workflowHasAttention) {
        setWorkflowHasAttention(false);
        wfIndicator.classList.remove("wf-attention");
        invoke("dismiss_workflow");
      }
    }
  });

  let wfDismissTimer: ReturnType<typeof setTimeout> | null = null;
  wfIndicator.addEventListener("mouseenter", () => {
    if (workflowHasAttention) {
      wfDismissTimer = setTimeout(() => {
        setWorkflowHasAttention(false);
        wfIndicator.classList.remove("wf-attention");
        invoke("dismiss_workflow");
      }, 800);
    }
  });
  wfIndicator.addEventListener("mouseleave", () => {
    if (wfDismissTimer) {
      clearTimeout(wfDismissTimer);
      wfDismissTimer = null;
    }
  });

  // Dev states preview (dev only)
  let devStatesOpen = false;
  const toggleDevStates = import.meta.env.DEV
    ? async () => {
        const content = document.getElementById("content")!;
        devStatesOpen = !devStatesOpen;
        if (devStatesOpen) {
          const { renderDevStates, bindDevStateEvents } = await import("./dev-states");
          content.innerHTML = renderDevStates();
          bindDevStateEvents(content);
        } else {
          renderActiveTab();
        }
      }
    : null;

  // Returns visible main-nav tabs in DOM order — single source of truth for digit/Tab navigation
  function getVisibleMainTabs(): TabName[] {
    return [...document.querySelectorAll<HTMLElement>("#main-nav .nav-item[data-tab]")]
      .filter((btn) => btn.style.display !== "none")
      .map((btn) => btn.getAttribute("data-tab") as TabName);
  }

  // Keyboard navigation
  document.addEventListener("keydown", async (e) => {
    // Avatar popover navigation — intercept all keys while open
    if (isPopoverOpen()) {
      const down = e.key === keybindings.navigate_down || e.key === "ArrowDown";
      const up = e.key === keybindings.navigate_up || e.key === "ArrowUp";
      const close = e.key === "Escape" || e.key === keybindings.collapse || e.key === "ArrowLeft";
      const activate = e.key === keybindings.open_pr || e.key === " ";

      if (down || up || close || activate) {
        e.preventDefault();
        if (close) {
          closePopoverKeyboard();
          return;
        }
        if (down) {
          setPopoverFocus(popoverFocusIndex + 1);
          return;
        }
        if (up) {
          setPopoverFocus(popoverFocusIndex - 1);
          return;
        }
        if (activate && popoverFocusIndex >= 0) {
          const items = getPopoverItems();
          const item = items[popoverFocusIndex];
          closePopoverKeyboard();
          clearSidebarFocus();
          item?.click();
          return;
        }
      }
      return; // swallow all other keys while popover is open
    }

    const settingsOpen = activeTab === "settings";

    if (e.key === "Escape") {
      e.preventDefault();
      clearSidebarFocus();
      if (devStatesOpen && toggleDevStates) {
        toggleDevStates();
        return;
      }
      if (releaseNotesOpen) {
        hideReleaseNotes();
        return;
      }
      if (settingsOpen) {
        hideSettings();
      } else {
        getCurrentWindow().hide();
      }
      return;
    }

    // Dev states toggle (D key, dev only)
    if (e.key === "D" && toggleDevStates) {
      e.preventDefault();
      toggleDevStates();
      return;
    }

    // Release notes keyboard navigation
    if (releaseNotesOpen) {
      if (e.key === keybindings.navigate_down || e.key === "ArrowDown") {
        e.preventDefault();
        navigateReleaseNotes(1);
        return;
      }
      if (e.key === keybindings.navigate_up || e.key === "ArrowUp") {
        e.preventDefault();
        navigateReleaseNotes(-1);
        return;
      }
      if (e.key === keybindings.open_pr) {
        e.preventDefault();
        openFocusedRelease();
        return;
      }
      return; // swallow all other keys while release notes is open
    }

    // Settings keyboard navigation
    if (settingsOpen) {
      const focused = document.activeElement;
      const inInput = focused instanceof HTMLInputElement
        || focused instanceof HTMLSelectElement
        || focused instanceof HTMLTextAreaElement;

      // Escape from a focused input → return to group navigation
      if (inInput && e.key === "Escape") {
        e.preventDefault();
        (focused as HTMLElement).blur();
        return;
      }

      // While a native control has focus, let the browser handle keys
      if (inInput) return;

      const down = e.key === keybindings.navigate_down || e.key === "ArrowDown";
      const up = e.key === keybindings.navigate_up || e.key === "ArrowUp";
      const activate = e.key === keybindings.open_pr || e.key === " ";

      // Number keys → switch settings tab directly
      const numTab = tabForNumber(e.key);
      if (numTab) {
        e.preventDefault();
        const tabs = [...document.querySelectorAll<HTMLElement>(".settings-tab")];
        const idx = tabs.findIndex((t) => t.getAttribute("data-tab") === numTab);
        if (idx >= 0) {
          document.querySelector(".settings-group-focus")?.classList.remove("settings-group-focus");
          setSettingsGroupIndex(-1);
          tabs[idx].click();
        }
        return;
      }

      // Tab key → cycle settings sidebar tabs
      if (e.key === "Tab") {
        e.preventDefault();
        const tabs = [...document.querySelectorAll<HTMLElement>(".settings-tab")];
        if (tabs.length === 0) return;
        document.querySelector(".settings-group-focus")?.classList.remove("settings-group-focus");
        setSettingsGroupIndex(-1);
        const step = e.shiftKey ? tabs.length - 1 : 1;
        const next = (settingsNavIndex + step) % tabs.length;
        tabs[next].click();
        return;
      }

      // j/k / arrows → navigate content groups
      if (down || up) {
        e.preventDefault();
        const contentArea = document.querySelector<HTMLElement>(".settings-content");
        if (!contentArea) return;
        const groups = getVisibleGroups(contentArea);
        if (groups.length === 0) return;

        document.querySelector(".settings-group-focus")?.classList.remove("settings-group-focus");
        const next = down
          ? (settingsGroupIndex + 1) % groups.length
          : (settingsGroupIndex - 1 + groups.length) % groups.length;
        setSettingsGroupIndex(next);
        groups[next].classList.add("settings-group-focus");
        groups[next].scrollIntoView({ block: "nearest" });
        return;
      }

      // Enter/Space → activate focused group control
      if (activate && settingsGroupIndex >= 0) {
        const contentArea = document.querySelector<HTMLElement>(".settings-content");
        if (!contentArea) return;
        const groups = getVisibleGroups(contentArea);
        const group = groups[settingsGroupIndex];
        if (!group) return;

        const control = getGroupControl(group);
        if (!control) return;

        e.preventDefault();
        if (control.type === "checkbox") {
          (control.element as HTMLInputElement).click();
        } else if (control.type === "select") {
          (control.element as HTMLSelectElement).focus();
          // showPicker is the modern way to open a select dropdown
          if ("showPicker" in control.element) {
            (control.element as HTMLSelectElement).showPicker();
          }
        } else if (control.type === "input") {
          (control.element as HTMLInputElement).focus();
        } else if (control.type === "button") {
          (control.element as HTMLButtonElement).click();
        }
        return;
      }

      return;
    }

    if (devStatesOpen || !currentResult) return;

    // While a search input has focus, let the browser handle most keys.
    // Arrow up/down and Escape exit the input back to keyboard navigation.
    const focused = document.activeElement;
    const inSearchInput = focused instanceof HTMLInputElement && focused.type === "text";
    if (inSearchInput) {
      const isExit = e.key === "Escape"
        || e.key === "ArrowDown"
        || e.key === "ArrowUp";
      if (isExit) {
        e.preventDefault();
        (focused as HTMLElement).blur();
        // Fall through to normal keyboard navigation
      } else if (e.key !== "Tab") {
        return;
      }
    }

    const items = getFocusables();
    const isTabKey = e.key === "Tab" || /^[1-9]$/.test(e.key);
    if (!items.length && !isTabKey && !sidebarFocus) return;

    // Activate sidebar-focused button (avatar / quit)
    if ((e.key === keybindings.open_pr || e.key === " ") && sidebarFocus) {
      e.preventDefault();
      if (sidebarFocus === "avatar") {
        // Open popover and focus first item
        document.getElementById("avatar-menu")?.classList.add("open");
        clearSidebarFocus();
        setPopoverFocus(0);
      } else {
        document.getElementById("quit-btn")?.click();
      }
      return;
    }

    // Expand into avatar popover with ArrowRight / l
    if ((e.key === keybindings.expand || e.key === "ArrowRight") && sidebarFocus === "avatar") {
      e.preventDefault();
      document.getElementById("avatar-menu")?.classList.add("open");
      clearSidebarFocus();
      setPopoverFocus(0);
      return;
    }

    // Navigate down — skip over sibling filter buttons; land on active when entering filter bar
    if (e.key === keybindings.navigate_down || e.key === "ArrowDown") {
      e.preventDefault();
      clearSidebarFocus();
      let next = focusIndex + 1;
      if (focusIndex >= 0 && items[focusIndex]?.classList.contains("watch-filter-btn")) {
        // Already on a filter → skip past all filters
        while (next < items.length && items[next]?.classList.contains("watch-filter-btn")) next++;
      } else if (items[next]?.classList.contains("watch-filter-btn")) {
        // Entering filter bar → land on the active filter
        const active = items.findIndex((el) => el.classList.contains("watch-filter-btn") && el.classList.contains("active"));
        if (active >= 0) next = active;
      }
      setFocus(next);
      return;
    }

    // Navigate up — skip over sibling filter buttons; land on active when entering filter bar
    if (e.key === keybindings.navigate_up || e.key === "ArrowUp") {
      e.preventDefault();
      clearSidebarFocus();
      let prev = focusIndex - 1;
      if (focusIndex >= 0 && items[focusIndex]?.classList.contains("watch-filter-btn")) {
        // Already on a filter → skip past all filters
        while (prev >= 0 && items[prev]?.classList.contains("watch-filter-btn")) prev--;
      } else if (prev >= 0 && items[prev]?.classList.contains("watch-filter-btn")) {
        // Entering filter bar from below → land on the active filter
        const active = items.findIndex((el) => el.classList.contains("watch-filter-btn") && el.classList.contains("active"));
        if (active >= 0) prev = active;
      }
      setFocus(prev);
      return;
    }

    // Left/right on filter buttons → navigate between filters
    if ((e.key === keybindings.collapse || e.key === "ArrowLeft"
      || e.key === keybindings.expand || e.key === "ArrowRight")
      && focusIndex >= 0 && items[focusIndex]?.classList.contains("watch-filter-btn")) {
      e.preventDefault();
      const dir = (e.key === keybindings.expand || e.key === "ArrowRight") ? 1 : -1;
      const next = focusIndex + dir;
      if (next >= 0 && next < items.length && items[next]?.classList.contains("watch-filter-btn")) {
        const filter = items[next].getAttribute("data-filter");
        (items[next] as HTMLElement).click();
        // Re-render destroys DOM; restore kb-focus to the active filter button
        const refreshed = getFocusables();
        const restored = refreshed.findIndex(
          (el) => el.classList.contains("watch-filter-btn") && el.getAttribute("data-filter") === filter
        );
        if (restored >= 0) setFocus(restored);
      }
      return;
    }

    // Collapse
    if (e.key === keybindings.collapse || e.key === "ArrowLeft") {
      e.preventDefault();
      if (focusIndex < 0) return;
      const el = items[focusIndex];
      const details = el.closest("details");
      if (details && (details as HTMLDetailsElement).open) {
        (details as HTMLDetailsElement).open = false;
        details.dispatchEvent(new Event("toggle"));
      }
      return;
    }

    // Expand
    if (e.key === keybindings.expand || e.key === "ArrowRight") {
      e.preventDefault();
      if (focusIndex < 0) return;
      const el = items[focusIndex];
      const details = el.closest("details");
      if (details && !(details as HTMLDetailsElement).open) {
        (details as HTMLDetailsElement).open = true;
        details.dispatchEvent(new Event("toggle"));
      }
      return;
    }

    // Open PR / activate focused element
    if (e.key === keybindings.open_pr) {
      e.preventDefault();
      if (focusIndex < 0) return;
      const el = items[focusIndex];
      if (el instanceof HTMLInputElement) {
        el.focus();
      } else if (el.classList.contains("watch-filter-btn")) {
        (el as HTMLElement).click();
      } else if (el.classList.contains("pr-card")) {
        const url = el.getAttribute("data-url");
        if (url) openUrl(url);
      } else if (el.tagName === "SUMMARY") {
        const details = el.closest("details") as HTMLDetailsElement;
        if (details) {
          details.open = !details.open;
          details.dispatchEvent(new Event("toggle"));
        }
      }
      return;
    }

    // Digit keys → switch to nth visible tab (1-indexed, DOM order)
    if (/^[1-9]$/.test(e.key)) {
      const tabs = getVisibleMainTabs();
      const tab = tabs[parseInt(e.key, 10) - 1];
      if (tab) {
        e.preventDefault();
        clearSidebarFocus();
        setActiveTab(tab);
      }
      return;
    }

    // Hide PR
    if (e.key === keybindings.hide_pr) {
      e.preventDefault();
      const hidden = await hideCurrentFocusPr(focusIndex);
      if (hidden) loadPrs();
      return;
    }

    // Copy URL
    if (e.key === keybindings.copy_url) {
      e.preventDefault();
      if (focusIndex < 0) return;
      const el = items[focusIndex];
      if (el.classList.contains("pr-card")) {
        const url = el.getAttribute("data-url");
        if (url) {
          navigator.clipboard.writeText(url).then(() => {
            const copyBtn = el.querySelector<HTMLButtonElement>(".copy-btn");
            if (copyBtn) {
              copyBtn.classList.add("copied");
              setTimeout(() => copyBtn.classList.remove("copied"), 1500);
            }
          });
        }
      }
      return;
    }

    // Cycle sidebar items with Tab key
    if (e.key === "Tab") {
      e.preventDefault();
      type SidebarItem = TabName | "avatar" | "quit";
      const cycle: SidebarItem[] = [...getVisibleMainTabs(), "avatar", "quit"];

      const current: SidebarItem = sidebarFocus ?? activeTab;
      const i = cycle.indexOf(current);
      const step = e.shiftKey ? cycle.length - 1 : 1;
      const next = cycle[(i + step) % cycle.length];

      clearSidebarFocus();
      if (next === "avatar" || next === "quit") {
        setSidebarFocus(next);
        const el = next === "avatar"
          ? document.getElementById("avatar-btn")
          : document.getElementById("quit-btn");
        el?.classList.add("tab-focus");
      } else {
        setActiveTab(next as TabName);
      }
      return;
    }
  });

  // Avatar menu
  const avatarMenu = document.getElementById("avatar-menu");
  const avatarBtn = document.getElementById("avatar-btn");
  const avatarImg = document.getElementById("avatar-img") as HTMLImageElement | null;
  const signoutBtn = document.getElementById("signout-btn");
  const signoutLabel = signoutBtn?.querySelector<HTMLElement>(".popover-label");
  let signoutConfirming = false;
  let signoutTimeout: ReturnType<typeof setTimeout> | null = null;

  const cancelSignout = () => {
    signoutConfirming = false;
    signoutBtn?.classList.remove("confirming");
    if (signoutLabel) signoutLabel.textContent = "Sign out";
    if (signoutTimeout) clearTimeout(signoutTimeout);
    signoutTimeout = null;
  };

  const closeAvatarMenu = () => {
    avatarMenu?.classList.remove("open");
    cancelSignout();
  };

  if (avatarBtn && avatarMenu) {
    avatarBtn.addEventListener("click", () => {
      if (avatarMenu.classList.contains("open")) {
        closeAvatarMenu();
      } else {
        avatarMenu.classList.add("open");
      }
    });

    // Click outside to collapse
    document.addEventListener("click", (e) => {
      if (avatarMenu.classList.contains("open") && !avatarMenu.contains(e.target as Node)) {
        closeAvatarMenu();
      }
    });
  }

  // Avatar image error fallback
  if (avatarImg) {
    avatarImg.addEventListener("load", () => {
      avatarImg.classList.add("loaded");
    });
    avatarImg.addEventListener("error", () => {
      avatarImg.style.display = "none";
    });
  }

  // Profile button
  const profileBtn = document.getElementById("profile-btn");
  if (profileBtn) {
    profileBtn.addEventListener("click", () => {
      if (viewerLogin) {
        openUrl(`https://github.com/${viewerLogin}`);
      }
      closeAvatarMenu();
    });
  }

  // Settings button — switch tab and collapse avatar menu
  const settingsBtn = document.getElementById("settings-btn");
  if (settingsBtn) {
    settingsBtn.addEventListener("click", () => {
      setActiveTab("settings");
      closeAvatarMenu();
    });
  }

  // Sign out (confirmation keeps icon, only changes label)
  if (signoutBtn && signoutLabel) {
    signoutBtn.addEventListener("click", async () => {
      if (!signoutConfirming) {
        signoutConfirming = true;
        signoutBtn.classList.add("confirming");
        signoutLabel.textContent = "Sure?";
        signoutTimeout = setTimeout(cancelSignout, 3000);
      } else {
        cancelSignout();
        closeAvatarMenu();
        await invoke("logout");
        showLogin();
      }
    });

    document.addEventListener("click", (e) => {
      if (signoutConfirming && !signoutBtn.contains(e.target as Node)) {
        cancelSignout();
      }
    });
  }

  const quitBtn = document.getElementById("quit-btn");
  if (quitBtn) {
    addConfirmedClickHandler(quitBtn, async () => {
      const { exit } = await import("@tauri-apps/plugin-process");
      await exit(0);
    });
  }
});
