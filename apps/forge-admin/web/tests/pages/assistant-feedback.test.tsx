import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { ConfigProvider } from "antd";
import { afterEach, describe, expect, it, vi } from "vitest";
import { FeedbackButtons } from "../../src/modules/ops/assistant/FeedbackButtons";

afterEach(cleanup);

describe("FeedbackButtons", () => {
  it("sends thumbs and shows the saved rating", () => {
    const onRate = vi.fn();
    const { rerender } = render(
      <ConfigProvider>
        <FeedbackButtons
          rating={null}
          upLabel="Helpful"
          downLabel="Not helpful"
          onRate={onRate}
        />
      </ConfigProvider>,
    );
    fireEvent.click(screen.getByTestId("assistant-feedback-up"));
    expect(onRate).toHaveBeenCalledWith(1);

    rerender(
      <ConfigProvider>
        <FeedbackButtons
          rating={1}
          upLabel="Helpful"
          downLabel="Not helpful"
          onRate={onRate}
        />
      </ConfigProvider>,
    );
    expect(
      screen.getByTestId("assistant-feedback-up").getAttribute("aria-pressed"),
    ).toBe("true");
    expect(
      screen.getByTestId("assistant-feedback-down").getAttribute("aria-pressed"),
    ).toBe("false");
  });

  it("disables both thumbs when busy", () => {
    render(
      <ConfigProvider>
        <FeedbackButtons
          rating={null}
          disabled
          upLabel="Helpful"
          downLabel="Not helpful"
          onRate={() => undefined}
        />
      </ConfigProvider>,
    );
    expect(
      screen.getByTestId("assistant-feedback-up").hasAttribute("disabled"),
    ).toBe(true);
    expect(
      screen.getByTestId("assistant-feedback-down").hasAttribute("disabled"),
    ).toBe(true);
  });
});
