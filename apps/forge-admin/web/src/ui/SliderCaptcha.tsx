import { CheckOutlined, LoadingOutlined, ReloadOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { client } from "@/runtime/forge-client";

export type SliderCaptchaChallenge = {
  id: string;
  background_base64: string;
  piece_base64: string;
  piece_y: number;
  width: number;
  height: number;
  piece_size: number;
};

type Props = {
  challenge: SliderCaptchaChallenge | null;
  disabled?: boolean;
  loading?: boolean;
  onRefresh: () => void;
  /** Fired after server verifies the drag; `ticket` is the login captcha_id. */
  onPassed: (ticket: string) => void;
  onFailed?: () => void;
  resetKey?: string | number;
};

const KNOB = 44;

type Phase = "idle" | "dragging" | "verifying" | "passed" | "failed";

export function SliderCaptcha({
  challenge,
  disabled,
  loading,
  onRefresh,
  onPassed,
  onFailed,
  resetKey,
}: Props) {
  const { t } = useTranslation();
  const labelId = useId();
  const trackRef = useRef<HTMLDivElement>(null);
  const dragging = useRef(false);
  const startClientX = useRef(0);
  const startOffset = useRef(0);
  const offsetRef = useRef(0);
  const [offset, setOffset] = useState(0);
  const [phase, setPhase] = useState<Phase>("idle");
  const [trackWidth, setTrackWidth] = useState(0);

  const maxOffset = challenge ? Math.max(0, challenge.width - challenge.piece_size) : 0;
  const travel = Math.max(1, trackWidth - KNOB);
  const knobX = maxOffset > 0 ? (offset / maxOffset) * travel : 0;
  const busy = disabled || loading || phase === "verifying" || phase === "passed";

  useEffect(() => {
    offsetRef.current = 0;
    setOffset(0);
    setPhase("idle");
  }, [challenge?.id, resetKey]);

  useEffect(() => {
    const el = trackRef.current;
    if (!el) return;
    const sync = () => setTrackWidth(el.clientWidth);
    sync();
    const ro = new ResizeObserver(sync);
    ro.observe(el);
    return () => ro.disconnect();
  }, [challenge?.id]);

  const clamp = useCallback(
    (value: number) => Math.min(maxOffset, Math.max(0, value)),
    [maxOffset],
  );

  const snapHome = useCallback(() => {
    setPhase("failed");
    const reduceMotion =
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (reduceMotion) {
      offsetRef.current = 0;
      setOffset(0);
      setPhase("idle");
      return;
    }
    const from = offsetRef.current;
    const started = performance.now();
    const duration = 280;
    const tick = (now: number) => {
      const t = Math.min(1, (now - started) / duration);
      const eased = 1 - (1 - t) ** 3;
      const next = from * (1 - eased);
      offsetRef.current = next;
      setOffset(next);
      if (t < 1) requestAnimationFrame(tick);
      else {
        offsetRef.current = 0;
        setOffset(0);
        setPhase("idle");
      }
    };
    requestAnimationFrame(tick);
  }, []);

  const verify = useCallback(
    async (value: number) => {
      if (!challenge) return;
      setPhase("verifying");
      try {
        const res = await client.post<{ ok: boolean; ticket?: string; reason?: string }>(
          "/auth/captcha/verify",
          { id: challenge.id, offset: Math.round(value) },
        );
        if (res.ok && res.ticket) {
          setPhase("passed");
          onPassed(res.ticket);
          return;
        }
        onFailed?.();
        snapHome();
        // Challenge was consumed on mismatch — request a fresh puzzle.
        window.setTimeout(() => onRefresh(), 320);
      } catch {
        onFailed?.();
        snapHome();
        window.setTimeout(() => onRefresh(), 320);
      }
    },
    [challenge, onFailed, onPassed, onRefresh, snapHome],
  );

  const onPointerDown = (clientX: number) => {
    if (!challenge || busy || phase === "failed") return;
    dragging.current = true;
    setPhase("dragging");
    startClientX.current = clientX;
    startOffset.current = offsetRef.current;
  };

  const onPointerMove = useCallback(
    (clientX: number) => {
      if (!dragging.current) return;
      const delta = ((clientX - startClientX.current) / travel) * maxOffset;
      const next = clamp(startOffset.current + delta);
      offsetRef.current = next;
      setOffset(next);
    },
    [clamp, maxOffset, travel],
  );

  const finishDrag = useCallback(() => {
    if (!dragging.current) return;
    dragging.current = false;
    const next = clamp(offsetRef.current);
    offsetRef.current = next;
    setOffset(next);
    if (next <= 10) {
      offsetRef.current = 0;
      setOffset(0);
      setPhase("idle");
      return;
    }
    void verify(next);
  }, [clamp, verify]);

  useEffect(() => {
    const move = (event: PointerEvent) => onPointerMove(event.clientX);
    const up = () => finishDrag();
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
    return () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
  }, [finishDrag, onPointerMove]);

  if (!challenge) {
    return (
      <div className="fa-slider-captcha fa-slider-captcha--empty" aria-busy="true">
        <div className="fa-slider-captcha-skeleton" />
      </div>
    );
  }

  return (
    <div
      className={[
        "fa-slider-captcha",
        phase === "passed" ? "is-passed" : "",
        phase === "failed" ? "is-failed" : "",
        phase === "dragging" ? "is-dragging" : "",
        phase === "verifying" ? "is-verifying" : "",
      ]
        .filter(Boolean)
        .join(" ")}
      aria-labelledby={labelId}
    >
      <div
        className="fa-slider-captcha-stage"
        style={{ aspectRatio: `${challenge.width} / ${challenge.height}` }}
      >
        <img
          className="fa-slider-captcha-bg"
          src={`data:image/png;base64,${challenge.background_base64}`}
          alt=""
          draggable={false}
        />
        <img
          className="fa-slider-captcha-piece"
          src={`data:image/png;base64,${challenge.piece_base64}`}
          alt=""
          draggable={false}
          style={{
            width: `${(challenge.piece_size / challenge.width) * 100}%`,
            top: `${(challenge.piece_y / challenge.height) * 100}%`,
            left: `${(offset / challenge.width) * 100}%`,
          }}
        />
        {phase === "idle" || phase === "failed" ? (
          <div className="fa-slider-captcha-overlay" id={labelId}>
            {t("auth.captchaOverlay")}
          </div>
        ) : null}
        {phase === "passed" ? (
          <div className="fa-slider-captcha-success" aria-live="polite">
            <CheckOutlined /> {t("auth.captchaPassed")}
          </div>
        ) : null}
        <button
          type="button"
          className="fa-slider-captcha-refresh"
          onClick={() => {
            offsetRef.current = 0;
            setOffset(0);
            setPhase("idle");
            onRefresh();
          }}
          disabled={busy}
          title={t("auth.captchaRefresh")}
          aria-label={t("auth.captchaRefresh")}
        >
          <ReloadOutlined spin={loading} />
        </button>
      </div>

      <div
        ref={trackRef}
        className="fa-slider-captcha-track"
        role="slider"
        aria-valuemin={0}
        aria-valuemax={maxOffset}
        aria-valuenow={Math.round(offset)}
        aria-valuetext={
          phase === "passed"
            ? t("auth.captchaPassed")
            : phase === "verifying"
              ? t("auth.captchaChecking")
              : t("auth.captchaHint")
        }
        tabIndex={busy ? -1 : 0}
        onKeyDown={(event) => {
          if (busy || !challenge) return;
          const step = event.shiftKey ? 12 : 4;
          if (event.key === "ArrowRight" || event.key === "ArrowUp") {
            event.preventDefault();
            const next = clamp(offsetRef.current + step);
            offsetRef.current = next;
            setOffset(next);
          } else if (event.key === "ArrowLeft" || event.key === "ArrowDown") {
            event.preventDefault();
            const next = clamp(offsetRef.current - step);
            offsetRef.current = next;
            setOffset(next);
          } else if (event.key === "Enter" || event.key === " ") {
            event.preventDefault();
            const next = clamp(offsetRef.current);
            if (next > 10) void verify(next);
          }
        }}
      >
        <div
          className="fa-slider-captcha-fill"
          style={{ width: `${KNOB + knobX}px` }}
        />
        <div className="fa-slider-captcha-hint">
          {phase === "passed"
            ? t("auth.captchaPassed")
            : phase === "verifying"
              ? t("auth.captchaChecking")
              : t("auth.captchaHint")}
        </div>
        <button
          type="button"
          className="fa-slider-captcha-knob"
          style={{ transform: `translate3d(${knobX}px,0,0)` }}
          disabled={busy}
          aria-label={t("auth.captchaHint")}
          onPointerDown={(event) => {
            event.preventDefault();
            event.currentTarget.setPointerCapture(event.pointerId);
            onPointerDown(event.clientX);
          }}
        >
          {phase === "passed" ? (
            <CheckOutlined />
          ) : phase === "verifying" ? (
            <LoadingOutlined />
          ) : (
            <span className="fa-slider-captcha-arrows" aria-hidden>
              ››
            </span>
          )}
        </button>
      </div>
    </div>
  );
}
