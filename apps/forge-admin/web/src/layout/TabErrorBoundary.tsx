/* eslint-disable react-refresh/only-export-components */
import { Button } from "antd";
import { Component, type ErrorInfo, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

type Props = {
  /** Changing this (e.g. tab refresh remount key) clears a captured error. */
  resetKey: string;
  onRetry?: () => void;
  children: ReactNode;
};

type State = { error: Error | null };

export class TabErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("tab pane crashed", error, info);
  }

  componentDidUpdate(previous: Props) {
    if (previous.resetKey !== this.props.resetKey && this.state.error) {
      this.setState({ error: null });
    }
  }

  private retry = () => {
    this.setState({ error: null });
    this.props.onRetry?.();
  };

  render() {
    if (!this.state.error) return this.props.children;
    return <TabErrorFallback onRetry={this.retry} />;
  }
}

function TabErrorFallback({ onRetry }: { onRetry: () => void }) {
  const { t } = useTranslation();
  return (
    <div className="fa-state-page">
      <div className="fa-state-panel" role="alert">
        <h1>{t("states.pageErrorTitle")}</h1>
        <p>{t("states.pageErrorBody")}</p>
        <Button type="primary" onClick={onRetry}>
          {t("common.retry")}
        </Button>
      </div>
    </div>
  );
}
