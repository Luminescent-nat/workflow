import { useEffect, useRef } from "react";
import { NavLink, useLocation } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import {
  Layers,
  MonitorCheck,
  KeyRound,
  FolderKanban,
  MessageSquare,
  Settings,
  Workflow,
  MessagesSquare,
  ChevronDown,
} from "lucide-react";
import { ipc } from "@/ipc";
import { useI18n } from "@/i18n";

const utilities = [
  ["/workspaces", "nav.workspaces", FolderKanban],
  ["/providers", "nav.providers", KeyRound],
  ["/sessions", "nav.sessions", MessageSquare],
  ["/environment", "nav.environment", MonitorCheck],
  ["/settings", "nav.settings", Settings],
] as const;

export default function AppNav() {
  const { t } = useI18n();
  const { pathname } = useLocation();
  const menu = useRef<HTMLDetailsElement>(null);
  const { data } = useQuery({ queryKey: ["appInfo"], queryFn: ipc.appInfo });
  useEffect(() => {
    const el = menu.current!;
    el.open = false;
    const close = (e: Event) => {
      if (!el.contains(e.target as Node)) el.open = false;
    };
    const escape = (e: KeyboardEvent) => {
      if (e.key === "Escape" && el.open) {
        el.open = false;
        el.querySelector("summary")?.focus();
      }
    };
    document.addEventListener("pointerdown", close);
    document.addEventListener("focusin", close);
    document.addEventListener("keydown", escape);
    return () => {
      document.removeEventListener("pointerdown", close);
      document.removeEventListener("focusin", close);
      document.removeEventListener("keydown", escape);
    };
  }, [pathname]);
  const current = utilities.find(([path]) => path === pathname);
  return (
    <nav className="af-nav">
      <div className="af-brand" title={data ? `v${data.version}` : undefined}>
        <Layers size={29} />
        {t("app.name")}
      </div>
      <NavLink to="/" end>
        <MessagesSquare size={16} />
        {t("desk.title")}
      </NavLink>
      <NavLink to="/team-settings">
        <Workflow size={16} />
        {t("nav.teamSettings")}
      </NavLink>
      <details ref={menu}>
        <summary className={current ? "active" : ""}>
          <Settings size={16} />
          {t(current?.[1] ?? "nav.settings")}
          <ChevronDown size={13} />
        </summary>
        <div>
          {utilities.map(([path, label, Icon]) => (
            <NavLink
              key={path}
              to={path}
              onClick={() => {
                menu.current!.open = false;
              }}
            >
              <Icon size={16} />
              {t(label)}
            </NavLink>
          ))}
        </div>
      </details>
    </nav>
  );
}
