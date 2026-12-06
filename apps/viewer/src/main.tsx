import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import {
  createBrowserRouter,
  createHashRouter,
  RouterProvider,
  useRouteError,
} from "react-router-dom";
import { ErrorBoundary } from "@patkepa/kantzen-ui/app-shell";
import { ThemeProvider } from "@patkepa/kantzen-ui/theme";
import { Icon } from "@patkepa/kantzen-ui/primitives";
import "@patkepa/kantzen-ui/styles.css";
import "@patkepa/kantzen-ui/app-shell/styles.css";
import "@patkepa/kantzen-ui/command-palette/styles.css";
import "@videojs/react/video/skin.css";
import "./styles.css";
import "./styles/responsive.css";
import { App } from "./App";
import { CastlePlatformProvider } from "./platform/castle_platform_provider";
import { webCastlePlatform } from "./platform/web_castle_platform";
import { CastleContextMenuProvider } from "./features/context_menu/CastleContextMenu";
import {
  configureCastleIconLoader,
  preloadCastleSidebarIcons,
} from "./generated/blueprint_icon_paths";

configureCastleIconLoader();
document.documentElement.classList.add("dark", "kui-dark", "bp6-dark");

function RoutedCastleApp() {
  return (
    <CastleContextMenuProvider>
      <App />
    </CastleContextMenuProvider>
  );
}

const castleRoutes = [
  {
    path: "*",
    element: <RoutedCastleApp />,
    errorElement: <CastleRouteError />,
  },
];
const castleRouter = import.meta.env.VITE_CASTLE_ROUTER === "hash"
  ? createHashRouter(castleRoutes)
  : createBrowserRouter(castleRoutes);

function CastleRouteError() {
  const routeError = useRouteError();
  const message =
    routeError instanceof Error
      ? routeError.message
      : "An unexpected error occurred while opening this view.";

  return (
    <main className="castle-error-boundary" role="alert">
      <Icon icon="error" size={32} aria-hidden="true" />
      <h1>Castle could not display this view</h1>
      <p>{message}</p>
      <button type="button" onClick={() => window.location.reload()}>
        Reload Castle
      </button>
    </main>
  );
}

function CastleApp() {
  return (
    <ThemeProvider>
      <ErrorBoundary
        action="reload"
        actionLabel="Reload Castle"
        className="castle-error-boundary"
        description={(error) =>
          error.message || "An unexpected rendering error occurred."
        }
        title="Castle could not display this view"
      >
        <CastlePlatformProvider platform={webCastlePlatform}>
          <RouterProvider router={castleRouter} />
        </CastlePlatformProvider>
      </ErrorBoundary>
    </ThemeProvider>
  );
}

function renderCastle() {
  createRoot(document.getElementById("root")!).render(
    <StrictMode>
      <CastleApp />
    </StrictMode>,
  );
}

void preloadCastleSidebarIcons().then(renderCastle, (error: unknown) => {
  console.error("Castle could not preload sidebar icons", error);
  renderCastle();
});
