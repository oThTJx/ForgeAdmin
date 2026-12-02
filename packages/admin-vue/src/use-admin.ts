import { inject } from "vue";
import { ADMIN_VUE_KEY, type AdminVueServices } from "./provider";

export function useAdmin(): AdminVueServices {
  const services = inject(ADMIN_VUE_KEY, null);
  if (!services) {
    throw new Error("useAdmin() requires installAdminVue(app)");
  }
  return services;
}
