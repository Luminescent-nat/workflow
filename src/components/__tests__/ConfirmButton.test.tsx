import { render, screen, fireEvent, act } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import ConfirmButton from "@/components/ConfirmButton";

describe("ConfirmButton", () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it("两次点击才触发 onConfirm,确认后复原", () => {
    const onConfirm = vi.fn();
    render(
      <ConfirmButton onConfirm={onConfirm} confirmLabel="确认卸载" cancelLabel="取消">
        卸载
      </ConfirmButton>,
    );
    fireEvent.click(screen.getByText("卸载"));
    expect(onConfirm).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText("确认卸载"));
    expect(onConfirm).toHaveBeenCalledTimes(1);
    // 确认后回到默认态
    expect(screen.getByText("卸载")).toBeInTheDocument();
  });

  it("取消按钮中止本次确认,可重新进入确认态", () => {
    const onConfirm = vi.fn();
    render(
      <ConfirmButton onConfirm={onConfirm} confirmLabel="确认" cancelLabel="取消">
        删除
      </ConfirmButton>,
    );
    fireEvent.click(screen.getByText("删除"));
    fireEvent.click(screen.getByText("取消"));
    expect(screen.queryByText("确认")).toBeNull();
    expect(onConfirm).not.toHaveBeenCalled();
    fireEvent.click(screen.getByText("删除"));
    expect(screen.getByText("确认")).toBeInTheDocument();
  });

  it("超时未确认自动复原", () => {
    const onConfirm = vi.fn();
    render(
      <ConfirmButton onConfirm={onConfirm} confirmLabel="确认" cancelLabel="取消" resetMs={1000}>
        删除
      </ConfirmButton>,
    );
    fireEvent.click(screen.getByText("删除"));
    act(() => {
      vi.advanceTimersByTime(1100);
    });
    expect(screen.queryByText("确认")).toBeNull();
    expect(screen.getByText("删除")).toBeInTheDocument();
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it("disabled 时无法进入确认态", () => {
    const onConfirm = vi.fn();
    render(
      <ConfirmButton onConfirm={onConfirm} confirmLabel="确认" cancelLabel="取消" disabled>
        删除
      </ConfirmButton>,
    );
    fireEvent.click(screen.getByText("删除"));
    expect(screen.queryByText("确认")).toBeNull();
  });
});
