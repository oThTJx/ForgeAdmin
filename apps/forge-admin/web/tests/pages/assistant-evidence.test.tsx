import { cleanup, render, screen } from "@testing-library/react";
import { ConfigProvider } from "antd";
import { MemoryRouter } from "react-router";
import { afterEach, describe, expect, it } from "vitest";
import { CitationCard } from "../../src/modules/ops/assistant/CitationCard";
import {
  buildToolTimeline,
  ToolTimeline,
} from "../../src/modules/ops/assistant/ToolTimeline";

afterEach(cleanup);

describe("assistant evidence timeline", () => {
  it("builds two citation cards from a KB tool_result", () => {
    const items = buildToolTimeline([
      {
        kind: "tool_call_started",
        payload: {
          tool_call_key: "turn:1:call:c1",
          tool: { name: "docs.search" },
        },
      },
      {
        kind: "tool_result",
        payload: {
          tool_call_key: "turn:1:call:c1",
          output: {
            tool: "docs.search",
            status: "ok",
            summary: "2 citation(s)",
            citations: [
              {
                path: "docs/a.md",
                version: "aaa",
                heading: "A",
                char_offset: 0,
                snippet: "alpha",
              },
              {
                path: "docs/b.md",
                version: "bbb",
                heading: "B",
                char_offset: 1,
                snippet: "beta",
              },
            ],
          },
        },
      },
    ]);
    expect(items).toHaveLength(1);
    expect(items[0]!.citations).toHaveLength(2);

    render(
      <MemoryRouter>
        <ConfigProvider>
          <ToolTimeline
            items={items}
            titleLabel="Tools"
            emptyLabel="empty"
            failedLabel="failed"
            headingFallback="Excerpt"
            decisionApprovedLabel="approved"
            decisionRejectedLabel="rejected"
          />
        </ConfigProvider>
      </MemoryRouter>,
    );
    expect(screen.getAllByTestId("assistant-citation-card")).toHaveLength(2);
    expect(screen.getByText("docs/a.md")).toBeTruthy();
    expect(screen.getByText("docs/b.md")).toBeTruthy();
  });

  it("shows failed status and no citation cards", () => {
    const items = buildToolTimeline([
      {
        kind: "tool_result",
        payload: {
          tool_call_key: "k1",
          output: {
            tool: "docs.search",
            status: "failed",
            summary: "boom",
            citations: [
              {
                path: "docs/a.md",
                version: "1",
                snippet: "x",
                char_offset: 0,
              },
            ],
          },
        },
      },
    ]);
    expect(items[0]!.status).toBe("failed");
    expect(items[0]!.citations).toHaveLength(0);

    render(
      <MemoryRouter>
        <ConfigProvider>
          <ToolTimeline
            items={items}
            titleLabel="Tools"
            emptyLabel="empty"
            failedLabel="failed"
            headingFallback="Excerpt"
            decisionApprovedLabel="approved"
            decisionRejectedLabel="rejected"
          />
        </ConfigProvider>
      </MemoryRouter>,
    );
    expect(screen.queryAllByTestId("assistant-citation-card")).toHaveLength(0);
    expect(screen.getByText(/failed/)).toBeTruthy();
  });

  it("renders no citation card when citations are empty", () => {
    render(
      <MemoryRouter>
        <ConfigProvider>
          <ToolTimeline
            items={[
              {
                toolCallKey: "k1",
                tool: "echo",
                status: "ok",
                summary: "ok",
                citations: [],
              },
            ]}
            titleLabel="Tools"
            emptyLabel="empty"
            failedLabel="failed"
            headingFallback="Excerpt"
            decisionApprovedLabel="approved"
            decisionRejectedLabel="rejected"
          />
        </ConfigProvider>
      </MemoryRouter>,
    );
    expect(screen.queryAllByTestId("assistant-citation-card")).toHaveLength(0);
  });

  it("CitationCard links to the KB path query", () => {
    render(
      <MemoryRouter>
        <ConfigProvider>
          <CitationCard
            citation={{
              path: "docs/kb/faq.md",
              version: "abcdef12zzzz",
              heading: "FAQ",
              char_offset: 0,
              snippet: "hello",
            }}
            headingFallback="Excerpt"
          />
        </ConfigProvider>
      </MemoryRouter>,
    );
    const link = screen.getByRole("link", { name: "docs/kb/faq.md" });
    expect(link.getAttribute("href")).toContain("/ops/kb?path=");
    expect(link.getAttribute("href")).toContain(encodeURIComponent("docs/kb/faq.md"));
  });
});
