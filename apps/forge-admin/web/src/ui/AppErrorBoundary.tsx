import { ReloadOutlined } from "@ant-design/icons";
import { Button } from "antd";
import { Component, type ErrorInfo, type ReactNode } from "react";
import { useTranslation } from "react-i18next";

type BoundaryProps = {
  children: ReactNode;
  fallback: (error: Error) => ReactNode;
  resetKey?: string;
};

type BoundaryState = {
  error: Error | null;
};

class BoundaryCore extends Component<BoundaryProps, BoundaryState> {
  state: BoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): BoundaryState {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Admin route render failed", error, info.componentStack);
  }

  componentDidUpdate(previous: BoundaryProps) {
    if (this.state.error && previous.resetKey !== this.props.resetKey) {
      this.setState({ error: null });
    }
  }

  render() {
    return this.state.error ? this.props.fallback(this.state.error) : this.props.children;
  }
}

export function AppErrorBoundary({
  children,
  resetKey,
}: {
  children: ReactNode;
  resetKey?: string;
}) {
  const { t } = useTranslation();
  return (
    <BoundaryCore
      resetKey={resetKey}
      fallback={() => (
        <div className="fa-state-page" role="alert">
          <div className="fa-state-panel">
            <h1>{t("states.renderErrorTitle")}</h1>
            <p>{t("states.renderErrorBody")}</p>
            <Button
              type="primary"
              icon={<ReloadOutlined aria-hidden="true" />}
              aria-label={t("states.reload")}
              onClick={() => window.location.reload()}
            >
              {t("states.reload")}
            </Button>
          </div>
        </div>
      )}
    >
      {children}
    </BoundaryCore>
  );
}
