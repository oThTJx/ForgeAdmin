import { Authenticated, Refine, type DataProvider } from "@refinedev/core";
import { ThemedLayoutV2, ThemedSiderV2, useNotificationProvider } from "@refinedev/antd";
import routerProvider, {
  CatchAllNavigate,
  DocumentTitleHandler,
  NavigateToResource,
  UnsavedChangesNotifier,
} from "@refinedev/react-router";
import { App as AntdApp } from "antd";
import { BrowserRouter, Outlet, Route, Routes } from "react-router";
import {
  forgeAccessProvider,
  forgeAuthProvider,
  forgeDataProvider,
} from "./forge-provider";
import { LoginPage } from "./pages/login";
import {
  NoteCreate,
  NoteEdit,
  NoteList,
  NoteShow,
} from "./pages/notes";
import {
  OrderCreate,
  OrderEdit,
  OrderList,
  OrderShow,
} from "./pages/orders";
import { AuditList } from "./pages/audit";
import "@refinedev/antd/dist/reset.css";

const API_URL =
  import.meta.env.VITE_API_URL?.replace(/\/$/, "") || "http://127.0.0.1:3010";

export default function App() {
  return (
    <BrowserRouter>
      <AntdApp>
        <Refine
          routerProvider={routerProvider}
          dataProvider={forgeDataProvider(API_URL) as DataProvider}
          authProvider={forgeAuthProvider(API_URL)}
          accessControlProvider={forgeAccessProvider(API_URL)}
          notificationProvider={useNotificationProvider}
          resources={[
            {
              name: "notes",
              list: "/notes",
              create: "/notes/create",
              edit: "/notes/edit/:id",
              show: "/notes/show/:id",
              meta: { label: "Notes" },
            },
            {
              name: "orders",
              list: "/orders",
              create: "/orders/create",
              edit: "/orders/edit/:id",
              show: "/orders/show/:id",
              meta: { label: "Orders" },
            },
            {
              name: "audit",
              list: "/audit",
              meta: { label: "Audit" },
            },
          ]}
          options={{
            syncWithLocation: true,
            warnWhenUnsavedChanges: true,
          }}
        >
          <Routes>
            <Route
              element={
                <Authenticated
                  key="authenticated"
                  fallback={<CatchAllNavigate to="/login" />}
                >
                  <ThemedLayoutV2
                    Title={() => <span style={{ fontWeight: 600 }}>Forge Admin</span>}
                    Sider={() => (
                      <ThemedSiderV2
                        Title={() => (
                          <span style={{ fontWeight: 600 }}>Forge Admin</span>
                        )}
                      />
                    )}
                  >
                    <Outlet />
                  </ThemedLayoutV2>
                </Authenticated>
              }
            >
              <Route index element={<NavigateToResource resource="notes" />} />
              <Route path="/notes">
                <Route index element={<NoteList />} />
                <Route path="create" element={<NoteCreate />} />
                <Route path="edit/:id" element={<NoteEdit />} />
                <Route path="show/:id" element={<NoteShow />} />
              </Route>
              <Route path="/orders">
                <Route index element={<OrderList />} />
                <Route path="create" element={<OrderCreate />} />
                <Route path="edit/:id" element={<OrderEdit />} />
                <Route path="show/:id" element={<OrderShow />} />
              </Route>
              <Route path="/audit" element={<AuditList />} />
            </Route>
            <Route
              element={
                <Authenticated key="guest" fallback={<Outlet />}>
                  <NavigateToResource resource="notes" />
                </Authenticated>
              }
            >
              <Route path="/login" element={<LoginPage />} />
            </Route>
          </Routes>
          <UnsavedChangesNotifier />
          <DocumentTitleHandler />
        </Refine>
      </AntdApp>
    </BrowserRouter>
  );
}
