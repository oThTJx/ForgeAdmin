/**
 * Shared `/realtime/ws` client for the Admin shell.
 *
 * One socket per browser tab, refcounted across subscribers. Teardown is
 * deferred by a microtask so React Strict Mode's mount→cleanup→remount does
 * not close a CONNECTING socket (and spam the console) before the remount
 * re-subscribes.
 */

type Listener = () => void;

type SharedSocket = {
  ws: WebSocket;
  listeners: Set<Listener>;
  retry: number | undefined;
  stop: boolean;
};

let shared: SharedSocket | null = null;

function realtimeWsUrl(): string {
  const proto = window.location.protocol === "https:" ? "wss" : "ws";
  return `${proto}://${window.location.host}/realtime/ws`;
}

function notify(socket: SharedSocket) {
  for (const listener of socket.listeners) {
    try {
      listener();
    } catch {
      /* subscriber errors must not tear down the hub */
    }
  }
}

function openSocket(): SharedSocket {
  const socket: SharedSocket = {
    ws: new WebSocket(realtimeWsUrl()),
    listeners: new Set(),
    retry: undefined,
    stop: false,
  };

  socket.ws.onmessage = () => notify(socket);
  socket.ws.onerror = () => {
    // Force close so onclose schedules a single retry path.
    if (socket.ws.readyState === WebSocket.OPEN) {
      socket.ws.close();
    }
  };
  socket.ws.onclose = () => {
    if (socket.retry) window.clearTimeout(socket.retry);
    socket.retry = undefined;
    if (shared === socket) shared = null;
    if (socket.stop || socket.listeners.size === 0) return;
    socket.retry = window.setTimeout(() => {
      if (socket.listeners.size === 0) return;
      const next = openSocket();
      for (const listener of socket.listeners) next.listeners.add(listener);
      shared = next;
    }, 15_000);
  };

  return socket;
}

function disposeSocket(socket: SharedSocket) {
  socket.stop = true;
  if (socket.retry) window.clearTimeout(socket.retry);
  socket.retry = undefined;
  socket.ws.onmessage = null;
  socket.ws.onerror = null;
  socket.ws.onclose = null;
  const { readyState } = socket.ws;
  if (readyState === WebSocket.OPEN) {
    socket.ws.close();
  } else if (readyState === WebSocket.CONNECTING) {
    // Closing while CONNECTING logs a browser warning; wait for open first.
    socket.ws.addEventListener("open", () => socket.ws.close(), { once: true });
  }
  if (shared === socket) shared = null;
}

/** Subscribe to inbox push events. Returns an unsubscribe function. */
export function subscribeRealtimeInbox(listener: Listener): () => void {
  if (!shared || shared.stop) {
    shared = openSocket();
  }
  shared.listeners.add(listener);

  return () => {
    const socket = shared;
    if (!socket) return;
    socket.listeners.delete(listener);
    if (socket.listeners.size > 0) return;
    // Survive Strict Mode remount: remount re-subscribes in the same turn.
    queueMicrotask(() => {
      if (shared === socket && socket.listeners.size === 0) {
        disposeSocket(socket);
      }
    });
  };
}
