import { describe, expect, it } from "vitest";
import zhCN from "@/i18n/locales/zh-CN";
import zhTW from "@/i18n/locales/zh-TW";
import en from "@/i18n/locales/en";
import ja from "@/i18n/locales/ja";

describe("i18n 四语言键完整性", () => {
  it("四种语言键集合完全一致，不出现裸 key", () => {
    const sets = [zhCN, zhTW, en, ja].map((locale) => new Set(Object.keys(locale)));
    const all = new Set(sets.flatMap((s) => [...s]));
    sets.forEach((s, i) => {
      const missing = [...all].filter((k) => !s.has(k));
      expect(missing, `语言 ${i} 缺失键`).toEqual([]);
    });
  });

  it("delivery 状态与阶段键在四种语言中均存在", () => {
    const required = [
      "delivery.status.queued", "delivery.status.planning", "delivery.status.working",
      "delivery.status.verifying", "delivery.status.reviewing", "delivery.status.passed",
      "delivery.status.failed", "delivery.status.budget_exceeded", "delivery.status.interrupted",
      "delivery.stage.leader", "delivery.stage.worker", "delivery.stage.verification", "delivery.stage.reviewer",
    ];
    for (const locale of [zhCN, zhTW, en, ja]) {
      for (const key of required) {
        expect(locale[key as keyof typeof locale], key).toBeTruthy();
      }
    }
  });
});