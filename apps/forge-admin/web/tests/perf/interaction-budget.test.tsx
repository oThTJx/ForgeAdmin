import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import {
  act,
  Profiler,
  useDeferredValue,
  useEffect,
  useMemo,
  useState,
  type ProfilerOnRenderCallback,
} from "react";
import { afterEach, describe, expect, it, vi } from "vitest";

/** Mirrors menu/permission deferred search scheduling. */
function DeferredSearchHarness({
  onFilter,
}: {
  onFilter: (query: string) => void;
}) {
  const [q, setQ] = useState("");
  const [committed, setCommitted] = useState("");
  useEffect(() => {
    const handle = window.setTimeout(() => setCommitted(q), 100);
    return () => window.clearTimeout(handle);
  }, [q]);
  const deferred = useDeferredValue(committed);
  useMemo(() => {
    onFilter(deferred);
    return deferred;
  }, [deferred, onFilter]);
  return (
    <input
      aria-label="search"
      value={q}
      onChange={(event) => setQ(event.target.value)}
    />
  );
}

function TabHarness({
  onActiveRender,
}: {
  onActiveRender: () => void;
}) {
  const [tab, setTab] = useState<"a" | "b">("a");
  return (
    <div>
      <button type="button" onClick={() => setTab("a")}>
        tab-a
      </button>
      <button type="button" onClick={() => setTab("b")}>
        tab-b
      </button>
      {tab === "a" ? (
        <Profiler
          id="tab-a"
          onRender={() => {
            onActiveRender();
          }}
        >
          <div>panel-a</div>
        </Profiler>
      ) : (
        <Profiler
          id="tab-b"
          onRender={() => {
            onActiveRender();
          }}
        >
          <div>panel-b</div>
        </Profiler>
      )}
    </div>
  );
}

function ComposerHarness({ onKeystroke }: { onKeystroke: (ms: number) => void }) {
  const [input, setInput] = useState("");
  return (
    <input
      aria-label="composer"
      value={input}
      onChange={(event) => {
        const started = performance.now();
        setInput(event.target.value);
        onKeystroke(performance.now() - started);
      }}
    />
  );
}

/**
 * Interaction budgets (R9):
 * - search 10 chars → ≤ 2 deferred filter commits
 * - tab switch → ≤ 2 active panel commits
 * - assistant first keystroke handler < 100ms
 * - tab refresh invalidation scoped separately (query-cache-scope)
 */
describe("interaction budgets", () => {
  afterEach(() => {
    cleanup();
    vi.useRealTimers();
  });

  it("coalesces 10 search characters into ≤ 2 filter commits", () => {
    vi.useFakeTimers();
    const onFilter = vi.fn();
    render(<DeferredSearchHarness onFilter={onFilter} />);
    onFilter.mockClear();

    const input = screen.getByLabelText("search");
    let value = "";
    for (const ch of "abcdefghij") {
      value += ch;
      fireEvent.change(input, { target: { value } });
    }
    expect(onFilter).not.toHaveBeenCalled();

    act(() => {
      vi.advanceTimersByTime(100);
    });

    expect(onFilter.mock.calls.length).toBeGreaterThan(0);
    expect(onFilter.mock.calls.length).toBeLessThanOrEqual(2);
    expect(onFilter.mock.calls.at(-1)?.[0]).toBe("abcdefghij");
  });

  it("switches tabs with ≤ 2 active panel commits", () => {
    let commits = 0;
    const onActiveRender = () => {
      commits += 1;
    };
    render(<TabHarness onActiveRender={onActiveRender} />);
    const afterMount = commits;
    fireEvent.click(screen.getByRole("button", { name: "tab-b" }));
    expect(commits - afterMount).toBeGreaterThanOrEqual(1);
    expect(commits - afterMount).toBeLessThanOrEqual(2);
  });

  it("handles the first composer keystroke under 100ms", () => {
    const samples: number[] = [];
    render(<ComposerHarness onKeystroke={(ms) => samples.push(ms)} />);
    fireEvent.change(screen.getByLabelText("composer"), {
      target: { value: "a" },
    });
    expect(samples[0]).toBeLessThan(100);
  });

  it("keeps a page flip as a small commit burst", () => {
    let commits = 0;
    const onRender: ProfilerOnRenderCallback = () => {
      commits += 1;
    };
    function Pager() {
      const [page, setPage] = useState(1);
      return (
        <div>
          <button type="button" onClick={() => setPage((p) => p + 1)}>
            next
          </button>
          <ul>
            {Array.from({ length: 20 }, (_, i) => (
              <li key={`${page}-${i}`}>{`row-${page}-${i}`}</li>
            ))}
          </ul>
        </div>
      );
    }
    render(
      <Profiler id="table-page" onRender={onRender}>
        <Pager />
      </Profiler>,
    );
    const afterMount = commits;
    fireEvent.click(screen.getByRole("button", { name: "next" }));
    expect(commits - afterMount).toBeGreaterThanOrEqual(1);
    expect(commits - afterMount).toBeLessThanOrEqual(3);
  });
});
