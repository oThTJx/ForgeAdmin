export {
  createAdminApiClient,
  type AdminApiClient,
  type CreateAdminClientOptions,
  type RequestOptions,
  type TranslateFn,
} from "./http/client";
export {
  AdminApiError,
  mapErrorEnvelope,
  type ErrorEnvelope,
} from "./http/errors";
export { newIdempotencyKey } from "./http/idempotency";

/** App-facing HTTP aliases used by product UI modules. */
export {
  createAdminApiClient as createApiClient,
  type AdminApiClient as ApiClient,
  type CreateAdminClientOptions as ApiClientOptions,
} from "./http/client";

export {
  buildListQuery,
  buildListQueryString,
  SUPPORTED_OPERATORS,
  type CrudFilter,
  type CrudSorter,
  type FilterOperator,
  type ListQueryRequest,
} from "./query/filters";

export {
  listFilterValues,
  listRequestFilters,
  type ListFilterValues,
} from "./query/list-filters";

export {
  createAuthProvider,
  type AuthProvider,
  type Identity,
  type LoginVars,
} from "./auth/provider";
export { useIdentity } from "./auth/identity";
export { createAccessProvider, type AccessProvider } from "./access/access";

export {
  checkRuntimeSchemaDrift,
  compareSchemaChecksum,
  createAdminResourceRuntime,
  metaArtifactChecksum,
  type AdminResourceRuntime,
  type SchemaDriftStatus,
} from "./resources/runtime";
export type {
  AdminMetaAction,
  AdminMetaDocument,
  AdminMetaField,
  AdminMetaRelation,
  AdminMetaResource,
} from "./resources/meta-types";
export {
  deriveResources,
  type AdminSchemaArtifact,
  type ResourceMeta,
  type ResourceOverrides,
} from "./resources/derive";
export {
  createSavedViewProvider,
  validateSavedViewAgainstMeta,
  type SavedView,
  type SavedViewCreate,
  type SavedViewProvider,
  type SavedViewVisibility,
} from "./resources/saved-views";
export { defaultProTableOptions, mapCrudWriteError } from "./shell/table-ux";

export { DIALOG_WIDTHS, isWideFormEditor } from "./shell/dialogs";

export {
  DEFAULT_I18N_BUNDLES,
  translateBundle,
  type I18nBundle,
  type LocaleBundles,
} from "./i18n/bundles";
export { listSchemaResourceIds, schemaResource } from "./capabilities";

/* ——— Product shell helpers (resources / i18n / menus / APIs) ——— */

export {
  LOCALES,
  isLocale,
  type Locale,
  type CaptchaChallenge,
  type LoginResponse,
  type ListEnvelope,
  type RecordEnvelope,
  type NotificationRow,
  type MonitorSnapshot,
  type JobDefinition,
  type JobSchedule,
  type JobEnvelope,
  type JobQueueBacklog,
  type SchedulerFailure,
  type JobsSnapshot,
  type SessionRow,
  type LoginLogRow,
  type DashboardTrendPoint,
  type DashboardRoleCount,
  type DashboardStats,
  type AuditRow,
  type FileRow,
  type ListQuery,
  type ImportResult,
  type BatchDeleteResult,
} from "./shell/types";

export {
  buildMenuTree,
  collectDescendantIds,
  menuDefaults,
  type MenuTreeNode,
  type MenuType,
  type MenuWrite,
} from "./menu/model";
export {
  appendQuery,
  fetchMenuTree,
  flattenMenus,
  toNavTree,
  findHomePath,
  findMenuItem,
  menuTrail,
  normalizePath,
  type NavNode,
  type MenuItem,
  type MenuNode,
} from "./menu/runtime";

export {
  formatBytes,
  formatUptime,
  percentUsed,
  formatDateTime,
  formatUnix,
  formatNumber,
  timeAgo,
} from "./shell/format";

export {
  fileToBase64,
  downloadBlob,
  downloadText,
  prefersDark,
  readLocalStorage,
  writeLocalStorage,
} from "./shell/browser";

export {
  listViewsStorageKey,
  loadListViews,
  saveListViews,
  addSavedView,
  applySavedView,
  deleteSavedView,
  toggleColumn,
  createColumnState,
  type ListViewColumn,
  type ListViewFilters,
  type SavedListView,
  type ListViewsState,
} from "./shell/list-views";

export {
  usersResource,
  rolesResource,
  deptsResource,
  dictTypesResource,
  dictItemsResource,
  paramsResource,
  ordersResource,
  crmCustomersResource,
  crmContactsResource,
  crmOpportunitiesResource,
  crmActivitiesResource,
  crmProductsResource,
  crudResources,
  pageKindByComponentKey,
  pageKind,
  columnLabel,
  editorLabel,
  tableColumns,
  filterableColumns,
  isFilterableColumn,
  formColumns,
  defaultVisibleColumns,
  resourcePermissionPrefix,
  hasPermission,
  type EditorType,
  type SelectOption,
  type FieldEditor,
  type ColumnFormat,
  type ColumnDef,
  type CrudCapabilities,
  type CrudResource,
  type PageKind,
} from "./shell/resources";

export {
  createAdminApi,
  auditRowsToCsv,
  type AdminApi,
  type AdminApiHttpClient,
  type AuditQuery,
  type MessagingCampaignRow,
  type MessagingCategoryCount,
  type MessagingDeliveryRow,
  type MessagingDeliveryStats,
  type MessagingDeptOption,
  type MessagingRoleOption,
  type MessagingUserOption,
} from "./shell/admin-api";

export {
  acceptedExtensions,
  bytesToMiB,
  formatForFilename,
  formatMiBLabel,
  formatsAllowedByPolicy,
  mibToBytes,
  validateCandidateFile,
  type BoundaryUpdateBody,
  type CreateUploadPolicyBody,
  type EffectiveUploadPolicy,
  type PolicySettingsResponse,
  type StorageCapabilities,
  type StorageFileRow,
  type StorageFormat,
  type StorageFormatId,
  type StorageFormatKind,
  type UpdateUploadPolicyBody,
  type UploadBoundary,
  type UploadPolicy,
  type UploadPolicyOverrides,
  type UploadPolicyView,
} from "./modules/storage";

export { permissionParts, type PermissionKind, type PermissionParts } from "./shell/permissions";

export {
  createAuthApi,
  checkAccess,
  checkPermission,
  type AuthApi,
  type AuthHttpClient,
} from "./shell/auth-api";

export {
  dictionaries,
  LOCALE_STORAGE_KEY,
  detectLocale,
  translate,
  createTranslator,
  resolveI18n,
  localeLabel,
  persistLocale,
  zh,
  en,
  type Dict,
  type Translator,
} from "./shell/i18n";
