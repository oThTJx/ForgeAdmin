import { useContext } from "react";
import { AdminContext, type AdminServices } from "./context-store";

export function useAdmin(): AdminServices {
  const ctx = useContext(AdminContext);
  if (!ctx) {
    throw new Error("useAdmin must be used within AdminProvider");
  }
  return ctx;
}
