import {
  Authenticated,
  Refine,
  type DataProvider,
} from "@refinedev/core";
import { useNotificationProvider } from "@refinedev/antd";
import routerProvider, {
  CatchAllNavigate,
  DocumentTitleHandler,
  UnsavedChangesNotifier,
} from "@refinedev/react-router";
import { BrowserRouter, Navigate, Route, Routes } from "react-router";
import {
  forgeAccessProvider,
  forgeAuthProvider,
  forgeDataProvider,
} from "./forge-provider";
import { AdminLayout } from "./layout/AdminLayout";
import { MenuProvider, useMenus } from "./menu-context";
import { LoginPage } from "./pages/login";
import { TabProvider } from "./tab-context";
import i18n from "./i18n";
import { refineI18nProvider } from "./i18n/refine";
import "@refinedev/antd/dist/reset.css";

function AppRoutes() {
  const { flat } = useMenus();
  const home = flat?.[0]?.path || "/dashboard";

  return (
    <Routes>
      <Route
        element={
          <Authenticated key="guest" fallback={<LoginPage />}>
            <Navigate to={home} replace />
          </Authenticated>
        }
      >
        <Route path="/login" element={<LoginPage />} />
      </Route>

      <Route
        path="/*"
        element={
          <Authenticated
            key="authenticated"
            fallback={<CatchAllNavigate to="/login" />}
          >
            <TabProvider>
              <AdminLayout />
            </TabProvider>
          </Authenticated>
        }
      />
    </Routes>
  );
}

export default function App() {
  return (
    <BrowserRouter>
      <Refine
          i18nProvider={refineI18nProvider}
          routerProvider={routerProvider}
          dataProvider={forgeDataProvider() as DataProvider}
          authProvider={forgeAuthProvider()}
          accessControlProvider={forgeAccessProvider()}
          notificationProvider={useNotificationProvider}
          resources={[
            {
              name: "orders",
              list: "/biz/orders",
              create: "/biz/orders/create",
              edit: "/biz/orders/edit/:id",
              show: "/biz/orders/show/:id",
              meta: { label: i18n.t("orders.title") },
            },
          ]}
          options={{
            syncWithLocation: true,
            warnWhenUnsavedChanges: true,
            title: { text: "Forge Admin" },
          }}
        >
          <MenuProvider>
            <AppRoutes />
          </MenuProvider>
          <UnsavedChangesNotifier />
          <DocumentTitleHandler />
      </Refine>
    </BrowserRouter>
  );
}
