import { render, screen, fireEvent, act } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { I18nProvider } from "@/i18n";
import { ToastProvider, useToast, type ToastInput } from "@/components/Toast";

function Trigger({ input }: { input: ToastInput }) {
  const toast = useToast();
  return <button onClick={() => toast.push(input)}>push</button>;
}

function renderToast(input: ToastInput) {
  return render(
    <I18nProvider>
      <ToastProvider>
        <Trigger input={input} />
      </ToastProvider>
    </I18nProvider>,
  );
}

describe("Toast", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("成功消息约 3.5 秒后自动消失", () => {
    renderToast({ ok: true, text: "已保存" });
    fireEvent.click(screen.getByText("push"));
    expect(screen.getByText("已保存")).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(4000);
    });
    expect(screen.queryByText("已保存")).toBeNull();
  });

  it("错误消息常驻,详情可展开收起", () => {
    renderToast({ ok: false, text: "操作失败", details: "stderr 全文" });
    fireEvent.click(screen.getByText("push"));
    act(() => {
      vi.advanceTimersByTime(30000);
    });
    // 常驻:不随时间消失
    expect(screen.getByText("操作失败")).toBeInTheDocument();
    // 详情默认折叠,点击后展开,再次点击收起
    expect(screen.queryByText("stderr 全文")).toBeNull();
    fireEvent.click(screen.getByText("查看详情"));
    expect(screen.getByText("stderr 全文")).toBeInTheDocument();
    fireEvent.click(screen.getByText("查看详情"));
    expect(screen.queryByText("stderr 全文")).toBeNull();
  });

  it("无详情字段的错误消息不显示展开入口", () => {
    renderToast({ ok: false, text: "网络错误" });
    fireEvent.click(screen.getByText("push"));
    expect(screen.getByText("网络错误")).toBeInTheDocument();
    expect(screen.queryByText("查看详情")).toBeNull();
  });
});
