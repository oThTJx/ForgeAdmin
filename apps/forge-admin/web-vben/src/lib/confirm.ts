import { reactive } from "vue";

type ConfirmOptions = {
  title: string;
  description?: string;
  confirmText?: string;
  danger?: boolean;
};

type ConfirmState = ConfirmOptions & {
  open: boolean;
  resolve: ((value: boolean) => void) | null;
};

export const confirmState = reactive<ConfirmState>({
  open: false,
  title: "",
  description: "",
  confirmText: "",
  danger: false,
  resolve: null,
});

export function confirm(options: ConfirmOptions): Promise<boolean> {
  return new Promise((resolve) => {
    Object.assign(confirmState, {
      open: true,
      title: options.title,
      description: options.description ?? "",
      confirmText: options.confirmText ?? "",
      danger: options.danger ?? false,
      resolve,
    });
  });
}

export function resolveConfirm(value: boolean) {
  confirmState.resolve?.(value);
  confirmState.resolve = null;
  confirmState.open = false;
}
