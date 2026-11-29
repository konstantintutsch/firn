/** The signed-in account, the settings page and the theme, shared by all pages. */

// First, so that every request to the API renews the access token.
import "/js/session.js";
import { language, plural, t, typeName } from "/js/i18n.js";
import { distanceUnit, toDistance } from "/js/units.js";

export { plural, t, typeName };

const THEME_STORAGE_KEY = "theme";
const systemDark = matchMedia("(prefers-color-scheme: dark)");
const themeListeners = [];

/** The theme's accent color, as the page shows it now. */
export const accentColor = () => getComputedStyle(document.documentElement).getPropertyValue("--accent").trim();

export function currentTheme() {
  return document.documentElement.dataset.theme ?? (systemDark.matches ? "dark" : "light");
}

/** Calls `listener` with the new theme whenever it changes. */
export function onThemeChange(listener) {
  themeListeners.push(listener);
}

let theme = currentTheme();

/** Tells the listeners if the theme changed, by a choice or with the system's. */
function notifyTheme() {
  const next = currentTheme();
  if (next === theme) return;
  theme = next;
  for (const listener of themeListeners) listener(theme);
}

systemDark.addEventListener("change", notifyTheme);

// Lets the app open offline, with the pages it saw last. See /sw.js.
navigator.serviceWorker?.register("/sw.js").catch(() => {});

/** Wires the choice between the system's, the light and the dark theme on the settings page. */
function setUpThemePicker() {
  const buttons = [...document.querySelectorAll("#theme-picker [data-theme-choice]")];
  const show = () => {
    const chosen = document.documentElement.dataset.theme ?? "system";
    for (const button of buttons) {
      button.setAttribute("aria-pressed", String(button.dataset.themeChoice === chosen));
    }
  };
  for (const button of buttons) {
    button.addEventListener("click", () => {
      const choice = button.dataset.themeChoice;
      try {
        if (choice === "system") localStorage.removeItem(THEME_STORAGE_KEY);
        else localStorage.setItem(THEME_STORAGE_KEY, choice);
      } catch {
        // Without storage the choice still applies until the page is reloaded.
      }
      if (choice === "system") delete document.documentElement.dataset.theme;
      else document.documentElement.dataset.theme = choice;
      // From /js/theme.js, which every page loads first.
      applyThemeColor();
      show();
      notifyTheme();
    });
  }
  show();
}

/** Sends a request that changes something, with the header the API requires. */
export function send(url, options = {}) {
  return fetch(url, {
    ...options,
    headers: { "X-Requested-With": "firn", ...options.headers },
  });
}

/** The API's error message, or a fallback if the answer has none. */
export async function errorMessage(response, fallback) {
  try {
    const { error } = await response.json();
    return error ? t(error) : fallback;
  } catch {
    return fallback;
  }
}

/** Shows the sign-in screen, and with `retry` a button to try reaching the API again. */
function showSignIn(message, { retry = false } = {}) {
  const screen = document.querySelector("#sign-in");
  document.querySelector("#sign-in-message").textContent = message;
  const retryButton = document.querySelector("#sign-in-retry");
  retryButton.hidden = !retry;
  retryButton.onclick = () => location.reload();
  if (!retry) setUpSignIn();
  screen.hidden = false;
  // Keeps the keyboard and screen readers out of the page behind it.
  for (const element of document.body.children) {
    if (element !== screen && element.tagName !== "SCRIPT") element.inert = true;
  }
}

/** The ways to sign in that this Firn has turned on, from the API. */
export async function authMethods() {
  const response = await fetch("/api/auth/methods");
  if (!response.ok) throw new Error(`HTTP ${response.status}`);
  return response.json();
}

