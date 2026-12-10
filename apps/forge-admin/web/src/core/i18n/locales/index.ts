import type { Locale } from "@/core/platform/types";

import zh_common from "./zh/common";
import zh_system from "./zh/system";
import zh_monitor from "./zh/monitor";
import zh_ops from "./zh/ops";
import zh_infra from "./zh/infra";
import zh_biz from "./zh/biz";
import zh_ai from "./zh/ai";
import en_common from "./en/common";
import en_system from "./en/system";
import en_monitor from "./en/monitor";
import en_ops from "./en/ops";
import en_infra from "./en/infra";
import en_biz from "./en/biz";
import en_ai from "./en/ai";

const zh = {
  ...zh_common,
  ...zh_system,
  ...zh_monitor,
  ...zh_ops,
  ...zh_infra,
  ...zh_biz,
  ...zh_ai,
} as const;

const en = {
  ...en_common,
  ...en_system,
  ...en_monitor,
  ...en_ops,
  ...en_infra,
  ...en_biz,
  ...en_ai,
} as const;

export type Dict = typeof zh;

export const dictionaries: Record<Locale, Dict> = {
  "zh-CN": zh,
  "en-US": en,
};

export { zh, en };
