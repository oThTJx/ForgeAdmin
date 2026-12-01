import { authApi } from "./forge-client";

/** Identity cache + GET coalescing live in the shared auth client. */
export const invalidateMeCache = authApi.invalidateMe;

export function fetchMe() {
  return authApi.me();
}