/** Shows the ways to sign in on the sign-in screen, and wires the password form. */
async function setUpSignIn() {
  const form = document.querySelector("#password-sign-in");
  const oidc = document.querySelector("#sign-in-oidc");
  const message = document.querySelector("#sign-in-message");
  let methods;
  try {
    methods = await authMethods();
  } catch {
    // The provider's button still works if only the methods could not be loaded.
    methods = { oidc: true, password: false, signup: false };
  }
  const both = methods.oidc && methods.password;
  form.hidden = !methods.password;
  oidc.hidden = !methods.oidc;
  document.querySelector("#sign-in-or").hidden = !both;
  if (both) oidc.textContent = t("Sign in with single sign-on");
  if (!methods.password) return;

  const submit = form.querySelector("button[type=submit]");
  const toggle = document.querySelector("#sign-up-toggle");
  const password = form.elements.password;
  const codeForm = document.querySelector("#code-sign-in");
  let signingUp = false;
  toggle.hidden = !methods.signup;
  toggle.addEventListener("click", () => {
    signingUp = !signingUp;
    submit.textContent = t(signingUp ? "Create account" : "Sign in");
    toggle.textContent = t(signingUp ? "I already have an account" : "Create an account");
    password.autocomplete = signingUp ? "new-password" : "current-password";
    if (signingUp) password.minLength = 8;
    else password.removeAttribute("minlength");
    message.textContent = signingUp ? t("Choose a password with at least 8 characters.") : "";
  });

  /** Shows either the username and password, or only the code after a right password. */
  const showStep = (step, text = "") => {
    const code = step === "code";
    form.hidden = code;
    codeForm.hidden = !code;
    oidc.hidden = code || !methods.oidc;
    document.querySelector("#sign-in-or").hidden = code || !both;
    codeForm.elements.code.value = "";
    message.textContent = text;
    if (code) codeForm.elements.code.focus();
    else password.value = "";
  };
  document.querySelector("#code-back").addEventListener("click", () => showStep("password"));

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    submit.disabled = true;
    try {
      const response = await send(signingUp ? "/api/auth/password/signup" : "/api/auth/password/login", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ username: form.elements.username.value, password: password.value }),
      });
      // The password was right, and the account also needs a code.
      if (response.status === 202) {
        showStep("code");
        return;
      }
      if (response.ok) {
        location.reload();
        return;
      }
      const fallback = signingUp ? t("Could not create the account.") : t("Signing in did not work. Try again.");
      message.textContent = await errorMessage(response, fallback);
    } catch {
      message.textContent = t("Could not reach the API. Is it running?");
    } finally {
      submit.disabled = false;
    }
  });

  codeForm.addEventListener("submit", async (event) => {
    event.preventDefault();
    const codeSubmit = codeForm.querySelector("button[type=submit]");
    codeSubmit.disabled = true;
    try {
      const response = await send("/api/auth/password/code", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ code: codeForm.elements.code.value }),
      });
      if (response.ok) {
        location.reload();
        return;
      }
      const error = await errorMessage(response, t("Signing in did not work. Try again."));
      // After too many wrong codes or too long, the password is needed again.
      if (error === t("the sign-in expired. Enter your password again")) showStep("password", error);
      else {
        codeForm.elements.code.value = "";
        message.textContent = error;
      }
    } catch {
      message.textContent = t("Could not reach the API. Is it running?");
    } finally {
      codeSubmit.disabled = false;
    }
  });
}

let account = null;

/**
 * Resolves with the account once signed in. Without a session, it shows the
 * sign-in screen and never resolves, so the page waits there.
 */
export async function requireAccount() {
  const failed = new URLSearchParams(location.search).get("login") === "failed";
  if (failed) history.replaceState(null, "", location.pathname + location.hash);

  let response;
  try {
    response = await fetch("/api/me");
  } catch {
    showSignIn(t("Could not reach the API. Is it running?"), { retry: true });
    return new Promise(() => {});
  }
  if (response.status === 401) {
    showSignIn(failed ? t("Signing in did not work. Try again.") : "");
    return new Promise(() => {});
  }
  if (!response.ok) {
    showSignIn(await errorMessage(response, t("Could not load your account.")), { retry: true });
    return new Promise(() => {});
  }
  account = await response.json();
  document.querySelector("#account-button").hidden = false;
  return account;
}

export function hasGarminKey() {
  return account?.has_garmin_key ?? false;
}

/** Shows the account and whether it has a Garmin key on the settings page, with an optional `message`. */
function showSettings(message = "") {
  const name = account?.username || account?.name || account?.email;
  document.querySelector("#settings-account").textContent = name
    ? t("You are signed in as {name}.", { name })
    : t("Signed in");
  document.querySelector("#key-missing").hidden = hasGarminKey();
  document.querySelector("#key-saved").hidden = !hasGarminKey();
  document.querySelector("#key-remove").hidden = !hasGarminKey();
  document.querySelector("#settings-message").textContent = message;
}

