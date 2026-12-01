/* eslint-disable react-refresh/only-export-components */
import { createContext, useCallback, useContext, useRef, useState, type ReactNode } from "react";
import { useAdmin } from "../lib/admin";
import {
  Button,
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "./ui";

type ConfirmOptions = {
  title: string;
  description?: string;
  confirmText?: string;
  danger?: boolean;
};

type ConfirmCtx = { confirm: (options: ConfirmOptions) => Promise<boolean> };

const Ctx = createContext<ConfirmCtx | null>(null);

export function ConfirmProvider({ children }: { children: ReactNode }) {
  const { tr } = useAdmin();
  const [state, setState] = useState<(ConfirmOptions & { open: boolean }) | null>(null);
  const resolver = useRef<((value: boolean) => void) | null>(null);

  const confirm = useCallback((options: ConfirmOptions) => {
    return new Promise<boolean>((resolve) => {
      resolver.current = resolve;
      setState({ ...options, open: true });
    });
  }, []);

  const close = (value: boolean) => {
    resolver.current?.(value);
    resolver.current = null;
    setState((prev) => (prev ? { ...prev, open: false } : prev));
  };

  return (
    <Ctx.Provider value={{ confirm }}>
      {children}
      <Dialog open={Boolean(state?.open)} onOpenChange={(open) => (!open ? close(false) : null)}>
        <DialogContent hideClose className="max-w-md">
          <DialogHeader>
            <DialogTitle>{state?.title}</DialogTitle>
            {state?.description ? <DialogDescription>{state.description}</DialogDescription> : null}
          </DialogHeader>
          <DialogFooter>
            <Button variant="outline" onClick={() => close(false)}>
              {tr("common.cancel")}
            </Button>
            <Button variant={state?.danger ? "destructive" : "default"} onClick={() => close(true)}>
              {state?.confirmText ?? tr("common.confirm")}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Ctx.Provider>
  );
}

export function useConfirm() {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error("useConfirm must be used inside ConfirmProvider");
  return ctx.confirm;
}
