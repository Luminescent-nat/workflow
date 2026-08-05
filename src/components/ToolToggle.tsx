import clsx from "clsx";
import { Server } from "lucide-react";
import type { Tool } from "@/ipc";

const TOOLS: { key: Tool; label: string; icon: typeof Server }[] = [
  { key: "claude", label: "Claude", icon: Server },
  { key: "codex", label: "Codex", icon: Server },
  { key: "kimi", label: "Kimi", icon: Server },
];

export default function ToolToggle({
  value,
  onChange,
  className,
}: {
  value: Tool;
  onChange: (tool: Tool) => void;
  className?: string;
}) {
  return (
    <div className={clsx("inline-flex rounded-lg border border-[var(--brand-200)] bg-white p-0.5", className)}>
      {TOOLS.map((t) => (
        <button
          key={t.key}
          onClick={() => onChange(t.key)}
          className={clsx(
            "flex items-center gap-2 rounded-md px-4 py-1.5 text-xs font-semibold transition-all",
            value === t.key
              ? "bg-[var(--accent-600)] text-white shadow-sm"
              : "text-[var(--brand-500)] hover:bg-[var(--brand-50)]",
          )}
        >
          <t.icon size={13} />
          {t.label}
        </button>
      ))}
    </div>
  );
}
