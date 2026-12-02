import { installAdminVue } from "@forge/admin-vue";
import { createApp } from "vue";
import "vue-sonner/style.css";
import App from "./App.vue";
import { client } from "./forge-client";
import { setKnownKeys, store } from "./forge-store";
import "./index.css";
import { KNOWN_KEYS } from "./keys";
import { router } from "./router";

setKnownKeys((key: string) => KNOWN_KEYS.has(key));

const app = createApp(App);
installAdminVue(app, { client });
app.use(router).mount("#root");
void store.init();
