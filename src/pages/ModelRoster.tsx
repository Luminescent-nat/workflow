import {
  ArrowUpRight,
  BookOpenText,
  Braces,
  CircuitBoard,
  GitFork,
  ShieldCheck,
  Terminal,
} from "lucide-react";
import { useQuery } from "@tanstack/react-query";
import { ipc, type Provider, type TeamNode } from "@/ipc";
import { useI18n } from "@/i18n";
import { cliNames } from "@/components/TeamCanvas";
import { externalId } from "./modelChoices";

export default function ModelRoster({
  nodes,
  providers,
  onEdit,
  onChoose,
}: {
  nodes: TeamNode[];
  providers: Provider[];
  onEdit: (id: string) => void;
  onChoose: (id: string) => void;
}) {
  const { t } = useI18n();
  const profiles = useQuery({
    queryKey: ["model-profiles"],
    queryFn: ipc.listModelProfiles,
    staleTime: 60000,
  });
  return (
    <div className="model-roster">
      <table>
        <thead>
          <tr>
            <th>{t("models.role")}</th>
            <th>{t("models.connection")}</th>
            <th>{t("delivery.model")}</th>
            <th>{t("models.rates")}</th>
            <th>
              <span className="sr-only">{t("models.choose")}</span>
            </th>
          </tr>
        </thead>
        <tbody>
          {nodes.map((n) => {
            const Icon =
              n.role === "leader"
                ? GitFork
                : n.role === "reviewer"
                  ? ShieldCheck
                  : n.id === "docs"
                    ? BookOpenText
                    : n.id === "frontend"
                      ? Braces
                      : Terminal;
            const name =
              n.external?.program.split(/[\\/]/).pop() ||
              cliNames[n.agent.tool];
            const id = n.external
              ? externalId(n.external)
              : n.agent.provider_id;
            const profile = profiles.data?.find(
              (p) =>
                p.tool === n.agent.tool &&
                p.provider_id === id &&
                p.model === n.agent.model,
            );
            return (
              <tr key={n.id}>
                <td>
                  <button className="roster-role" onClick={() => onEdit(n.id)}>
                    <i
                      className={
                        "roster-mark tone-" +
                        (n.role === "worker" ? n.agent.tool : n.role)
                      }
                    >
                      <Icon size={16} />
                    </i>
                    <span>
                      <strong>{n.name}</strong>
                      <small>{t("studio." + n.role)}</small>
                    </span>
                  </button>
                </td>
                <td>
                  <span className="roster-cli">{name}</span>
                  <small>
                    {n.external
                      ? n.external.key_env || t("studio.local")
                      : providers.find(
                          (p) => p.id === id && p.tool === n.agent.tool,
                        )?.name || t("studio.local")}
                  </small>
                </td>
                <td>
                  <button
                    className="roster-model"
                    title={n.agent.model ?? undefined}
                    onClick={() => onChoose(n.id)}
                  >
                    {profile?.display_name ||
                      n.agent.model ||
                      t("models.follow")}
                  </button>
                  {profile?.skills && <small>{profile.skills}</small>}
                </td>
                <td className="roster-rate">
                  {n.agent.input_price_per_million || "—"} <span>/</span>{" "}
                  {n.agent.output_price_per_million || "—"}
                </td>
                <td>
                  <button
                    className="roster-choose"
                    onClick={() => onChoose(n.id)}
                    aria-label={t("models.assignTitle", { name: n.name })}
                  >
                    {t("models.choose")} <ArrowUpRight size={13} />
                  </button>
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
      <div className="roster-note">
        <CircuitBoard size={14} />
        {t("models.units")}
      </div>
    </div>
  );
}
