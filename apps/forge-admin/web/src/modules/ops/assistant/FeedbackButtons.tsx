import { Button, Space } from "antd";

export type FeedbackRating = 1 | -1;

export type FeedbackButtonsProps = {
  rating: FeedbackRating | null;
  disabled?: boolean;
  upLabel: string;
  downLabel: string;
  onRate: (rating: FeedbackRating) => void;
};

export function FeedbackButtons({
  rating,
  disabled,
  upLabel,
  downLabel,
  onRate,
}: FeedbackButtonsProps) {
  return (
    <Space size="small" data-testid="assistant-feedback">
      <Button
        type={rating === 1 ? "primary" : "default"}
        size="small"
        disabled={disabled}
        data-testid="assistant-feedback-up"
        aria-pressed={rating === 1}
        onClick={() => onRate(1)}
      >
        {upLabel}
      </Button>
      <Button
        type={rating === -1 ? "primary" : "default"}
        size="small"
        disabled={disabled}
        data-testid="assistant-feedback-down"
        aria-pressed={rating === -1}
        onClick={() => onRate(-1)}
      >
        {downLabel}
      </Button>
    </Space>
  );
}
