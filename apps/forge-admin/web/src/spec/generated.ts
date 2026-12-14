/* eslint-disable */
/**
 * GENERATED FILE — do not edit by hand.
 * Source: apps/forge-admin/web/src/spec/admin-schema.json
 * SHA-256: bfd7ee1e2d2190df96c2079f2d1543f3c587efeeb685fc13b9e893218717b6e7
 */

export const ADMIN_SCHEMA_VERSION = 1 as const;
export const ADMIN_SCHEMA_CHECKSUM = "fb36acde3435e652" as const;
export const ADMIN_SCHEMA_SHA256 = "bfd7ee1e2d2190df96c2079f2d1543f3c587efeeb685fc13b9e893218717b6e7" as const;

export const RESOURCE_IDS = [
  "activities",
  "affiliate.settlement",
  "ai_budget_policy",
  "ai_connection",
  "ai_invocation",
  "ai_model",
  "ai_prompt",
  "ai_rate_limit_policy",
  "ai_route",
  "ai_usage",
  "cms.content",
  "contacts",
  "customers",
  "distribution.plan",
  "mall.order",
  "messaging.campaigns",
  "messaging.deliveries",
  "messaging.inbox",
  "messaging.templates",
  "opportunities",
  "orders",
  "products",
  "storage.files",
  "system.audit",
  "system.depts",
  "system.dict_items",
  "system.dict_types",
  "system.login_logs",
  "system.menus",
  "system.monitor",
  "system.params",
  "system.roles",
  "system.sessions",
  "system.tenants",
  "system.users",
  "task.jobs",
  "task.schedules",
] as const;

export type ResourceId = "activities" | "affiliate.settlement" | "ai_budget_policy" | "ai_connection" | "ai_invocation" | "ai_model" | "ai_prompt" | "ai_rate_limit_policy" | "ai_route" | "ai_usage" | "cms.content" | "contacts" | "customers" | "distribution.plan" | "mall.order" | "messaging.campaigns" | "messaging.deliveries" | "messaging.inbox" | "messaging.templates" | "opportunities" | "orders" | "products" | "storage.files" | "system.audit" | "system.depts" | "system.dict_items" | "system.dict_types" | "system.login_logs" | "system.menus" | "system.monitor" | "system.params" | "system.roles" | "system.sessions" | "system.tenants" | "system.users" | "task.jobs" | "task.schedules";

export type ActivitiesRow = {
    customer_id?: string;
    deleted?: boolean;
    due_at?: string;
    id: string;
    kind?: string;
    opportunity_id?: string;
    owner_id?: string;
    subject: string;
    tenant_id?: string;
    version?: number;
};

export type ActivitiesInput = {
    customer_id?: string;
    due_at?: string;
    kind?: string;
    opportunity_id?: string;
    owner_id?: string;
    subject: string;
    version?: number;
};

export type AffiliateSettlementRow = {
    commission_bps: number;
    created_at?: string;
    id: string;
    order_id: string;
    rule_code: string;
    tenant_id?: string;
    total_cents: number;
};

export type AffiliateSettlementInput = {
    commission_bps: number;
    order_id: string;
    rule_code: string;
    total_cents: number;
};

export type AiBudgetPolicyRow = {
    // no fields
};

export type AiBudgetPolicyInput = {
    // no writable fields
};

export type AiConnectionRow = {
    // no fields
};

export type AiConnectionInput = {
    // no writable fields
};

export type AiInvocationRow = {
    // no fields
};

export type AiInvocationInput = {
    // no writable fields
};

export type AiModelRow = {
    // no fields
};

export type AiModelInput = {
    // no writable fields
};

export type AiPromptRow = {
    // no fields
};

export type AiPromptInput = {
    // no writable fields
};

export type AiRateLimitPolicyRow = {
    // no fields
};

export type AiRateLimitPolicyInput = {
    // no writable fields
};

export type AiRouteRow = {
    // no fields
};

export type AiRouteInput = {
    // no writable fields
};

export type AiUsageRow = {
    // no fields
};

export type AiUsageInput = {
    // no writable fields
};

export type CmsContentRow = {
    body?: string;
    created_at_unix_ms?: number;
    id: string;
    image_url?: string;
    kind: string;
    link_url?: string;
    slug: string;
    sort?: number;
    status?: string;
    tenant_id?: string;
    title: string;
    updated_at_unix_ms?: number;
    version?: number;
};

