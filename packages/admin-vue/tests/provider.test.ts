import { createAdminApiClient } from "@forge/admin-core";
import { mount, flushPromises } from "@vue/test-utils";
import { defineComponent, onMounted, ref } from "vue";
import { describe, expect, it, vi } from "vitest";
import {
  installAdminVue,
  useAdmin,
  useAdminAuth,
  useAdminResource,
} from "../src/index";

function jsonResponse(body: unknown, status = 200) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
}

function withAdmin(client: ReturnType<typeof createAdminApiClient>) {
  return {
    install(app: Parameters<typeof installAdminVue>[0]) {
      installAdminVue(app, { client });
    },
  };
}

function metaDoc() {
  return {
    schema_version: 1,
    checksum: "abc",
    resources: [
      {
        id: "orders",
        owner_id: "forge.extension.orders",
        access_permission: "orders.access",
        fields: [
          {
            key: "title",
            kind: "text",
            list: "read_write",
            form: "read_write",
            detail: "read_write",
            filterable: true,
            sortable: true,
            searchable: true,
            exportable: true,
            importable: true,
          },
        ],
        views: {
          list: ["title"],
          create: ["title"],
          edit: ["title"],
          detail: ["title"],
        },
        filters: [{ key: "by_title", field: "title" }],
        relations: [],
        actions: [
          {
            name: "publish",
            kind: "record",
            visible: true,
            accessible: true,
            require_idempotency: true,
          },
        ],
        import_fields: ["title"],
        export_fields: ["title"],
      },
    ],
  };
}

describe("admin-vue adapter", () => {
  it("installs services and exposes useAdmin", () => {
    const fetchImpl = vi.fn(async () => jsonResponse({}));
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });
    const Comp = defineComponent({
      setup() {
        const admin = useAdmin();
        return () => admin.client.baseUrl;
      },
    });
    const wrapper = mount(Comp, {
      global: { plugins: [withAdmin(client)] },
    });
    expect(wrapper.text()).toBe("/api");
  });

  it("lists with nested filters and pagination", async () => {
    const fetchImpl = vi.fn(async (input: RequestInfo | URL) => {
      const url = String(input);
      if (url.endsWith("/admin/meta")) return jsonResponse(metaDoc());
      expect(url).toContain("/admin/orders?");
      expect(url).toContain("_start=0");
      expect(url).toContain("filters%5B0%5D%5Bfield%5D=title");
      expect(url).toContain("filters%5B0%5D%5Boperator%5D=contains");
      return jsonResponse({ data: [{ id: "1", title: "acme" }], total: 1 });
    });
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });

    const Comp = defineComponent({
      setup() {
        const resource = useAdminResource("orders");
        const label = ref("");
        const total = ref(0);
        onMounted(async () => {
          await resource.reload();
          const page = await resource.list({
            page: 1,
            pageSize: 10,
            filters: [{ field: "title", operator: "contains", value: "acme" }],
          });
          total.value = page.total;
          label.value = resource.resource.value?.id ?? "";
        });
        return { label, total };
      },
      template: `<div>{{ label }}:{{ total }}</div>`,
    });

    const wrapper = mount(Comp, {
      global: { plugins: [withAdmin(client)] },
    });
    await flushPromises();
    expect(wrapper.text()).toBe("orders:1");
  });

  it("auth login + permission check + custom action", async () => {
    const fetchImpl = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
      const url = String(input);
      if (url.endsWith("/auth/login")) return jsonResponse({ ok: true });
      if (url.endsWith("/auth/me")) {
        return jsonResponse({
          id: "u1",
          username: "alice",
          permissions: ["orders.access", "orders.publish"],
        });
      }
      if (url.includes("/admin/access?")) return jsonResponse({ can: true });
      if (url.endsWith("/admin/meta")) return jsonResponse(metaDoc());
      if (url.includes("/actions/publish")) {
        expect(init?.method).toBe("POST");
        const headers = new Headers(init?.headers);
        expect(headers.get("Idempotency-Key")).toBeTruthy();
        return jsonResponse({ data: { published: true } });
      }
      return jsonResponse({}, 404);
    });
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });

    const Comp = defineComponent({
      setup() {
        const auth = useAdminAuth();
        const resource = useAdminResource("orders");
        const status = ref("pending");
        onMounted(async () => {
          await auth.login({ username: "alice", password: "x" });
          const canUpdate = await auth.can("orders", "update");
          await resource.reload();
          const published = await resource.invokeAction(
            "publish",
            {},
            { recordId: "o1" },
          );
          status.value =
            canUpdate &&
            (published as { data?: { published?: boolean } })?.data?.published
              ? "ok"
              : "fail";
        });
        return { status };
      },
      template: `<div>{{ status }}</div>`,
    });

    const wrapper = mount(Comp, {
      global: { plugins: [withAdmin(client)] },
    });
    await flushPromises();
    expect(wrapper.text()).toBe("ok");
  });

  it("lists available resources from meta", async () => {
    const fetchImpl = vi.fn(async (input: RequestInfo | URL) => {
      if (String(input).endsWith("/admin/meta")) return jsonResponse(metaDoc());
      return jsonResponse({}, 404);
    });
    const client = createAdminApiClient({ baseUrl: "/api", fetchImpl });

    const Comp = defineComponent({
      setup() {
        const admin = useAdmin();
        const ids = ref("");
        onMounted(async () => {
          ids.value = (await admin.resources.listResources())
            .map((r) => r.id)
            .join(",");
        });
        return { ids };
      },
      template: `<div>{{ ids }}</div>`,
    });

    const wrapper = mount(Comp, {
      global: { plugins: [withAdmin(client)] },
    });
    await flushPromises();
    expect(wrapper.text()).toBe("orders");
  });
});
