import { createRouter, createWebHistory } from "vue-router";
import LoginView from "./views/LoginView.vue";
import ShellView from "./views/ShellView.vue";

export const router = createRouter({
  history: createWebHistory(),
  routes: [
    { path: "/login", component: LoginView },
    { path: "/:pathMatch(.*)*", component: ShellView },
  ],
});