/** Wires a dialog to its open and cancel buttons. Opening it clears its message. */
function setUpDialog(name) {
  const dialog = document.querySelector(`#${name}-dialog`);
  const message = document.querySelector(`#${name}-message`);
  const open = (text = "") => {
    message.textContent = text;
    dialog.showModal();
  };
  document.querySelector(`#${name}-open`).addEventListener("click", () => open());
  document.querySelector(`#${name}-cancel`).addEventListener("click", () => dialog.close());
  return { dialog, message, open };
}

/** Wires the settings page. Other pages send people here with `?key=missing` to add a key before syncing. */
export function setUpSettings() {
  setUpThemePicker();
  showSettings();
  setUpKey();
  const accountMessage = document.querySelector("#account-message");
  document.querySelector("#sign-out").addEventListener("click", async () => {
    try {
      const response = await send("/api/auth/logout", { method: "POST" });
      if (!response.ok) {
        accountMessage.textContent = await errorMessage(response, t("Could not sign out."));
        return;
      }
    } catch {
      accountMessage.textContent = t("Could not reach the API. Is it running?");
      return;
    }
    location.reload();
  });

  document.querySelector("#delete-account").addEventListener("click", async () => {
    const warning = t(
      "Delete your account? All activities, files, photos and health data in Firn are deleted for good. Your data on Garmin Connect stays.",
    );
    if (!confirm(warning)) return;
    try {
      const response = await send("/api/me", { method: "DELETE" });
      if (!response.ok) {
        accountMessage.textContent = await errorMessage(response, t("Could not delete the account."));
        return;
      }
    } catch {
      accountMessage.textContent = t("Could not reach the API. Is it running?");
      return;
    }
    location.href = "/";
  });

  setUpPassword();
  showLastSync();
}

/** Wires the dialog that saves and removes the Garmin key. */
function setUpKey() {
  const { dialog, message, open } = setUpDialog("key");
  const form = document.querySelector("#key-form");
  const input = form.elements.api_key;

  if (new URLSearchParams(location.search).get("key") === "missing") open(t("Add your Garmin key first."));

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const submit = form.querySelector("button[type=submit]");
    submit.disabled = true;
    message.textContent = t("Checking the key with Garmin…");
    try {
      const response = await send("/api/me/garmin-key", {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ api_key: input.value }),
      });
      if (response.ok) {
        account.has_garmin_key = true;
        input.value = "";
        dialog.close();
        showSettings(t("Saved. Select Sync to save your data."));
      } else {
        message.textContent = await errorMessage(response, t("Could not save the key."));
      }
    } catch {
      message.textContent = t("Could not reach the API. Is it running?");
    } finally {
      submit.disabled = false;
    }
  });

  document.querySelector("#key-remove").addEventListener("click", async () => {
    if (!confirm(t("Remove the Garmin key? Your saved data stays, but you cannot sync until you add a key again."))) {
      return;
    }
    try {
      const response = await send("/api/me/garmin-key", { method: "DELETE" });
      if (response.ok) {
        account.has_garmin_key = false;
        dialog.close();
        showSettings(t("Removed. Your saved data stays."));
      } else {
        message.textContent = await errorMessage(response, t("Could not remove the key."));
      }
    } catch {
      message.textContent = t("Could not reach the API. Is it running?");
    }
  });
}

/** Wires the username and password dialogs, if passwords are turned on. */
async function setUpPassword() {
  try {
    if (!(await authMethods()).password) return;
  } catch {
    return;
  }
  const showTotp = setUpTotpDialog();
  const showPassword = setUpPasswordDialog(showTotp);
  setUpUsernameDialog(showPassword);
}

/**
 * Wires the dialog that sets and changes the username. The username of an
 * account that signs in through single sign-on comes from the provider, which
 * links the account by it, so the button stays hidden for those.
 */
