export const queryPolicy = {
  reference: {
    staleTime: 5 * 60_000,
    gcTime: 10 * 60_000,
    refetchOnMount: false,
  },
  page: {
    staleTime: 30_000,
    gcTime: 10 * 60_000,
    refetchOnMount: false,
  },
  live: {
    gcTime: 10 * 60_000,
    refetchOnMount: false,
  },
} as const;
