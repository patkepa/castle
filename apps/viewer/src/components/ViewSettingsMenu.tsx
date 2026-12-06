import { WorkspacePortal } from "@patkepa/kantzen-ui/app-shell";
import { Icon, type IconName } from "@patkepa/kantzen-ui/primitives";
import {
  useCallback,
  useEffect,
  useRef,
} from "react";
import { Link } from "react-router-dom";
import {
  settingsShortcutIds,
  shortcutCatalog,
  type ShortcutDefinition,
} from "../keyboard/shortcut_catalog";
import { builtInDocumentDefinitions } from "../lib/builtInDocumentManifest";
import {
  navigationTabs,
  type NavigationTabId,
} from "../lib/navigationPreferences";
import {
  updateCastleUserPreferences,
  useCastleUserPreferences,
} from "../lib/userPreferences";

interface ViewSettingsMenuProps {
  hiddenNavigationTabs: ReadonlySet<NavigationTabId>;
  autoHideSidebar: boolean;
  sidebarCollapsed: boolean;
  onToggleNavigationTab: (tabId: NavigationTabId) => void;
  onToggleAutoHideSidebar: () => void;
  onToggleSidebar: () => void;
}

type NoteViewPreference = "readingProgress" | "tableOfContents";

export function ViewSettingsMenu({
  hiddenNavigationTabs,
  autoHideSidebar,
  sidebarCollapsed,
  onToggleNavigationTab,
  onToggleAutoHideSidebar,
  onToggleSidebar,
}: ViewSettingsMenuProps) {
  const menuRef = useRef<HTMLDetailsElement>(null);
  const preferences = useCastleUserPreferences();
  useEffect(() => {
    document.documentElement.classList.toggle(
      "castle-hide-reading-progress",
      !preferences.readingProgress,
    );
    document.documentElement.classList.toggle(
      "castle-hide-table-of-contents",
      !preferences.tableOfContents,
    );
  }, [preferences]);

  useEffect(() => {
    const closeMenu = (event: PointerEvent) => {
      const menu = menuRef.current;
      if (menu?.open && !menu.contains(event.target as Node)) {
        menu.removeAttribute("open");
      }
    };

    document.addEventListener("pointerdown", closeMenu);
    return () => document.removeEventListener("pointerdown", closeMenu);
  }, []);

  const togglePreference = useCallback((preference: NoteViewPreference) => {
    updateCastleUserPreferences((current) => {
      return { ...current, [preference]: !current[preference] };
    });
  }, []);

  return (
    <WorkspacePortal slot="navbar-end">
      <details
      className="view-settings-menu"
      ref={menuRef}
      onKeyDown={(event) => {
        if (event.key !== "Escape") return;
        menuRef.current?.removeAttribute("open");
        menuRef.current?.querySelector("summary")?.focus();
      }}
    >
      <summary aria-label="Open view settings" title="View settings">
        <Icon icon="menu" aria-hidden="true" />
      </summary>

      <div className="view-settings-popover" aria-label="View settings">
        <header className="view-settings-header">
          <span>View settings</span>
          <small>Saved on this device</small>
        </header>

        <section aria-labelledby="view-settings-interface">
          <h2 id="view-settings-interface">Interface</h2>
          <SettingsToggle
            checked={!sidebarCollapsed}
            description="Keep library navigation visible"
            icon="panel-stats"
            label="Sidebar"
            onClick={onToggleSidebar}
          />
          <SettingsToggle
            checked={autoHideSidebar}
            description="Reveal it when your cursor reaches the left edge"
            icon="eye-open"
            label="Auto-hide sidebar"
            onClick={onToggleAutoHideSidebar}
          />
        </section>

        <section aria-labelledby="view-settings-sidebar-tabs">
          <h2 id="view-settings-sidebar-tabs">Sidebar tabs</h2>
          {navigationTabs.map((tab) => (
            <SettingsToggle
              key={tab.id}
              checked={!hiddenNavigationTabs.has(tab.id)}
              description={tab.description}
              icon={tab.icon}
              label={tab.label}
              onClick={() => onToggleNavigationTab(tab.id)}
            />
          ))}
        </section>

        <section aria-labelledby="view-settings-notes">
          <h2 id="view-settings-notes">Notes</h2>
          <SettingsToggle
            checked={preferences.readingProgress}
            description="Track your position below the note toolbar"
            icon="timeline-line-chart"
            label="Reading progress"
            onClick={() => togglePreference("readingProgress")}
          />
          <SettingsToggle
            checked={preferences.tableOfContents}
            description="Show note outlines and section controls"
            icon="list"
            label="On this page"
            onClick={() => togglePreference("tableOfContents")}
          />
        </section>

        <section aria-labelledby="view-settings-help">
          <h2 id="view-settings-help">Help</h2>
          <Link
            className="view-settings-library-action"
            to={builtInDocumentDefinitions.markdown_help.route}
            onClick={() => menuRef.current?.removeAttribute("open")}
          >
            <Icon icon="help" aria-hidden="true" />
            <span>
              <strong>Markdown help</strong>
              <small>Formatting, links, checklists, and overrides</small>
            </span>
            <Icon icon="chevron-right" aria-hidden="true" />
          </Link>
        </section>

        <section aria-labelledby="view-settings-shortcuts">
          <h2 id="view-settings-shortcuts">Shortcuts</h2>
          {settingsShortcutIds.map((shortcutId) => (
            <Shortcut
              key={shortcutId}
              shortcut={shortcutCatalog[shortcutId]}
            />
          ))}
        </section>
      </div>
      </details>
    </WorkspacePortal>
  );
}

function SettingsToggle({
  checked,
  description,
  icon,
  label,
  onClick,
}: {
  checked: boolean;
  description: string;
  icon: IconName;
  label: string;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      className="view-settings-toggle"
      role="switch"
      aria-checked={checked}
      onClick={onClick}
    >
      <Icon icon={icon} aria-hidden="true" />
      <span className="view-settings-toggle-copy">
        <strong>{label}</strong>
        <small>{description}</small>
      </span>
      <span className="view-settings-switch" aria-hidden="true">
        <span />
      </span>
    </button>
  );
}

function Shortcut({ shortcut }: { shortcut: ShortcutDefinition }) {
  return (
    <div className="view-settings-shortcut">
      <span>{shortcut.label}</span>
      <span>
        {shortcut.displayKeys.map((key, index) => (
          <kbd key={`${key}-${index}`}>{key}</kbd>
        ))}
      </span>
    </div>
  );
}