function setUpUsernameDialog(onChange) {
  const { dialog, message } = setUpDialog("username");
  const form = document.querySelector("#username-form");
  const { username, current_password: current } = form.elements;

  const show = () => {
    username.value = account.username ?? "";
    current.closest("label").hidden = !account.has_password;
    current.required = account.has_password;
  };
  show();
  dialog.addEventListener("close", () => {
    current.value = "";
    show();
  });
  document.querySelector("#username-open").hidden = !account.can_change_username;

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const submit = form.querySelector("button[type=submit]");
    submit.disabled = true;
    try {
      const response = await send("/api/me/username", {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          username: username.value,
          current_password: account.has_password ? current.value : null,
        }),
      });
      if (response.ok) {
        account.username = username.value.trim().toLowerCase();
        dialog.close();
        onChange();
        showSettings(t("Username saved."));
      } else {
        message.textContent = await errorMessage(response, t("Could not save the username."));
      }
    } catch {
      message.textContent = t("Could not reach the API. Is it running?");
    } finally {
      submit.disabled = false;
    }
  });
}

/**
 * Wires the dialog that sets, changes and removes the password, and calls
 * `onChange` after either. Returns what fills it in again.
 */
function setUpPasswordDialog(onChange) {
  const { dialog, message } = setUpDialog("password");
  const form = document.querySelector("#password-form");
  const { current_password: current, new_password: next } = form.elements;
  const submit = form.querySelector("button[type=submit]");
  const remove = document.querySelector("#password-remove");

  /** Fills the dialog in for the account as it is now. A password needs a username first. */
  const show = () => {
    const status = document.querySelector("#password-status");
    if (!account.username) {
      status.textContent = account.can_change_username
        ? t("Choose a username first.")
        : t("Your single sign-on provider gave no username, so you cannot add a password.");
    } else if (account.has_password) {
      status.textContent = t("You can sign in as {username} with your password.", { username: account.username });
    } else {
      status.textContent = t("Add a password to sign in as {username}, too.", { username: account.username });
    }
    current.closest("label").hidden = !account.has_password;
    current.required = account.has_password;
    next.disabled = !account.username;
    submit.disabled = !account.username;
    remove.hidden = !(account.has_password && account.has_oidc);
  };
  show();
  dialog.addEventListener("close", () => {
    current.value = "";
    next.value = "";
    show();
  });
  document.querySelector("#password-open").hidden = false;

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    submit.disabled = true;
    try {
      const response = await send("/api/me/password", {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({
          current_password: account.has_password ? current.value : null,
          new_password: next.value,
        }),
      });
      if (response.ok) {
        account.has_password = true;
        dialog.close();
        onChange();
        showSettings(t("Password saved. Other sessions of this account are signed out."));
      } else {
        message.textContent = await errorMessage(response, t("Could not save the password."));
      }
    } catch {
      message.textContent = t("Could not reach the API. Is it running?");
    } finally {
      submit.disabled = false;
    }
  });

  remove.addEventListener("click", async () => {
    if (!confirm(t("Remove the password? You can still sign in with single sign-on."))) return;
    try {
      const response = await send("/api/me/password", { method: "DELETE" });
      if (response.ok) {
        account.has_password = false;
        // The code only ever goes with the password.
        account.has_totp = false;
        dialog.close();
        onChange();
        showSettings(t("Password removed. Sign in with single sign-on."));
      } else {
        message.textContent = await errorMessage(response, t("Could not remove the password."));
      }
    } catch {
      message.textContent = t("Could not reach the API. Is it running?");
    }
  });

  return show;
}

/**
 * Wires the dialog that turns two-factor authentication with an authenticator
 * app on and off. It only guards the password, so the button stays hidden
 * without one. Returns what fills it in again.
 */