export type CmsContentInput = {
    body?: string;
    image_url?: string;
    kind: string;
    link_url?: string;
    slug: string;
    sort?: number;
    title: string;
};

export type ContactsRow = {
    customer_id: string;
    deleted?: boolean;
    dept_id?: string;
    email?: string;
    id: string;
    name: string;
    owner_id?: string;
    phone?: string;
    tenant_id?: string;
    version?: number;
};

export type ContactsInput = {
    customer_id: string;
    dept_id?: string;
    email?: string;
    name: string;
    owner_id?: string;
    phone?: string;
    version?: number;
};

export type CustomersRow = {
    deleted?: boolean;
    dept_id?: string;
    id: string;
    industry?: string;
    name: string;
    owner_id?: string;
    status?: string;
    tenant_id?: string;
    version?: number;
};

export type CustomersInput = {
    dept_id?: string;
    industry?: string;
    name: string;
    owner_id?: string;
    status?: string;
    version?: number;
};

export type DistributionPlanRow = {
    buyer_id?: string;
    commission_bps?: number;
    created_at?: string;
    id: string;
    idempotency_key: string;
    order_id: string;
    tenant_id?: string;
    total_cents: number;
};

export type DistributionPlanInput = {
    buyer_id?: string;
    commission_bps?: number;
    idempotency_key: string;
    order_id: string;
    total_cents: number;
};

export type MallOrderRow = {
    buyer_id: string;
    checkout_no: string;
    created_at_unix_ms?: number;
    fulfillment_status?: string;
    id: string;
    merchant_id: string;
    order_no: string;
    paid_cents?: number;
    payable_cents?: number;
    payment_status?: string;
    refunded_cents?: number;
    status?: string;
    tenant_id?: string;
    total_cents?: number;
    version?: number;
};

export type MallOrderInput = {
    // no writable fields
};

export type MessagingCampaignsRow = {
    id: string;
    status?: string;
    title: string;
};

export type MessagingCampaignsInput = {
    title: string;
};

export type MessagingDeliveriesRow = {
    address?: string;
    attempts?: number;
    campaign_id?: string;
    channel?: string;
    error?: string;
    id: string;
    status?: string;
    user_id?: string;
};

export type MessagingDeliveriesInput = {
    // no writable fields
};

export type MessagingInboxRow = {
    body?: string;
    category?: string;
    id: string;
    level?: string;
    title: string;
};

export type MessagingInboxInput = {
    body?: string;
    category?: string;
    level?: string;
    title: string;
};

export type MessagingTemplatesRow = {
    category: string;
    channel: string;
    created_at?: number;
    enabled?: boolean;
    html_body?: string;
    id: string;
    intent: string;
    locale: string;
    sms_mapping?: unknown;
    subject?: string;
    template_key: string;
    text_body: string;
    updated_at?: number;
    updated_by?: string;
    variables?: unknown;
    version?: number;
};

export type MessagingTemplatesInput = {
    category: string;
    channel: string;
    enabled?: boolean;
    html_body?: string;
    intent: string;
    locale: string;
    sms_mapping?: unknown;
    subject?: string;
    template_key: string;
    text_body: string;
    variables?: unknown;
    version?: number;
};

export type OpportunitiesRow = {
    amount?: number;
    customer_id: string;
    deleted?: boolean;
    dept_id?: string;
    id: string;
    owner_id?: string;
    stage?: string;
    tenant_id?: string;
    title: string;
    version?: number;
};

export type OpportunitiesInput = {
    amount?: number;
    customer_id: string;
    dept_id?: string;
    owner_id?: string;
    stage?: string;
    title: string;
    version?: number;
};

export type OrdersRow = {
    amount_minor: number;
    currency: string;
    deleted?: boolean;
    dept_id?: string;
    id: string;
    owner_id?: string;
    qty?: number;
    site?: string;
    status: string;
    tenant_id?: string;
    title: string;
    version?: number;
};

export type OrdersInput = {
    amount_minor: number;
    currency: string;
    dept_id?: string;
    owner_id?: string;
    qty?: number;
    site?: string;
    title: string;
    version?: number;
};

