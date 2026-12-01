import { Loader2 } from "lucide-react";
import { Navigate, Route, Routes } from "react-router";
import { Shell } from "./components/shell";
import { useAdmin } from "./lib/admin";
import { LoginPage } from "./pages/login";

export default function App() {
  const { identity, booting, home } = useAdmin();

  if (booting) {
    return (
      <div className="flex h-screen items-center justify-center bg-background text-muted-foreground">
        <Loader2 className="mr-2 size-5 animate-spin" />
        <span className="text-sm">Loading…</span>
      </div>
    );
  }

  return (
    <Routes>
      <Route
        path="/login"
        element={identity ? <Navigate to={home} replace /> : <LoginPage />}
      />
      <Route
        path="/*"
        element={identity ? <Shell /> : <Navigate to="/login" replace />}
      />
    </Routes>
  );
}
