/**
 * Client-side "maybe signed in" hint.
 *
 * Session cookie is HttpOnly, so the SPA cannot inspect it. Without a hint,
 * Refine `<Authenticated>` would always probe `GET /auth/me` and print a red
 * 401 on every guest visit (including `/login`). The hint lets cold guests
 * skip the probe; only browsers that previously signed in call `/auth/me`.
 */
const KEY = "forge_authed";

export function hasSessionHint(): boolean {
  try {
    return localStorage.getItem(KEY) === "1";
  } catch {
    return false;
  }
}

export function markSessionHint(): void {
  try {
    localStorage.setItem(KEY, "1");
  } catch {
    /* private mode */
  }
}

export function clearSessionHint(): void {
  try {
    localStorage.removeItem(KEY);
  } catch {
    /* private mode */
  }
}