export type ProductsRow = {
    deleted?: boolean;
    dept_id?: string;
    id: string;
    name: string;
    owner_id?: string;
    price?: number;
    sku: string;
    tenant_id?: string;
    unit?: string;
    version?: number;
};

export type ProductsInput = {
    dept_id?: string;
    name: string;
    owner_id?: string;
    price?: number;
    sku: string;
    unit?: string;
    version?: number;
};

export type StorageFilesRow = {
    content_type?: string;
    created_at_unix?: number;
    format?: string;
    id: string;
    image_height?: number;
    image_pixels?: number;
    image_width?: number;
    name: string;
    policy_key?: string;
    policy_revision?: number;
    sha256?: string;
    size?: number;
    stored_name?: string;
    uploaded_by?: string;
};

export type StorageFilesInput = {
    content_type?: string;
    name: string;
};

export type SystemAuditRow = {
    action?: string;
    actor_user_id?: string;
    after?: unknown;
    at_unix?: number;
    before?: unknown;
    id: string;
    record_id?: string;
    resource_id?: string;
};

export type SystemAuditInput = {
    action?: string;
    actor_user_id?: string;
    record_id?: string;
    resource_id?: string;
};

export type SystemDeptsRow = {
    id: string;
    name: string;
    parent_id?: string;
    sort?: number;
    status?: string;
    tenant_id?: string;
};

export type SystemDeptsInput = {
    name: string;
    parent_id?: string;
    sort?: number;
    status?: string;
};

export type SystemDictItemsRow = {
    id: string;
    label: string;
    label_i18n?: unknown;
    sort?: number;
    type_code: string;
    value: string;
};

export type SystemDictItemsInput = {
    label: string;
    label_i18n?: unknown;
    sort?: number;
    type_code: string;
    value: string;
};

export type SystemDictTypesRow = {
    code: string;
    id: string;
    name: string;
};

export type SystemDictTypesInput = {
    code: string;
    name: string;
};

export type SystemLoginLogsRow = {
    at_unix?: number;
    entry?: string;
    id: string;
    message?: string;
    success?: boolean;
    user_id?: string;
    username?: string;
};

export type SystemLoginLogsInput = {
    entry?: string;
    message?: string;
    success?: boolean;
    user_id?: string;
    username?: string;
};

export type SystemMenusRow = {
    active_path?: string;
    always_show?: boolean;
    badge_dot?: boolean;
    badge_text?: string;
    component_key?: string;
    description?: string;
    enabled?: boolean;
    fixed_tab?: boolean;
    hide_tab?: boolean;
    icon?: string;
    id: string;
    iframe?: boolean;
    keep_alive?: boolean;
    link_url?: string;
    menu_type?: string;
    owner_id?: string;
    parent_id?: string;
    path?: string;
    permission?: string;
    query_params?: unknown;
    redirect?: string;
    sort?: number;
    title: string;
    title_i18n?: unknown;
    visible?: boolean;
};

export type SystemMenusInput = {
    active_path?: string;
    always_show?: boolean;
    badge_dot?: boolean;
    badge_text?: string;
    component_key?: string;
    description?: string;
    enabled?: boolean;
    fixed_tab?: boolean;
    hide_tab?: boolean;
    icon?: string;
    iframe?: boolean;
    keep_alive?: boolean;
    link_url?: string;
    menu_type?: string;
    parent_id?: string;
    path?: string;
    permission?: string;
    query_params?: unknown;
    redirect?: string;
    sort?: number;
    title: string;
    title_i18n?: unknown;
    visible?: boolean;
};

export type SystemMonitorRow = {
    collected_at_unix?: number;
    id: string;
    metrics?: unknown;
};

export type SystemMonitorInput = {
    // no writable fields
};

export type SystemParamsRow = {
    id: string;
    key: string;
    remark?: string;
    value?: string;
};

export type SystemParamsInput = {
    key: string;
    remark?: string;
    value?: string;
};

export type SystemRolesRow = {
    builtin?: boolean;
    data_scope?: string;
    dept_ids?: unknown;
    id: string;
    menu_ids?: unknown;
    name: string;
    remark?: string;
    sort?: number;
    status?: string;
};

