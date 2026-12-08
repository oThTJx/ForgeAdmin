export const queryPolicy = {
  reference: {
    staleTime: 5 * 60_000,
    gcTime: Infinity,
    refetchOnMount: false,
  },
  page: {
    staleTime: 30_000,
    gcTime: Infinity,
    refetchOnMount: false,
  },
  live: {
    gcTime: Infinity,
    refetchOnMount: false,
  },
} as const;
