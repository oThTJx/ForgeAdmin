/**
 * Cross-tab session generation: shell/tenant/product switches bump a token so
 * other tabs can detect stale context and prompt a reload.
 */

const STORAGE_KEY = "forge_session_generation";
const CHANNEL = "forge-session-generation";

export type SessionGenerationListener = (generation: string) => void;

export function readSessionGeneration(): string | null {
  try {
    return sessionStorage.getItem(STORAGE_KEY);
  } catch {
    return null;
  }
}

export function bumpSessionGeneration(): string {
  const next = `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;
  try {
    sessionStorage.setItem(STORAGE_KEY, next);
    localStorage.setItem(STORAGE_KEY, next);
  } catch {
    /* private mode */
  }
  try {
    const channel = new BroadcastChannel(CHANNEL);
    channel.postMessage({ generation: next });
    channel.close();
  } catch {
    /* BroadcastChannel unavailable */
  }
  return next;
}

/** Subscribe to generation changes from other tabs (storage + BroadcastChannel). */
export function subscribeSessionGeneration(
  listener: SessionGenerationListener,
): () => void {
  const onStorage = (event: StorageEvent) => {
    if (event.key !== STORAGE_KEY || !event.newValue) return;
    listener(event.newValue);
  };
  window.addEventListener("storage", onStorage);

  let channel: BroadcastChannel | null = null;
  try {
    channel = new BroadcastChannel(CHANNEL);
    channel.onmessage = (event: MessageEvent<{ generation?: string }>) => {
      const generation = event.data?.generation;
      if (typeof generation === "string" && generation) {
        listener(generation);
      }
    };
  } catch {
    channel = null;
  }

  return () => {
    window.removeEventListener("storage", onStorage);
    channel?.close();
  };
}
