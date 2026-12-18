const admin = "admin" as const;

export const adminQueryKeys = {
  dashboard: {
    stats: () => [admin, "dashboard", "stats"] as const,
    monitor: () => [admin, "dashboard", "monitor"] as const,
    ready: () => [admin, "dashboard", "ready"] as const,
  },
  profile: {
    identity: () => [admin, "profile", "identity"] as const,
    depts: () => [admin, "profile", "depts"] as const,
    roles: () => [admin, "profile", "roles"] as const,
    security: () => [admin, "profile", "security"] as const,
    mfa: () => [admin, "profile", "mfa"] as const,
    apiKeys: () => [admin, "profile", "api-keys"] as const,
  },
  mcp: {
    tools: () => [admin, "mcp", "tools"] as const,
    audit: () => [admin, "mcp", "audit"] as const,
  },
  kb: {
    status: () => [admin, "kb", "status"] as const,
    search: (q: string, audience: string) =>
      [admin, "kb", "search", { q, audience }] as const,
  },
  assistant: {
    conversations: () => [admin, "assistant", "conversations"] as const,
    conversation: (conversationId: string) =>
      [admin, "assistant", "conversation", conversationId] as const,
    run: (runId: string) => [admin, "assistant", "run", runId] as const,
  },
  messaging: {
    channels: () => [admin, "messaging", "channels"] as const,
    suppressions: () => [admin, "messaging", "suppressions"] as const,
    unreadCount: () => [admin, "messaging", "unread-count"] as const,
    inbox: (limit: number) => [admin, "messaging", "inbox", limit] as const,
    inboxList: (filter: Record<string, unknown> = {}) =>
      [admin, "messaging", "inbox-list", filter] as const,
    campaign: (id: string) => [admin, "messaging", "campaign", id] as const,
    campaigns: (filter: Record<string, unknown> = {}) =>
      [admin, "messaging", "campaigns", filter] as const,
    deliveries: (filter: Record<string, unknown> = {}) =>
      [admin, "messaging", "deliveries", filter] as const,
    smsTemplates: (filter: Record<string, unknown> = {}) =>
      [admin, "messaging", "sms-templates", filter] as const,
    campaignOptionsRoot: [admin, "messaging", "campaign-options"] as const,
    campaignOptions: (query: string) =>
      [admin, "messaging", "campaign-options", query] as const,
  },
  audit: {
    list: (filter: Record<string, unknown> = {}) =>
      [admin, "audit", "list", filter] as const,
  },
  monitor: {
    server: () => [admin, "monitor", "server"] as const,
  },
  roles: {
    /** Root of the role scope the session reads (deployment or one tenant). */
    all: () => [admin, "roles"] as const,
    list: (page: number, pageSize: number, query: string) =>
      [admin, "roles", page, pageSize, query] as const,
  },
  users: {
    /** Server-resolved product access report of one user. */
    productAccess: (id: string) =>
      [admin, "users", "product-access", id] as const,
  },
  products: {
    /** Product entries the session itself carries (titles for role products). */
    mine: () => [admin, "products", "mine"] as const,
  },
  sessions: {
    list: (filter: Record<string, unknown> = {}) =>
      [admin, "sessions", "list", filter] as const,
  },
  jobs: {
    snapshot: () => [admin, "jobs", "snapshot"] as const,
    runs: (filter: Record<string, unknown> = {}) =>
      [admin, "jobs", "runs", filter] as const,
  },
  runs: {
    list: (filter: Record<string, unknown> = {}) =>
      [admin, "runs", "list", filter] as const,
  },
  dicts: {
    list: () => [admin, "dicts", "list"] as const,
  },
  integrations: {
    providers: (kind: string) => [admin, "integrations", "providers", kind] as const,
    verificationPolicies: [admin, "integrations", "verification-policies"] as const,
    verificationPolicy: (channel: string) =>
      [admin, "integrations", "verification-policies", channel] as const,
    verificationTestMessages: (channel: string) =>
      [admin, "integrations", "verification-test-messages", channel] as const,
  },
  storage: {
    all: () => [admin, "storage"] as const,
    policySettings: () => [admin, "storage", "policy-settings"] as const,
    capabilities: () => [admin, "storage", "capabilities"] as const,
    files: (page?: number, pageSize?: number, query?: string) =>
      [admin, "storage", "files", { page, pageSize, query }] as const,
  },
  settings: {
    /** One settings list serves every page; scope narrows it client-side. */
    all: () => [admin, "settings"] as const,
    entries: (scope: string) => [admin, "settings", "entries", scope] as const,
  },
  permissions: {
    codes: () => [admin, "permissions", "codes"] as const,
  },
  tenants: {
    all: () => [admin, "tenants"] as const,
    list: (q?: string) => [admin, "tenants", "list", q ?? ""] as const,
    pages: () => [admin, "tenants", "pages"] as const,
    /** Tenant administrator picker: `q` is the debounced remote search term. */
    adminOptions: (q: string) => [admin, "tenants", "admin-options", q] as const,
  },
  mall: {
    all: () => [admin, "mall"] as const,
    merchants: () => [admin, "mall", "merchants"] as const,
    categories: () => [admin, "mall", "categories"] as const,
    brands: () => [admin, "mall", "brands"] as const,
    memberLevels: () => [admin, "mall", "member-levels"] as const,
    memberAccounts: () => [admin, "mall", "member-accounts"] as const,
    freightTemplates: () => [admin, "mall", "freight-templates"] as const,
    products: (filter: Record<string, unknown> = {}) =>
      [admin, "mall", "products", filter] as const,
    orders: (filter: Record<string, unknown> = {}) =>
      [admin, "mall", "orders", filter] as const,
    order: (id: string) => [admin, "mall", "orders", id] as const,
    refunds: (status?: string, page?: number) =>
      [admin, "mall", "refunds", status ?? "", page ?? 1] as const,
    coupons: () => [admin, "mall", "coupons"] as const,
    fullReductions: () => [admin, "mall", "full-reductions"] as const,
    flashSales: () => [admin, "mall", "flash-sales"] as const,
    groupActivities: () => [admin, "mall", "group-activities"] as const,
    groupRecords: () => [admin, "mall", "group-records"] as const,
    bargainActivities: () => [admin, "mall", "bargain-activities"] as const,
    bargainRecords: () => [admin, "mall", "bargain-records"] as const,
    pointsActivities: () => [admin, "mall", "points-activities"] as const,
    reviews: (filter: Record<string, unknown> = {}) =>
      [admin, "mall", "reviews", filter] as const,
    invoices: (status?: string) => [admin, "mall", "invoices", status ?? ""] as const,
    returns: (status?: string) => [admin, "mall", "returns", status ?? ""] as const,
    salesReport: (from: number, to: number) =>
      [admin, "mall", "reports", "sales", { from, to }] as const,
    balance: (merchantId: string) =>
      [admin, "mall", "merchants", merchantId, "balance"] as const,
    settlements: (merchantId?: string) =>
      [admin, "mall", "settlements", merchantId ?? ""] as const,
  },
  members: {
    list: [admin, "members", "list"] as const,
    byIds: (ids: string[]) =>
      [admin, "members", "by-ids", { ids: [...ids].sort() }] as const,
  },
  distribution: {
    all: () => [admin, "distribution"] as const,
    rule: () => [admin, "distribution", "rule"] as const,
    levels: () => [admin, "distribution", "levels"] as const,
    regionAgents: () => [admin, "distribution", "region-agents"] as const,
    catalog: (filter: Record<string, unknown> = {}) =>
      [admin, "distribution", "catalog", filter] as const,
    distributors: (filter: Record<string, unknown> = {}) =>
      [admin, "distribution", "distributors", filter] as const,
    commissions: (filter: Record<string, unknown> = {}) =>
      [admin, "distribution", "commissions", filter] as const,
    withdrawals: (filter: Record<string, unknown> = {}) =>
      [admin, "distribution", "withdrawals", filter] as const,
  },
  cms: {
    all: () => [admin, "cms"] as const,
    content: (filter: Record<string, unknown> = {}) =>
      [admin, "cms", "content", filter] as const,
  },
  payment: {
    all: () => [admin, "payment"] as const,
    applications: () => [admin, "payment", "applications"] as const,
    merchants: () => [admin, "payment", "merchants"] as const,
    trustKeys: () => [admin, "payment", "trust-keys"] as const,
    bindings: () => [admin, "payment", "bindings"] as const,
    methods: () => [admin, "payment", "methods"] as const,
    attempts: () => [admin, "payment", "attempts"] as const,
    notifications: () => [admin, "payment", "notifications"] as const,
    refunds: () => [admin, "payment", "refunds"] as const,
  },
  loginLogs: {
    list: [admin, "login-logs", "list"] as const,
  },
  ai: {
    overview: () => [admin, "ai", "overview"] as const,
    presets: () => [admin, "ai", "presets"] as const,
    connections: () => [admin, "ai", "connections"] as const,
    connection: (id: string) => [admin, "ai", "connections", id] as const,
    credentials: (connectionId: string) =>
      [admin, "ai", "connections", connectionId, "credentials"] as const,
    discoveredModels: (connectionId: string) =>
      [admin, "ai", "connections", connectionId, "discovered-models"] as const,
    models: (filter: { operation?: string; connection_id?: string } = {}) =>
      [admin, "ai", "models", filter] as const,
    routes: (filter: { tenant_id?: string } = {}) =>
      [admin, "ai", "routes", filter] as const,
    rateLimitPolicies: () => [admin, "ai", "rate-limit-policies"] as const,
    budgetPolicies: () => [admin, "ai", "budget-policies"] as const,
    budgetStatus: () => [admin, "ai", "budget-status"] as const,
    budgetAlerts: () => [admin, "ai", "budget-alerts"] as const,
    prompts: () => [admin, "ai", "prompts"] as const,
    promptVersions: (key: string) => [admin, "ai", "prompts", key, "versions"] as const,
    invocations: (filter: {
      route?: string;
      tenant_id?: string;
      status?: string;
      operation?: string;
      from?: string;
      to?: string;
      page?: number;
      pageSize?: number;
    } = {}) => [admin, "ai", "invocations", filter] as const,
    usage: (filter: {
      route?: string;
      tenant_id?: string;
      group_by?: string;
      from?: string;
      to?: string;
    } = {}) => [admin, "ai", "usage", filter] as const,
  },
  appCatalog: {
    all: () => [admin, "app-catalog"] as const,
    view: () => [admin, "app-catalog", "view"] as const,
  },
} as const;