export type SystemRolesInput = {
    data_scope?: string;
    dept_ids?: unknown;
    menu_ids?: unknown;
    name: string;
    remark?: string;
    sort?: number;
    status?: string;
};

export type SystemSessionsRow = {
    created_at_unix?: number;
    entry_id?: string;
    expires_at_unix?: number;
    id: string;
    perm_version?: number;
    user_id: string;
};

export type SystemSessionsInput = {
    entry_id?: string;
    user_id: string;
};

export type SystemTenantsRow = {
    created_at?: number;
    dept_count?: number;
    description?: string;
    id: string;
    name: string;
    status?: string;
    updated_at?: number;
    user_count?: number;
};

export type SystemTenantsInput = {
    description?: string;
    name: string;
    status?: string;
};

export type SystemUsersRow = {
    allowed_entries?: unknown;
    attrs?: unknown;
    dept_id?: string;
    id: string;
    locale?: string;
    perm_version?: number;
    permissions?: unknown;
    role_ids?: unknown;
    status?: string;
    tenant?: string;
    username: string;
};

export type SystemUsersInput = {
    allowed_entries?: unknown;
    attrs?: unknown;
    dept_id?: string;
    locale?: string;
    permissions?: unknown;
    role_ids?: unknown;
    status?: string;
    username: string;
};

export type TaskJobsRow = {
    attempt?: number;
    enqueued_by?: string;
    id: string;
    name: string;
};

export type TaskJobsInput = {
    name: string;
};

export type TaskSchedulesRow = {
    cron: string;
    enabled?: boolean;
    id: string;
    job: string;
    payload?: unknown;
    timezone?: string;
};

export type TaskSchedulesInput = {
    cron: string;
    enabled?: boolean;
    job: string;
    payload?: unknown;
    timezone?: string;
};