function setUpTotpDialog() {
  const { dialog, message } = setUpDialog("totp");
  const form = document.querySelector("#totp-form");
  const { code, current_password: current } = form.elements;
  const submit = form.querySelector("button[type=submit]");
  const button = document.querySelector("#totp-open");
  const qr = document.querySelector("#totp-qr");
  const secretText = document.querySelector("#totp-secret");
  /** Whether the server made a new secret, which it keeps until a code from it is confirmed. */
  let ready = false;

  const show = () => {
    button.hidden = !account.has_password;
    document.querySelector("#totp-status").textContent = account.has_totp
      ? t("Signing in with your password also needs a code from your authenticator app.")
      : t("Scan the QR code with an authenticator app, then enter the code it shows.");
    document.querySelector("#totp-new").hidden = account.has_totp;
    code.required = !account.has_totp;
    submit.textContent = t(account.has_totp ? "Turn off" : "Turn on");
    submit.className = account.has_totp ? "panel-button danger-button" : "primary-button";
    submit.disabled = !account.has_totp && !ready;
  };
  show();
  dialog.addEventListener("close", () => {
    code.value = "";
    current.value = "";
    ready = false;
    qr.removeAttribute("src");
    secretText.textContent = "";
    show();
  });

  button.addEventListener("click", async () => {
    if (account.has_totp) return;
    try {
      const response = await send("/api/me/totp/setup", { method: "POST" });
      if (!response.ok) {
        message.textContent = await errorMessage(response, t("Could not set up two-factor authentication."));
        return;
      }
      const setup = await response.json();
      ready = true;
      qr.src = `data:image/png;base64,${setup.qr_png}`;
      // In groups of four, which are easier to type.
      secretText.textContent = setup.secret.match(/.{1,4}/g).join(" ");
      submit.disabled = false;
    } catch {
      message.textContent = t("Could not reach the API. Is it running?");
    }
  });

  form.addEventListener("submit", async (event) => {
    event.preventDefault();
    const turningOff = account.has_totp;
    if (turningOff && !confirm(t("Turn off two-factor authentication? Your password alone signs in again."))) return;
    submit.disabled = true;
    try {
      const response = await send("/api/me/totp", {
        method: turningOff ? "DELETE" : "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(
          turningOff
            ? { current_password: current.value }
            : { code: code.value, current_password: current.value },
        ),
      });
      if (response.ok) {
        account.has_totp = !turningOff;
        dialog.close();
        showSettings(
          turningOff
            ? t("Two-factor authentication is off.")
            : t("Two-factor authentication is on. Signing in with your password also needs a code now."),
        );
      } else {
        message.textContent = await errorMessage(response, t("Could not save two-factor authentication."));
      }
    } catch {
      message.textContent = t("Could not reach the API. Is it running?");
    } finally {
      submit.disabled = false;
    }
  });

  return show;
}

/** When the last sync ended, on the settings page. */
async function showLastSync() {
  const element = document.querySelector("#last-sync");
  try {
    const response = await fetch("/api/sync");
    if (!response.ok) return;
    const { finished_at: finished, state } = await response.json();
    if (state === "running") element.textContent = t("A sync is running.");
    else if (finished) {
      const time = new Date(finished).toLocaleString(language, { dateStyle: "medium", timeStyle: "short" });
      element.textContent = t("Last sync: {time}", { time });
    } else element.textContent = t("Not synced yet.");
  } catch {
    // The rest of the page works without it.
  }
}

export function activityTitle({ name, activity_type: type }) {
  return name || typeName(type);
}

export function activityDetails({ started_at: started, distance_m: distance, duration_s: duration, location }) {
  const parts = [new Date(started).toLocaleDateString(language)];
  if (distance != null) {
    const shown = toDistance(distance).toLocaleString(language, { minimumFractionDigits: 1, maximumFractionDigits: 1 });
    parts.push(`${shown} ${distanceUnit}`);
  }
  if (duration != null) parts.push(`${Math.round(duration / 60)} min`);
  if (location) parts.push(location);
  return parts.join(" · ");
}

/** Describes the progress of a sync, for the sync status line. */
export function syncProgress(sync) {
  const { to_download: total, downloaded, failed } = sync;
  if (sync.health_to_fetch > 0) {
    const done = sync.health_fetched + sync.health_failed;
    return t("Saving health data {current} of {total}…", {
      current: Math.min(done + 1, sync.health_to_fetch),
      total: sync.health_to_fetch,
    });
  }
  if (total === 0) return t("Looking for new activities…");
  return t("Saving activity {current} of {total}…", { current: Math.min(downloaded + failed + 1, total), total });
}

export function syncResult({ state, error, downloaded, failed, health_failed: healthFailed }) {
  if (state === "failed") return t(error);
  if (state === "cancelled") return t("Sync stopped. The next sync continues where it stopped.");
  const saved =
    downloaded === 0
      ? t("No new activities.")
      : t("Saved {count}.", { count: plural(downloaded, "new activity", "new activities") });
  const problems = [];
  if (failed > 0) problems.push(plural(failed, "activity", "activities"));
  if (healthFailed > 0) problems.push(plural(healthFailed, "health data request", "health data requests"));
  if (problems.length === 0) return t("{saved} Health data is up to date.", { saved });
  return t("{saved} {problems} failed. Sync again to retry.", { saved, problems: problems.join(` ${t("and")} `) });
}

