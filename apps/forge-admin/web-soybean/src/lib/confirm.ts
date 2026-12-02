import { tr } from "../forge-store";
import { useDialog } from "naive-ui";

export type ConfirmOptions = {
  title: string;
  content?: string;
  positive?: string;
  danger?: boolean;
};

export function useConfirmAction() {
  const dialog = useDialog();
  return (options: ConfirmOptions): Promise<boolean> =>
    new Promise((resolve) => {
      let settled = false;
      const done = (value: boolean) => {
        if (settled) return;
        settled = true;
        resolve(value);
      };
      dialog.warning({
        title: options.title,
        content: options.content,
        positiveText: options.positive ?? tr("common.confirm"),
        negativeText: tr("common.cancel"),
        positiveButtonProps: options.danger ? { type: "error" } : undefined,
        onPositiveClick: () => done(true),
        onNegativeClick: () => done(false),
        onMaskClick: () => done(false),
        onClose: () => done(false),
      });
    });
}
