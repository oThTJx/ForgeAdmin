import type { MenuNode, MenuWrite } from "@/admin/menu/model";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { App } from "antd";
import { useCallback } from "react";
import { useTranslation } from "react-i18next";
import { client } from "@/runtime/forge-client";
import { useMenus } from "@/runtime/menu-context";
import { MENUS_KEY } from "./menu-admin-model";

export function useMenusList() {
  return useQuery({
    queryKey: MENUS_KEY,
    queryFn: async () => {
      const body = await client.get<{ data: MenuNode[] }>("/admin/menus");
      return body.data ?? [];
    },
    // Keep-alive tabs use React Activity: hidden panes pause Effects, and
    // becoming active again re-runs them (observer remount). Default
    // staleTime=0 would refetch on every tab switch. Mutations already
    // invalidate; the page refresh button still calls refetch().
    staleTime: Infinity,
    refetchOnMount: false,
    refetchOnWindowFocus: false,
  });
}

export function useMenuMutations() {
  const queryClient = useQueryClient();
  const { message } = App.useApp();
  const { t } = useTranslation();
  const { reload } = useMenus();

  const invalidate = useCallback(async () => {
    await queryClient.invalidateQueries({ queryKey: MENUS_KEY });
    // The role editor grants nodes from `/admin/permission-tree`; a new or
    // re-coded node must show up there without a reload.
    await queryClient.invalidateQueries({ queryKey: ["admin", "permission-tree"] });
    await reload();
  }, [queryClient, reload]);

  const save = useMutation({
    mutationFn: async (input: { id?: string; body: MenuWrite }) => {
      if (input.id) {
        await client.put(`/admin/menus/${encodeURIComponent(input.id)}`, input.body);
        return input.id;
      }
      const created = await client.post<{ data: MenuNode }>("/admin/menus", input.body);
      return created.data?.id;
    },
    onSuccess: async () => {
      message.success(t("common.save"));
      await invalidate();
    },
    onError: (error: Error) => {
      message.error(error.message || t("common.save"));
    },
  });

  const remove = useMutation({
    mutationFn: async (id: string) => {
      await client.del(`/admin/menus/${encodeURIComponent(id)}`);
    },
    onSuccess: async () => {
      message.success(t("common.delete"));
      await invalidate();
    },
    onError: (error: Error) => {
      message.error(error.message || t("common.delete"));
    },
  });

  const reorder = useMutation({
    mutationFn: async (input: {
      parent_id: string | null;
      ordered_ids: string[];
    }) => {
      await client.put("/admin/menus/reorder", input);
    },
    onMutate: async (input) => {
      await queryClient.cancelQueries({ queryKey: MENUS_KEY });
      const previous = queryClient.getQueryData<MenuNode[]>(MENUS_KEY);
      if (previous) {
        const next = previous.map((row) => {
          if ((row.parent_id ?? null) !== (input.parent_id ?? null)) return row;
          const sort = input.ordered_ids.indexOf(row.id);
          return sort >= 0 ? { ...row, sort } : row;
        });
        queryClient.setQueryData(MENUS_KEY, next);
      }
      return { previous };
    },
    onError: (error: Error, _vars, context) => {
      if (context?.previous) {
        queryClient.setQueryData(MENUS_KEY, context.previous);
      }
      message.error(error.message || t("common.save"));
    },
    onSettled: async () => {
      await invalidate();
    },
  });

  return { save, remove, reorder, invalidate };
}