const SYNC_POLL_MS = 1000;
/** How long a successful result stays in the status line. */
const SYNC_MESSAGE_MS = 10_000;
/** Polling waits longer after each failed request, up to this. */
const SYNC_POLL_MAX_MS = 30_000;
/** After this many failed requests in a row, polling gives up until the next sync. */
const SYNC_POLL_ATTEMPTS = 10;

/**
 * Wires the sync button and status line. Calls `onFinished` after a sync ends,
 * so that the page can show the new data.
 */
export function setUpSync(onFinished) {
  const button = document.querySelector("#sync-button");
  const status = document.querySelector("#sync-status");
  let isRunning = false;
  let failures = 0;
  let clearTimer = null;

  // A bar and a stop button below the status line, on every page that syncs.
  const progressRow = document.createElement("div");
  progressRow.className = "sync-progress";
  progressRow.hidden = true;
  const progress = document.createElement("progress");
  progress.max = 1;
  progress.setAttribute("aria-label", t("Sync progress"));
  const cancel = document.createElement("button");
  cancel.type = "button";
  cancel.className = "panel-button";
  cancel.textContent = t("Stop");
  progressRow.append(progress, cancel);
  status.after(progressRow);

  cancel.addEventListener("click", async () => {
    cancel.disabled = true;
    try {
      await send("/api/sync", { method: "DELETE" });
    } catch {
      // The next poll shows whether it stopped.
    }
  });

  function showStatus(text, { fade = false } = {}) {
    clearTimeout(clearTimer);
    status.textContent = text;
    // A result fades after a while, but problems stay until the next sync.
    if (fade) clearTimer = setTimeout(() => (status.textContent = ""), SYNC_MESSAGE_MS);
  }

  function showProgress(sync) {
    progressRow.hidden = sync == null;
    cancel.disabled = false;
    if (!sync) return;
    const [done, total] =
      sync.health_to_fetch > 0
        ? [sync.health_fetched + sync.health_failed, sync.health_to_fetch]
        : [sync.downloaded + sync.failed, sync.to_download];
    if (total > 0) progress.value = done / total;
    else progress.removeAttribute("value");
  }

  async function isActive() {
    const response = await fetch("/api/sync");
    return response.ok && (await response.json()).state === "running";
  }

  /** Also runs on page load, to pick up a sync that is already running. */
  async function poll() {
    let sync;
    try {
      const response = await fetch("/api/sync");
      if (!response.ok) throw new Error(`HTTP ${response.status}`);
      sync = await response.json();
    } catch {
      // On page load no sync is known to run, so there is nothing to wait for.
      if (!isRunning) return;
      failures += 1;
      if (failures >= SYNC_POLL_ATTEMPTS) {
        isRunning = false;
        failures = 0;
        button.disabled = false;
        showProgress(null);
        showStatus(t("Lost contact with the API. Reload the page to see the sync."));
        return;
      }
      setTimeout(poll, Math.min(SYNC_POLL_MS * 2 ** failures, SYNC_POLL_MAX_MS));
      return;
    }
    failures = 0;
    if (sync.state === "running") {
      isRunning = true;
      button.disabled = true;
      showStatus(syncProgress(sync));
      showProgress(sync);
      setTimeout(poll, SYNC_POLL_MS);
    } else if (isRunning) {
      isRunning = false;
      button.disabled = false;
      showProgress(null);
      const clean = sync.state === "succeeded" && sync.failed === 0 && sync.health_failed === 0;
      showStatus(syncResult(sync), { fade: clean });
      onFinished();
    }
  }

  button.addEventListener("click", async () => {
    if (!hasGarminKey()) {
      location.href = "/settings/?key=missing";
      return;
    }
    button.disabled = true;
    showStatus(t("Starting…"));
    try {
      const response = await send("/api/sync", { method: "POST" });
      if (response.ok) {
        isRunning = true;
      } else if (response.status !== 409 || !(await isActive())) {
        button.disabled = false;
        showStatus(await errorMessage(response, t("Could not start the sync.")));
        return;
      }
      poll();
    } catch {
      button.disabled = false;
      showStatus(t("Could not start the sync. Is the API running?"));
    }
  });

  poll();
}
