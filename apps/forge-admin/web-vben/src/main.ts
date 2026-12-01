import { setKnownKeys, store } from "@admin-vue";
import { createApp } from "vue";
import "vue-sonner/style.css";
import App from "./App.vue";
import "./index.css";
import { KNOWN_KEYS } from "./keys";
import { router } from "./router";

setKnownKeys((key: string) => KNOWN_KEYS.has(key));

createApp(App).use(router).mount("#root");
void store.init();
