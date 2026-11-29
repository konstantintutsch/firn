/**
 * Keeps the short-lived access token fresh. When the API answers 401 because
 * it expired, the request gets a new one with the refresh token and is sent
 * once more. A timer also renews it shortly before it expires, for the images
 * and downloads that the browser loads by itself.
 *
 * Every page imports this first, through /js/account.js, so that all its
 * requests go through the renewing `fetch`.
 */

/** When the access token expires, in milliseconds since 1970, shared by all tabs. */
const EXPIRY_KEY = "access-expires";
/** How long before it expires the access token is renewed, in milliseconds. */
const MARGIN = 60_000;

const nativeFetch = window.fetch.bind(window);
let refreshing = null;
let timer;

function storedExpiry() {
  try {
    return Number(localStorage.getItem(EXPIRY_KEY)) || 0;
  } catch {
    return 0;
  }
}

function storeExpiry(expires) {
  try {
    if (expires) localStorage.setItem(EXPIRY_KEY, String(expires));
    else localStorage.removeItem(EXPIRY_KEY);
  } catch {}
}

function schedule(expires) {
  clearTimeout(timer);
  timer = setTimeout(refresh, Math.max(0, expires - MARGIN - Date.now()));
}

/** Resolves with whether there is a new access token. Calls at the same time share one request. */
function refresh() {
  refreshing ??= (async () => {
    try {
      const response = await nativeFetch("/api/auth/refresh", {
        method: "POST",
        headers: { "X-Requested-With": "firn" },
      });
      if (!response.ok) {
        // Without a session, nothing is left to renew.
        if (response.status === 401) storeExpiry(0);
        return false;
      }
      const { expires_in: expiresIn } = await response.json();
      const expires = Date.now() + expiresIn * 1000;
      storeExpiry(expires);
      schedule(expires);
      return true;
    } catch {
      return false;
    } finally {
      refreshing = null;
    }
  })();
  return refreshing;
}

/** Whether an access token can let the request through. Signing in needs none. */
function renewable(input) {
  // The body of a Request can only be sent once.
  if (input instanceof Request) return false;
  const url = new URL(input, location.href);
  return url.origin === location.origin && url.pathname.startsWith("/api/") && !url.pathname.startsWith("/api/auth/");
}

window.fetch = async (input, init) => {
  const response = await nativeFetch(input, init);
  if (response.status !== 401 || !renewable(input) || !(await refresh())) return response;
  return nativeFetch(input, init);
};

// Right after signing in through the provider, nothing says when the token expires yet.
const expires = storedExpiry();
if (expires - MARGIN > Date.now()) schedule(expires);
else refresh();

// Timers wait longer in tabs in the background, or not at all on a sleeping computer.
document.addEventListener("visibilitychange", () => {
  const expires = storedExpiry();
  if (document.visibilityState === "visible" && expires && expires - MARGIN <= Date.now()) refresh();
});
