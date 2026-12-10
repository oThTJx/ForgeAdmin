import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { Profiler, useState, type ProfilerOnRenderCallback } from "react";
import { afterEach, describe, expect, it } from "vitest";

function SearchHarness() {
  const [q, setQ] = useState("");
  const filtered = ["alpha", "bravo", "charlie", "delta", "echo"].filter((item) =>
    item.includes(q.toLowerCase()),
  );
  return (
    <div>
      <input
        aria-label="search"
        value={q}
        onChange={(event) => setQ(event.target.value)}
      />
      <ul>
        {filtered.map((item) => (
          <li key={item}>{item}</li>
        ))}
      </ul>
    </div>
  );
}

function PagerHarness() {
  const [page, setPage] = useState(1);
  const rows = Array.from({ length: 20 }, (_, i) => `row-${page}-${i}`);
  return (
    <div>
      <button type="button" onClick={() => setPage((p) => p + 1)}>
        next
      </button>
      <ul>
        {rows.map((row) => (
          <li key={row}>{row}</li>
        ))}
      </ul>
    </div>
  );
}

/**
 * Lightweight interaction budgets used as a before/after ratchet.
 * Absolute durations vary by machine; commit counts are the durable signal.
 */
describe("interaction budget baseline", () => {
  afterEach(() => {
    cleanup();
  });

  it("records search input commit counts for 10 characters", () => {
    let commits = 0;
    const onRender: ProfilerOnRenderCallback = () => {
      commits += 1;
    };

    render(
      <Profiler id="menu-search-10" onRender={onRender}>
        <SearchHarness />
      </Profiler>,
    );
    const afterMount = commits;

    const input = screen.getByLabelText("search");
    let value = "";
    for (const ch of "abcdefghij") {
      value += ch;
      fireEvent.change(input, { target: { value } });
    }

    const typedCommits = commits - afterMount;
    expect(typedCommits).toBeGreaterThanOrEqual(10);
    // Unoptimized controlled filter: roughly one commit per keystroke.
    expect(typedCommits).toBeLessThanOrEqual(12);
  });

  it("records table page flips as a small commit burst", () => {
    let commits = 0;
    const onRender: ProfilerOnRenderCallback = () => {
      commits += 1;
    };

    render(
      <Profiler id="table-page" onRender={onRender}>
        <PagerHarness />
      </Profiler>,
    );
    const afterMount = commits;
    fireEvent.click(screen.getByRole("button", { name: "next" }));
    expect(commits - afterMount).toBeGreaterThanOrEqual(1);
    expect(commits - afterMount).toBeLessThanOrEqual(3);
  });
});
