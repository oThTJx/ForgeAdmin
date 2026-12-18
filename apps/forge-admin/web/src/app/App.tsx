import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  createBrowserRouter,
  Outlet,
  RouterProvider,
} from "react-router";
import { RequireAuth } from "@/app/auth/require-auth";
import { AuthProvider } from "@/runtime/auth/auth-provider";
import { BeforeLeaveEffect } from "@/app/before-leave";
import { DocumentTitleEffect } from "@/app/document-title";
import ChangePasswordPage from "@/app/routes/change-password";
import { LoginPage } from "@/app/routes/login";
import SelectProductPage from "@/app/routes/select-product";
import SetPasswordPage from "@/app/routes/set-password";
import { AdminLayout } from "@/layout/AdminLayout";
import { QuerySessionScope } from "@/layout/QuerySessionScope";
import { AppErrorBoundary } from "@/ui/AppErrorBoundary";
import { MenuProvider } from "@/runtime/menu-context";
import { SchemaDriftProvider } from "@/runtime/schema-drift-context";
import { TabProvider } from "@/runtime/tab-context";
import { ADMIN_QUERY_CLIENT_CONFIG } from "@/runtime/query-client";

const queryClient = new QueryClient(ADMIN_QUERY_CLIENT_CONFIG);

function AuthenticatedShell() {
  return (
    <QuerySessionScope>
      <SchemaDriftProvider>
        <MenuProvider>
          <TabProvider>
            <DocumentTitleEffect />
            <AdminLayout />
          </TabProvider>
        </MenuProvider>
      </SchemaDriftProvider>
    </QuerySessionScope>
  );
}

function AppRoot() {
  return (
    <QueryClientProvider client={queryClient}>
      <AuthProvider>
        <AppErrorBoundary>
          <Outlet />
        </AppErrorBoundary>
        <BeforeLeaveEffect />
      </AuthProvider>
    </QueryClientProvider>
  );
}

const router = createBrowserRouter([
  {
    element: <AppRoot />,
    children: [
      // Guest login: no RequireAuth, so no /auth/me probe / 401 noise.
      { path: "/login", element: <LoginPage /> },
      { path: "/change-password", element: <ChangePasswordPage /> },
      { path: "/set-password", element: <SetPasswordPage /> },
      { path: "/select-product", element: <SelectProductPage /> },
      {
        path: "/*",
        element: (
          <RequireAuth>
            <AuthenticatedShell />
          </RequireAuth>
        ),
      },
    ],
  },
]);

export default function App() {
  return <RouterProvider router={router} />;
}
