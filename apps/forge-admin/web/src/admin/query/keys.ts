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
  messaging: {
    channels: () => [admin, "messaging", "channels"] as const,
    suppressions: () => [admin, "messaging", "suppressions"] as const,
  },
  permissions: {
    codes: () => [admin, "permissions", "codes"] as const,
  },
  members: {
    list: [admin, "members", "list"] as const,
  },
  loginLogs: {
    list: [admin, "login-logs", "list"] as const,
  },
} as const;
