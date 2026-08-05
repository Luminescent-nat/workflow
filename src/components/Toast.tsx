import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { CheckCircle2, ChevronDown, Copy, X, XCircle } from "lucide-react";
import clsx from "clsx";
import { useI18n } from "@/i18n";

export interface ToastInput {
  ok: boolean;
  text: string;
  /** 可展开的完整明细(如 stderr),仅错误类 toast 有意义。 */
  details?: string;
}

interface ToastItem extends ToastInput {
  id: number;
  expanded: boolean;
}

const ToastContext = createContext<{ push: (t: ToastInput) => void } | null>(null);

export function useToast() {
  const ctx = useContext(ToastContext);
  if (!ctx) throw new Error("useToast must be used inside ToastProvider");
  return ctx;
}

/** 成功 toast 自动消失时长;错误 toast 常驻,需手动关闭。 */
const SUCCESS_TTL_MS = 3500;
/** 同屏最多保留的 toast 条数,超出丢弃最旧的。 */
const MAX_TOASTS = 5;

export function ToastProvider({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const [items, setItems] = useState<ToastItem[]>([]);
  const nextId = useRef(1);
  const timers = useRef(new Map<number, number>());

  const dismiss = useCallback((id: number) => {
    setItems((cur) => cur.filter((x) => x.id !== id));
    const timer = timers.current.get(id);
    if (timer != null) {
      window.clearTimeout(timer);
      timers.current.delete(id);
    }
  }, []);

  const push = useCallback(
    (input: ToastInput) => {
      const id = nextId.current++;
      setItems((cur) => [...cur.slice(-(MAX_TOASTS - 1)), { ...input, id, expanded: false }]);
      if (input.ok) {
        timers.current.set(
          id,
          window.setTimeout(() => dismiss(id), SUCCESS_TTL_MS),
        );
      }
    },
    [dismiss],
  );

  useEffect(
    () => () => {
      timers.current.forEach((timer) => window.clearTimeout(timer));
    },
    [],
  );

  const toggleExpanded = (id: number) =>
    setItems((cur) => cur.map((x) => (x.id === id ? { ...x, expanded: !x.expanded } : x)));

  const copyDetails = async (item: ToastItem) => {
    if (!item.details) return;
    try {
      await navigator.clipboard.writeText(item.details);
    } catch {
      /* 剪贴板不可用时静默 */
    }
  };

  return (
    <ToastContext.Provider value={{ push }}>
      {children}
      <div className="pointer-events-none fixed bottom-4 right-4 z-[100] flex w-96 max-w-[calc(100vw-2rem)] flex-col gap-2">
        {items.map((item) => (
          <div
            key={item.id}
            className={clsx(
              "pointer-events-auto animate-fade-in rounded-xl border px-4 py-3 text-xs shadow-lg shadow-slate-900/10",
              item.ok
                ? "border-emerald-200 bg-emerald-50 text-emerald-700"
                : "border-red-200 bg-red-50 text-red-700",
            )}
          >
            <div className="flex items-start gap-2">
              {item.ok ? (
                <CheckCircle2 size={14} className="mt-0.5 shrink-0" />
              ) : (
                <XCircle size={14} className="mt-0.5 shrink-0" />
              )}
              <div className="min-w-0 flex-1">
                <div className="break-words leading-5">{item.text}</div>
                {!item.ok && item.details && (
                  <div className="mt-1">
                    <button
                      onClick={() => toggleExpanded(item.id)}
                      className="inline-flex items-center gap-1 font-semibold underline-offset-2 hover:underline"
                    >
                      <ChevronDown
                        size={11}
                        className={clsx("transition-transform", item.expanded && "rotate-180")}
                      />
                      {t("toast.details")}
                    </button>
                    {item.expanded && (
                      <pre className="mt-1 max-h-40 overflow-auto whitespace-pre-wrap break-all rounded-lg bg-white/70 p-2 font-mono text-[11px] leading-4 text-red-800">
                        {item.details}
                      </pre>
                    )}
                  </div>
                )}
              </div>
              {!item.ok && item.details && (
                <button
                  title={t("toast.copy")}
                  onClick={() => void copyDetails(item)}
                  className="shrink-0 rounded p-1 transition-colors hover:bg-black/5"
                >
                  <Copy size={12} />
                </button>
              )}
              <button
                onClick={() => dismiss(item.id)}
                className="shrink-0 rounded p-1 transition-colors hover:bg-black/5"
              >
                <X size={12} />
              </button>
            </div>
          </div>
        ))}
      </div>
    </ToastContext.Provider>
  );
}
