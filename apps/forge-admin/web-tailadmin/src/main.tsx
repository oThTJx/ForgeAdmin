import React from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router";
import { Toaster } from "sonner";
import App from "./App";
import { ConfirmProvider } from "./components/confirm";
import { TooltipProvider } from "./components/ui";
import { AdminProvider } from "./lib/admin";
import "./index.css";

createRoot(document.getElementById("root")!).render(
  <React.StrictMode>
    <BrowserRouter>
      <AdminProvider>
        <ConfirmProvider>
          <TooltipProvider delayDuration={250}>
            <App />
            <Toaster richColors position="top-right" closeButton />
          </TooltipProvider>
        </ConfirmProvider>
      </AdminProvider>
    </BrowserRouter>
  </React.StrictMode>,
);
