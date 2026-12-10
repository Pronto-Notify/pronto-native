// Injected via page.addInitScript before the app boots (see capture.mjs).
// Fakes the Tauri IPC bridge with a fictional team's PRs ("tidepool") so the
// real frontend renders in a plain browser. All names are invented on purpose:
// these images end up on the public website.
// Set window.__DEMO_SIGNED_OUT__ = true before this runs to render the login view.
(() => {
  const ORG = "tidepool";
  const VIEWER = "alex-rivera";
  const now = Date.now();
  const hoursAgo = (h) => new Date(now - h * 3600_000).toISOString();

  const pr = ({ repo, num, title, author = VIEWER, state = "OPEN", merged = false, draft = false,
    decision = null, approvals = 0, comments = 0, threads = 0, checks = "SUCCESS", queue = null, age = 6 }) => ({
    title,
    url: `https://github.com/${ORG}/${repo}/pull/${num}`,
    state, merged, isDraft: draft,
    createdAt: hoursAgo(age),
    repository: { name: repo, owner: { login: ORG } },
    mergeQueueEntry: queue ? { position: queue } : null,
    mergeStateStatus: null,
    reviewDecision: decision,
    reviews: { totalCount: approvals },
    comments: { totalCount: comments },
    reviewThreads: { nodes: Array.from({ length: threads }, () => ({ isResolved: false, comments: { totalCount: 1 } })) },
    commits: { nodes: checks ? [{ commit: { statusCheckRollup: { state: checks } } }] : [] },
    author: { login: author },
  });

  const open = [
    pr({ repo: "web", num: 1284, title: "Add saved filters to the dashboard", decision: "APPROVED", approvals: 2, comments: 6, threads: 1, age: 2 }),
    pr({ repo: "api", num: 512, title: "Rate-limit webhook retries per installation", decision: "CHANGES_REQUESTED", approvals: 0, comments: 9, threads: 3, checks: "FAILURE", age: 1 }),
    pr({ repo: "web", num: 1291, title: "Ship dark mode for the settings page", decision: "APPROVED", approvals: 2, comments: 3, queue: 1, age: 3 }),
    pr({ repo: "api", num: 518, title: "Paginate the audit log endpoint", decision: "REVIEW_REQUIRED", comments: 1, checks: "PENDING", age: 5 }),
    pr({ repo: "mobile", num: 207, title: "Offline queue for push acknowledgements", decision: "REVIEW_REQUIRED", approvals: 1, comments: 4, age: 8 }),
    pr({ repo: "infra", num: 88, title: "WIP: move preview deploys to ephemeral envs", draft: true, checks: "PENDING", comments: 0, age: 12 }),
  ];

  const review_requests = [
    pr({ repo: "web", num: 1295, title: "Refactor billing page into server components", author: "maya-chen", decision: "REVIEW_REQUIRED", approvals: 1, comments: 2, age: 1 }),
    pr({ repo: "api", num: 520, title: "Fix N+1 query in team members list", author: "jonas-weber", decision: "REVIEW_REQUIRED", comments: 0, age: 3 }),
    pr({ repo: "design-system", num: 64, title: "New Toast component with stacking", author: "priya-k", decision: "REVIEW_REQUIRED", approvals: 1, comments: 5, threads: 1, checks: "PENDING", age: 7 }),
  ];

  const watched_open = [
    pr({ repo: "web", num: 1288, title: "Migrate charts to the new tokens", author: "maya-chen", decision: "APPROVED", approvals: 2, comments: 4, age: 10 }),
    pr({ repo: "api", num: 515, title: "Add idempotency keys to payments", author: "sam-okafor", decision: "CHANGES_REQUESTED", comments: 7, threads: 2, age: 22 }),
    pr({ repo: "mobile", num: 205, title: "Bump React Native to 0.79", author: "leo-martins", decision: "REVIEW_REQUIRED", checks: "FAILURE", comments: 2, age: 15 }),
    pr({ repo: "infra", num: 86, title: "Alert on queue depth over 5 minutes", author: "sam-okafor", decision: "APPROVED", approvals: 1, comments: 1, age: 5 }),
  ];

  const recently_merged = [
    pr({ repo: "web", num: 1279, title: "Keyboard shortcuts for the command palette", state: "MERGED", merged: true, decision: "APPROVED", approvals: 2, comments: 5, age: 30 }),
    pr({ repo: "api", num: 509, title: "Cache org settings for 60 seconds", state: "MERGED", merged: true, decision: "APPROVED", approvals: 1, comments: 2, age: 40 }),
    pr({ repo: "design-system", num: 61, title: "Tighten focus rings on dark surfaces", state: "MERGED", merged: true, decision: "APPROVED", approvals: 2, comments: 1, age: 50 }),
  ];

  const attention_urls = [open[1].url, open[0].url, watched_open[1].url];
  const noChange = { became_review_required: false, became_changes_requested: false, became_approved: false,
    checks_failed: false, checks_recovered: false, kicked_from_queue: false, new_comment: false, new_comment_participated: false };
  const element_changes = {
    [open[1].url]: { ...noChange, became_changes_requested: true, checks_failed: true },
    [open[0].url]: { ...noChange, new_comment: true },
    [watched_open[1].url]: { ...noChange, new_comment: true },
  };

  const fetchResult = {
    open, recently_merged, recently_closed: [],
    watched_open, watched_recently_merged: [], watched_recently_closed: [],
    attention_urls, element_changes, workflow_status: null,
    viewer_login: VIEWER,
    viewer_avatar_url: `${location.origin}/__demo/avatar.svg`,
    review_requests,
  };

  const prefs = (v) => ({ review_required: v, changes_requested: v, approved: v, checks_failed: v,
    checks_recovered: v, kicked_from_queue: v, new_comment: v, new_comment_participated: v });
  let settings = {
    poll_interval_secs: 60, use_native_notifications: false, show_recently_merged: true, merged_window_hours: 24,
    show_closed: false, closed_window_hours: 24, show_requests: true, favorite_orgs: [], favorite_repos: [],
    collapsed_accordions: [], hidden_orgs: [], hidden_repos: [], hidden_prs: [{ url: "https://github.com/tidepool/web/pull/1190", title: "Spike: evaluate new charting library" }], ignored_labels: ["dependencies"],
    requests_label_hint_dismissed: true, watched_users: ["maya-chen", "sam-okafor", "leo-martins"], watched_prs: [],
    auto_watch_commented_prs: true, group_by_repository: false, workflow_monitor_enabled: true,
    workflow_org: "tidepool", workflow_repo: "web", workflow_name: "deploy.yml", keybindings: {},
    global_toggle_shortcut: "Super+Ctrl+P", global_reload_shortcut: "Super+Ctrl+R", global_watch_shortcut: "Super+Ctrl+W",
    notification_prefs_owned: prefs(true), notification_prefs_watched: { ...prefs(false), review_required: true },
    notify_on_merged: true, notify_on_closed: false, auto_update_enabled: true, popup_screen: "primary",
    tab_order: [], notification_sound: true, notification_volume: 0.35, notification_duration_secs: 8,
  };

  const handlers = {
    get_app_version: () => "0.12.2",
    check_version_update: () => false,
    get_settings: () => structuredClone(settings),
    update_settings: ({ settings: s }) => { settings = s; return null; },
    check_auth: () => !window.__DEMO_SIGNED_OUT__,
    fetch_all_prs: () => structuredClone(fetchResult),
    get_update_status: () => ({ phase: "up_to_date", current_version: "0.12.2", latest_version: "0.12.2", error: null, checked_at: new Date().toISOString() }),
    fetch_releases: () => [],
    "plugin:window|is_focused": () => true,
  };

  // Minimal copy of @tauri-apps/api/mocks mockIPC (with event mocking).
  const callbacks = new Map();
  const listeners = new Map();
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { windowLabel: "main", label: "main" } },
    transformCallback: (cb, once = false) => {
      const id = crypto.getRandomValues(new Uint32Array(1))[0];
      callbacks.set(id, (d) => { if (once) callbacks.delete(id); return cb && cb(d); });
      return id;
    },
    unregisterCallback: (id) => callbacks.delete(id),
    runCallback: (id, d) => callbacks.get(id)?.(d),
    callbacks,
    convertFileSrc: (p) => p,
    invoke: async (cmd, args = {}) => {
      if (cmd === "plugin:event|listen") {
        const l = listeners.get(args.event) ?? [];
        listeners.set(args.event, [...l, args.handler]);
        return args.handler;
      }
      if (cmd.startsWith("plugin:event|")) return null;
      const h = handlers[cmd];
      if (!h) { console.warn("[mock] unhandled", cmd); return null; }
      return h(args);
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: (_e, id) => callbacks.delete(id) };
})();