export type ResourceTypeMap = {
  "activities": {
    id: "activities";
    row: ActivitiesRow;
    input: ActivitiesInput;
    fields: "customer_id" | "deleted" | "due_at" | "id" | "kind" | "opportunity_id" | "owner_id" | "subject" | "tenant_id" | "version";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "affiliate.settlement": {
    id: "affiliate.settlement";
    row: AffiliateSettlementRow;
    input: AffiliateSettlementInput;
    fields: "commission_bps" | "created_at" | "id" | "order_id" | "rule_code" | "tenant_id" | "total_cents";
    actions: "create" | "delete";
    componentKeys: "biz.affiliate";
  };
  "ai_budget_policy": {
    id: "ai_budget_policy";
    row: AiBudgetPolicyRow;
    input: AiBudgetPolicyInput;
    fields: never;
    actions: "create" | "delete" | "read" | "update";
    componentKeys: never;
  };
  "ai_connection": {
    id: "ai_connection";
    row: AiConnectionRow;
    input: AiConnectionInput;
    fields: never;
    actions: "create" | "delete" | "read" | "test" | "update";
    componentKeys: never;
  };
  "ai_invocation": {
    id: "ai_invocation";
    row: AiInvocationRow;
    input: AiInvocationInput;
    fields: never;
    actions: "list" | "read";
    componentKeys: never;
  };
  "ai_model": {
    id: "ai_model";
    row: AiModelRow;
    input: AiModelInput;
    fields: never;
    actions: "conformance" | "create" | "delete" | "discover" | "read" | "test" | "update";
    componentKeys: never;
  };
  "ai_prompt": {
    id: "ai_prompt";
    row: AiPromptRow;
    input: AiPromptInput;
    fields: never;
    actions: "archive" | "create" | "preview" | "publish" | "read" | "update";
    componentKeys: never;
  };
  "ai_rate_limit_policy": {
    id: "ai_rate_limit_policy";
    row: AiRateLimitPolicyRow;
    input: AiRateLimitPolicyInput;
    fields: never;
    actions: "create" | "delete" | "read" | "update";
    componentKeys: never;
  };
  "ai_route": {
    id: "ai_route";
    row: AiRouteRow;
    input: AiRouteInput;
    fields: never;
    actions: "create" | "delete" | "read" | "resolve" | "update";
    componentKeys: never;
  };
  "ai_usage": {
    id: "ai_usage";
    row: AiUsageRow;
    input: AiUsageInput;
    fields: never;
    actions: "list" | "read";
    componentKeys: never;
  };
  "cms.content": {
    id: "cms.content";
    row: CmsContentRow;
    input: CmsContentInput;
    fields: "body" | "created_at_unix_ms" | "id" | "image_url" | "kind" | "link_url" | "slug" | "sort" | "status" | "tenant_id" | "title" | "updated_at_unix_ms" | "version";
    actions: "create" | "delete" | "update";
    componentKeys: "content.cms";
  };
  "contacts": {
    id: "contacts";
    row: ContactsRow;
    input: ContactsInput;
    fields: "customer_id" | "deleted" | "dept_id" | "email" | "id" | "name" | "owner_id" | "phone" | "tenant_id" | "version";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "customers": {
    id: "customers";
    row: CustomersRow;
    input: CustomersInput;
    fields: "deleted" | "dept_id" | "id" | "industry" | "name" | "owner_id" | "status" | "tenant_id" | "version";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "distribution.plan": {
    id: "distribution.plan";
    row: DistributionPlanRow;
    input: DistributionPlanInput;
    fields: "buyer_id" | "commission_bps" | "created_at" | "id" | "idempotency_key" | "order_id" | "tenant_id" | "total_cents";
    actions: "create" | "delete";
    componentKeys: "biz.distribution";
  };
  "mall.order": {
    id: "mall.order";
    row: MallOrderRow;
    input: MallOrderInput;
    fields: "buyer_id" | "checkout_no" | "created_at_unix_ms" | "fulfillment_status" | "id" | "merchant_id" | "order_no" | "paid_cents" | "payable_cents" | "payment_status" | "refunded_cents" | "status" | "tenant_id" | "total_cents" | "version";
    actions: "cancel" | "deliver" | "pay" | "refund" | "ship";
    componentKeys: "biz.mall";
  };
  "messaging.campaigns": {
    id: "messaging.campaigns";
    row: MessagingCampaignsRow;
    input: MessagingCampaignsInput;
    fields: "id" | "status" | "title";
    actions: never;
    componentKeys: never;
  };
  "messaging.deliveries": {
    id: "messaging.deliveries";
    row: MessagingDeliveriesRow;
    input: MessagingDeliveriesInput;
    fields: "address" | "attempts" | "campaign_id" | "channel" | "error" | "id" | "status" | "user_id";
    actions: never;
    componentKeys: never;
  };
  "messaging.inbox": {
    id: "messaging.inbox";
    row: MessagingInboxRow;
    input: MessagingInboxInput;
    fields: "body" | "category" | "id" | "level" | "title";
    actions: never;
    componentKeys: never;
  };
  "messaging.templates": {
    id: "messaging.templates";
    row: MessagingTemplatesRow;
    input: MessagingTemplatesInput;
    fields: "category" | "channel" | "created_at" | "enabled" | "html_body" | "id" | "intent" | "locale" | "sms_mapping" | "subject" | "template_key" | "text_body" | "updated_at" | "updated_by" | "variables" | "version";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "opportunities": {
    id: "opportunities";
    row: OpportunitiesRow;
    input: OpportunitiesInput;
    fields: "amount" | "customer_id" | "deleted" | "dept_id" | "id" | "owner_id" | "stage" | "tenant_id" | "title" | "version";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "orders": {
    id: "orders";
    row: OrdersRow;
    input: OrdersInput;
    fields: "amount_minor" | "currency" | "deleted" | "dept_id" | "id" | "owner_id" | "qty" | "site" | "status" | "tenant_id" | "title" | "version";
    actions: "cancel" | "create" | "delete" | "mark_paid" | "update";
    componentKeys: never;
  };
  "products": {
    id: "products";
    row: ProductsRow;
    input: ProductsInput;
    fields: "deleted" | "dept_id" | "id" | "name" | "owner_id" | "price" | "sku" | "tenant_id" | "unit" | "version";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "storage.files": {
    id: "storage.files";
    row: StorageFilesRow;
    input: StorageFilesInput;
    fields: "content_type" | "created_at_unix" | "format" | "id" | "image_height" | "image_pixels" | "image_width" | "name" | "policy_key" | "policy_revision" | "sha256" | "size" | "stored_name" | "uploaded_by";
    actions: "create" | "delete";
    componentKeys: never;
  };
  "system.audit": {
    id: "system.audit";
    row: SystemAuditRow;
    input: SystemAuditInput;
    fields: "action" | "actor_user_id" | "after" | "at_unix" | "before" | "id" | "record_id" | "resource_id";
    actions: never;
    componentKeys: never;
  };
  "system.depts": {
    id: "system.depts";
    row: SystemDeptsRow;
    input: SystemDeptsInput;
    fields: "id" | "name" | "parent_id" | "sort" | "status" | "tenant_id";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "system.dict_items": {
    id: "system.dict_items";
    row: SystemDictItemsRow;
    input: SystemDictItemsInput;
    fields: "id" | "label" | "label_i18n" | "sort" | "type_code" | "value";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "system.dict_types": {
    id: "system.dict_types";
    row: SystemDictTypesRow;
    input: SystemDictTypesInput;
    fields: "code" | "id" | "name";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "system.login_logs": {
    id: "system.login_logs";
    row: SystemLoginLogsRow;
    input: SystemLoginLogsInput;
    fields: "at_unix" | "entry" | "id" | "message" | "success" | "user_id" | "username";
    actions: never;
    componentKeys: never;
  };
  "system.menus": {
    id: "system.menus";
    row: SystemMenusRow;
    input: SystemMenusInput;
    fields: "active_path" | "always_show" | "badge_dot" | "badge_text" | "component_key" | "description" | "enabled" | "fixed_tab" | "hide_tab" | "icon" | "id" | "iframe" | "keep_alive" | "link_url" | "menu_type" | "owner_id" | "parent_id" | "path" | "permission" | "query_params" | "redirect" | "sort" | "title" | "title_i18n" | "visible";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "system.monitor": {
    id: "system.monitor";
    row: SystemMonitorRow;
    input: SystemMonitorInput;
    fields: "collected_at_unix" | "id" | "metrics";
    actions: never;
    componentKeys: never;
  };
  "system.params": {
    id: "system.params";
    row: SystemParamsRow;
    input: SystemParamsInput;
    fields: "id" | "key" | "remark" | "value";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "system.roles": {
    id: "system.roles";
    row: SystemRolesRow;
    input: SystemRolesInput;
    fields: "builtin" | "data_scope" | "dept_ids" | "id" | "menu_ids" | "name" | "remark" | "sort" | "status";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "system.sessions": {
    id: "system.sessions";
    row: SystemSessionsRow;
    input: SystemSessionsInput;
    fields: "created_at_unix" | "entry_id" | "expires_at_unix" | "id" | "perm_version" | "user_id";
    actions: "delete";
    componentKeys: never;
  };
  "system.tenants": {
    id: "system.tenants";
    row: SystemTenantsRow;
    input: SystemTenantsInput;
    fields: "created_at" | "dept_count" | "description" | "id" | "name" | "status" | "updated_at" | "user_count";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "system.users": {
    id: "system.users";
    row: SystemUsersRow;
    input: SystemUsersInput;
    fields: "allowed_entries" | "attrs" | "dept_id" | "id" | "locale" | "perm_version" | "permissions" | "role_ids" | "status" | "tenant" | "username";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
  "task.jobs": {
    id: "task.jobs";
    row: TaskJobsRow;
    input: TaskJobsInput;
    fields: "attempt" | "enqueued_by" | "id" | "name";
    actions: "create";
    componentKeys: never;
  };
  "task.schedules": {
    id: "task.schedules";
    row: TaskSchedulesRow;
    input: TaskSchedulesInput;
    fields: "cron" | "enabled" | "id" | "job" | "payload" | "timezone";
    actions: "create" | "delete" | "update";
    componentKeys: never;
  };
};

export const RESOURCES = {
  "activities": {"id":"activities","accessPermission":"activities.access","ownerId":"forge.module.crm","fields":["customer_id","deleted","due_at","id","kind","opportunity_id","owner_id","subject","tenant_id","version"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "affiliate.settlement": {"id":"affiliate.settlement","accessPermission":"affiliate.settlement.access","ownerId":"forge.module.affiliate","fields":["commission_bps","created_at","id","order_id","rule_code","tenant_id","total_cents"],"actions":["create","delete"],"componentKeys":["biz.affiliate"]} as const,
  "ai_budget_policy": {"id":"ai_budget_policy","accessPermission":"ai.budget.read","ownerId":"forge.module.ai","fields":[],"actions":["create","delete","read","update"],"componentKeys":[]} as const,
  "ai_connection": {"id":"ai_connection","accessPermission":"ai.connection.read","ownerId":"forge.module.ai","fields":[],"actions":["create","delete","read","test","update"],"componentKeys":[]} as const,
  "ai_invocation": {"id":"ai_invocation","accessPermission":"ai.invocation.read","ownerId":"forge.module.ai","fields":[],"actions":["list","read"],"componentKeys":[]} as const,
  "ai_model": {"id":"ai_model","accessPermission":"ai.model.read","ownerId":"forge.module.ai","fields":[],"actions":["conformance","create","delete","discover","read","test","update"],"componentKeys":[]} as const,
  "ai_prompt": {"id":"ai_prompt","accessPermission":"ai.prompt.read","ownerId":"forge.module.ai","fields":[],"actions":["archive","create","preview","publish","read","update"],"componentKeys":[]} as const,
  "ai_rate_limit_policy": {"id":"ai_rate_limit_policy","accessPermission":"ai.rate_limit.read","ownerId":"forge.module.ai","fields":[],"actions":["create","delete","read","update"],"componentKeys":[]} as const,
  "ai_route": {"id":"ai_route","accessPermission":"ai.route.read","ownerId":"forge.module.ai","fields":[],"actions":["create","delete","read","resolve","update"],"componentKeys":[]} as const,
  "ai_usage": {"id":"ai_usage","accessPermission":"ai.usage.read","ownerId":"forge.module.ai","fields":[],"actions":["list","read"],"componentKeys":[]} as const,
  "cms.content": {"id":"cms.content","accessPermission":"cms.access","ownerId":"forge.module.cms","fields":["body","created_at_unix_ms","id","image_url","kind","link_url","slug","sort","status","tenant_id","title","updated_at_unix_ms","version"],"actions":["create","delete","update"],"componentKeys":["content.cms"]} as const,
  "contacts": {"id":"contacts","accessPermission":"contacts.access","ownerId":"forge.module.crm","fields":["customer_id","deleted","dept_id","email","id","name","owner_id","phone","tenant_id","version"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "customers": {"id":"customers","accessPermission":"customers.access","ownerId":"forge.module.crm","fields":["deleted","dept_id","id","industry","name","owner_id","status","tenant_id","version"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "distribution.plan": {"id":"distribution.plan","accessPermission":"distribution.plan.access","ownerId":"forge.module.distribution","fields":["buyer_id","commission_bps","created_at","id","idempotency_key","order_id","tenant_id","total_cents"],"actions":["create","delete"],"componentKeys":["biz.distribution"]} as const,
  "mall.order": {"id":"mall.order","accessPermission":"mall.access","ownerId":"forge.module.mall","fields":["buyer_id","checkout_no","created_at_unix_ms","fulfillment_status","id","merchant_id","order_no","paid_cents","payable_cents","payment_status","refunded_cents","status","tenant_id","total_cents","version"],"actions":["cancel","deliver","pay","refund","ship"],"componentKeys":["biz.mall"]} as const,
  "messaging.campaigns": {"id":"messaging.campaigns","accessPermission":"messaging.campaign.read","ownerId":"forge.module.messaging","fields":["id","status","title"],"actions":[],"componentKeys":[]} as const,
  "messaging.deliveries": {"id":"messaging.deliveries","accessPermission":"messaging.delivery.read","ownerId":"forge.module.messaging","fields":["address","attempts","campaign_id","channel","error","id","status","user_id"],"actions":[],"componentKeys":[]} as const,
  "messaging.inbox": {"id":"messaging.inbox","accessPermission":"messaging.inbox.read","ownerId":"forge.module.messaging","fields":["body","category","id","level","title"],"actions":[],"componentKeys":[]} as const,
  "messaging.templates": {"id":"messaging.templates","accessPermission":"messaging.template.read","ownerId":"forge.module.messaging","fields":["category","channel","created_at","enabled","html_body","id","intent","locale","sms_mapping","subject","template_key","text_body","updated_at","updated_by","variables","version"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "opportunities": {"id":"opportunities","accessPermission":"opportunities.access","ownerId":"forge.module.crm","fields":["amount","customer_id","deleted","dept_id","id","owner_id","stage","tenant_id","title","version"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "orders": {"id":"orders","accessPermission":"orders.access","ownerId":"forge.module.orders","fields":["amount_minor","currency","deleted","dept_id","id","owner_id","qty","site","status","tenant_id","title","version"],"actions":["cancel","create","delete","mark_paid","update"],"componentKeys":[]} as const,
  "products": {"id":"products","accessPermission":"products.access","ownerId":"forge.module.crm","fields":["deleted","dept_id","id","name","owner_id","price","sku","tenant_id","unit","version"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "storage.files": {"id":"storage.files","accessPermission":"storage.access","ownerId":"forge.module.storage","fields":["content_type","created_at_unix","format","id","image_height","image_pixels","image_width","name","policy_key","policy_revision","sha256","size","stored_name","uploaded_by"],"actions":["create","delete"],"componentKeys":[]} as const,
  "system.audit": {"id":"system.audit","accessPermission":"audit.read","ownerId":"forge.module.system","fields":["action","actor_user_id","after","at_unix","before","id","record_id","resource_id"],"actions":[],"componentKeys":[]} as const,
  "system.depts": {"id":"system.depts","accessPermission":"system.dept.access","ownerId":"forge.module.system","fields":["id","name","parent_id","sort","status","tenant_id"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "system.dict_items": {"id":"system.dict_items","accessPermission":"system.dict.access","ownerId":"forge.module.system","fields":["id","label","label_i18n","sort","type_code","value"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "system.dict_types": {"id":"system.dict_types","accessPermission":"system.dict.access","ownerId":"forge.module.system","fields":["code","id","name"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "system.login_logs": {"id":"system.login_logs","accessPermission":"system.login_log.access","ownerId":"forge.module.system","fields":["at_unix","entry","id","message","success","user_id","username"],"actions":[],"componentKeys":[]} as const,
  "system.menus": {"id":"system.menus","accessPermission":"system.menu.access","ownerId":"forge.module.system","fields":["active_path","always_show","badge_dot","badge_text","component_key","description","enabled","fixed_tab","hide_tab","icon","id","iframe","keep_alive","link_url","menu_type","owner_id","parent_id","path","permission","query_params","redirect","sort","title","title_i18n","visible"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "system.monitor": {"id":"system.monitor","accessPermission":"system.monitor.access","ownerId":"forge.module.system","fields":["collected_at_unix","id","metrics"],"actions":[],"componentKeys":[]} as const,
  "system.params": {"id":"system.params","accessPermission":"system.param.access","ownerId":"forge.module.system","fields":["id","key","remark","value"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "system.roles": {"id":"system.roles","accessPermission":"system.role.access","ownerId":"forge.module.system","fields":["builtin","data_scope","dept_ids","id","menu_ids","name","remark","sort","status"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "system.sessions": {"id":"system.sessions","accessPermission":"system.session.access","ownerId":"forge.module.system","fields":["created_at_unix","entry_id","expires_at_unix","id","perm_version","user_id"],"actions":["delete"],"componentKeys":[]} as const,
  "system.tenants": {"id":"system.tenants","accessPermission":"system.tenant.access","ownerId":"forge.module.system","fields":["created_at","dept_count","description","id","name","status","updated_at","user_count"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "system.users": {"id":"system.users","accessPermission":"system.user.access","ownerId":"forge.module.system","fields":["allowed_entries","attrs","dept_id","id","locale","perm_version","permissions","role_ids","status","tenant","username"],"actions":["create","delete","update"],"componentKeys":[]} as const,
  "task.jobs": {"id":"task.jobs","accessPermission":"task.access","ownerId":"forge.module.task","fields":["attempt","enqueued_by","id","name"],"actions":["create"],"componentKeys":[]} as const,
  "task.schedules": {"id":"task.schedules","accessPermission":"task.access","ownerId":"forge.module.task","fields":["cron","enabled","id","job","payload","timezone"],"actions":["create","delete","update"],"componentKeys":[]} as const
} as const satisfies {
  [K in ResourceId]: {
    id: K;
    accessPermission: string | null;
    ownerId: string;
    fields: readonly string[];
    actions: readonly string[];
    componentKeys: readonly string[];
  };
};
