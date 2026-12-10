import {
  buildCrudOverflowActions,
  type CrudOverflowAction,
} from "@/core/crud/toolbar-actions";

export type CrudToolbarInput = Parameters<typeof buildCrudOverflowActions>[0];

/** Builds the overflow / primary action list for a CRUD page toolbar. */
export function buildCrudToolbarActions(input: CrudToolbarInput): CrudOverflowAction[] {
  return buildCrudOverflowActions(input);
}

export { buildCrudOverflowActions, type CrudOverflowAction };
