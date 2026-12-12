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
    campaign: (id: string) => [admin, "messaging", "campaign", id] as const,
    campaignOptionsRoot: [admin, "messaging", "campaign-options"] as const,
    campaignOptions: (query: string) =>
      [admin, "messaging", "campaign-options", query] as const,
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
  permissions: {
    codes: () => [admin, "permissions", "codes"] as const,
  },
  members: {
    list: [admin, "members", "list"] as const,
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
    connections: () => [admin, "ai", "connections"] as const,
    connection: (id: string) => [admin, "ai", "connections", id] as const,
    credentials: (connectionId: string) =>
      [admin, "ai", "connections", connectionId, "credentials"] as const,
    models: (filter: { operation?: string; connection_id?: string } = {}) =>
      [admin, "ai", "models", filter] as const,
    routes: (filter: { owner?: string; tenant_id?: string } = {}) =>
      [admin, "ai", "routes", filter] as const,
    rateLimitPolicies: () => [admin, "ai", "rate-limit-policies"] as const,
    budgetPolicies: () => [admin, "ai", "budget-policies"] as const,
    prompts: () => [admin, "ai", "prompts"] as const,
    promptVersions: (key: string) => [admin, "ai", "prompts", key, "versions"] as const,
    invocations: (filter: {
      route?: string;
      tenant_id?: string;
      operation?: string;
      provider?: string;
      deployment_id?: string;
      status?: string;
      outcome_unknown?: boolean;
      from?: string;
      to?: string;
      limit?: number;
      offset?: number;
      sort?: string;
    } = {}) => [admin, "ai", "invocations", filter] as const,
    usage: (filter: {
      route?: string;
      tenant_id?: string;
      group_by?: string;
      from?: string;
      to?: string;
    } = {}) => [admin, "ai", "usage", filter] as const,
  },
} as const;
