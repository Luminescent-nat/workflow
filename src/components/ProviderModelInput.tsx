import { useId, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ipc, type AgentSpec } from "@/ipc";
import { useI18n } from "@/i18n";

export default function ProviderModelInput({
  value,
  onChange,
}: {
  value: AgentSpec;
  onChange: (spec: AgentSpec) => void;
}) {
  const { t } = useI18n();
  const list = useId();
  const [opened, setOpened] = useState(false);
  const { data } = useQuery({
    queryKey: ["model-catalog", value.tool, value.provider_id],
    queryFn: () => ipc.modelCatalog(value.tool, value.provider_id),
    enabled: opened && !!value.provider_id,
    staleTime: 120000,
    retry: false,
  });
  return (
    <label>
      <span className="form-label">{t("delivery.model")}</span>
      <input
        className="form-input"
        list={list}
        value={value.model ?? ""}
        placeholder={t("delivery.modelDefault")}
        onFocus={() => setOpened(true)}
        onChange={(e) =>
          onChange({
            ...value,
            model: e.target.value || null,
            input_price_per_million: 0,
            output_price_per_million: 0,
          })
        }
      />
      <datalist id={list}>
        {data?.models.map((m) => (
          <option key={m.id} value={m.id}>
            {m.name}
          </option>
        ))}
      </datalist>
    </label>
  );
}
