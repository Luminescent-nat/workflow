import { useEffect, useId, useRef } from "react";
import { useI18n } from "@/i18n";
import type { ReactNode } from "react";
import { X } from "lucide-react";

interface Props {
  open: boolean;
  title: string;
  onClose: () => void;
  children: ReactNode;
  size?: "sm" | "md" | "lg" | "xl" | "2xl";
}

const sizeMap = {
  sm: "max-w-sm",
  md: "max-w-md",
  lg: "max-w-lg",
  xl: "max-w-xl",
  "2xl": "max-w-4xl",
};

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export default function Modal({ open, title, onClose, children, size = "md" }: Props) {
  const panelRef = useRef<HTMLDivElement>(null);
  const {t}=useI18n();
  const titleId=useId();
  const close=useRef(onClose);
  useEffect(()=>{close.current=onClose;},[onClose]);

  useEffect(() => {
    if (!open) return;
    const panel = panelRef.current;
    if (!panel) return;

    // 打开时聚焦第一个输入控件,没有则聚焦面板本身(便于 ESC/Tab 生效)。
    const previous=document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const firstField = panel.querySelector<HTMLElement>("input, select, textarea");
    (firstField ?? panel).focus();

    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.stopPropagation();
        close.current();
        return;
      }
      // Ctrl/Cmd+Enter 直接提交弹窗内表单。
      if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
        panel.querySelector("form")?.requestSubmit();
        return;
      }
      if (e.key !== "Tab") return;
      // 焦点圈:Tab 在弹窗内循环,不泄漏到页面背后。
      const els = Array.from(panel.querySelectorAll<HTMLElement>(FOCUSABLE));
      if (els.length === 0) return;
      const first = els[0];
      const last = els[els.length - 1];
      const active = document.activeElement as HTMLElement | null;
      if (e.shiftKey && (active === first || !panel.contains(active))) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && (active === last || !panel.contains(active))) {
        e.preventDefault();
        first.focus();
      }
    };
    document.addEventListener("keydown", onKeyDown, true);
    return () => {
      document.removeEventListener("keydown", onKeyDown, true);
      if(previous?.isConnected)previous.focus();
    };
  }, [open]);

  if (!open) return null;
  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center bg-slate-900/40 p-4 backdrop-blur-sm animate-fade-in"
      onClick={onClose}
    >
      <div
        ref={panelRef}
        tabIndex={-1}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        className={`flex max-h-[92vh] w-full flex-col ${sizeMap[size]} rounded-xl bg-white shadow-2xl shadow-slate-900/15 animate-scale-in overflow-hidden outline-none`}
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex items-center justify-between border-b border-[var(--brand-100)] px-5 py-3.5">
          <h3 id={titleId} className="text-sm font-semibold text-[var(--brand-900)]">{title}</h3>
          <button
            onClick={onClose}
            aria-label={t("common.close")}
            className="flex h-7 w-7 items-center justify-center rounded-lg text-[var(--brand-400)] transition-colors hover:bg-[var(--brand-100)] hover:text-[var(--brand-700)]"
          >
            <X size={16} />
          </button>
        </div>
        <div className="min-h-0 overflow-y-auto p-5">{children}</div>
      </div>
    </div>
  );
}
