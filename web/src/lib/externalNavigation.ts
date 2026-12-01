/**
 * Send the whole browser to another site (a full document navigation, not a router push).
 * Its own module so tests can replace it — jsdom implements neither navigation nor a
 * spy-able `window.location`. Callers validate the URL first (e.g. `safeClientRedirect`).
 */
export function leaveSite(url: string): void {
  window.location.assign(url)
}
