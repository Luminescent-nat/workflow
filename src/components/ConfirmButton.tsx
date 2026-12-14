import { useEffect, useRef, useState, type ReactNode } from "react";
import Button from "@/components/Button";

interface Props {
  onConfirm: () => void;
  confirmLabel: string;
  cancelLabel: string;
  children: ReactNode;
  /** 默认态图标按钮的可访问名称(屏幕阅读器与测试定位用)。 */
  label?: string;
  /** 默认态按钮样式。 */
  variant?: "primary" | "default" | "danger" | "ghost";
  size?: "sm" | "md" | "lg";
  disabled?: boolean;
  /** 确认动作异步进行中(禁用两个按钮)。 */
  busy?: boolean;
  className?: string;
  /** 进入确认态后自动复原的毫秒数。 */
  resetMs?: number;
}

/**
 * 两步确认按钮:第一次点击进入确认态(红色确认 + 取消),
 * 超时未操作自动复原,用于卸载/移除/恢复等危险操作。
 */
export default function ConfirmButton({
  onConfirm,
  confirmLabel,
  cancelLabel,
  children,
  label,
  variant = "ghost",
  size = "sm",
  disabled = false,
  busy = false,
  className,
  resetMs = 4000,
}: Props) {
  const [armed, setArmed] = useState(false);
  const timer = useRef<number | null>(null);

  useEffect(() => {
    if (!armed) return;
    timer.current = window.setTimeout(() => setArmed(false), resetMs);
    return () => {
      if (timer.current != null) window.clearTimeout(timer.current);
    };
  }, [armed, resetMs]);

  if (!armed) {
    return (
      <Button
        variant={variant}
        size={size}
        disabled={disabled}
        className={className}
        aria-label={label}
        onClick={() => setArmed(true)}
      >
        {children}
      </Button>
    );
  }
  return (
    <span className="inline-flex items-center gap-1.5 animate-fade-in">
      <Button
        variant="danger"
        size={size}
        disabled={busy}
        onClick={() => {
          setArmed(false);
          onConfirm();
        }}
      >
        {confirmLabel}
      </Button>
      <Button variant="ghost" size={size} disabled={busy} onClick={() => setArmed(false)}>
        {cancelLabel}
      </Button>
    </span>
  );
}
