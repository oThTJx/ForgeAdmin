import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

type FakeWs = {
  readyState: number;
  onmessage: ((ev: MessageEvent) => void) | null;
  onerror: ((ev: Event) => void) | null;
  onclose: ((ev: CloseEvent) => void) | null;
  close: ReturnType<typeof vi.fn>;
  addEventListener: ReturnType<typeof vi.fn>;
};

const CONNECTING = 0;
const OPEN = 1;

describe("subscribeRealtimeInbox", () => {
  let sockets: FakeWs[];
  let WebSocketMock: ReturnType<typeof vi.fn>;

  beforeEach(() => {
    sockets = [];
    WebSocketMock = vi.fn(function MockWebSocket(this: FakeWs) {
      this.readyState = CONNECTING;
      this.onmessage = null;
      this.onerror = null;
      this.onclose = null;
      this.close = vi.fn();
      this.addEventListener = vi.fn((type: string, handler: () => void) => {
        if (type === "open") {
          queueMicrotask(() => handler());
        }
      });
      sockets.push(this);
    });
    Object.assign(WebSocketMock, { CONNECTING, OPEN });
    vi.stubGlobal("WebSocket", WebSocketMock);
    vi.resetModules();
  });

  afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("reuses one socket across Strict Mode unsubscribe→resubscribe", async () => {
    const { subscribeRealtimeInbox } = await import("@/runtime/realtime-ws");
    const a = vi.fn();
    const b = vi.fn();

    const unsub1 = subscribeRealtimeInbox(a);
    expect(WebSocketMock).toHaveBeenCalledTimes(1);

    // Strict Mode cleanup
    unsub1();
    // Remount before the deferred teardown microtask
    const unsub2 = subscribeRealtimeInbox(b);
    expect(WebSocketMock).toHaveBeenCalledTimes(1);

    await Promise.resolve();
    expect(sockets[0]?.close).not.toHaveBeenCalled();

    unsub2();
    await Promise.resolve();
    expect(sockets[0]?.addEventListener).toHaveBeenCalledWith(
      "open",
      expect.any(Function),
      { once: true },
    );
  });
});
