import { useMemo, useState } from "react";
import { useQueries, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Layers3, Plus, RefreshCw, Search } from "lucide-react";
import {
  ipc,
  type ModelProfile,
  type Provider,
  type TeamNode,
  type Tool,
} from "@/ipc";
import { useI18n } from "@/i18n";
import Modal from "@/components/Modal";
import {
  applyChoice,
  modelKey,
  nodeRoute,
  routesFor,
  type Choice,
} from "./modelChoices";

export default function ModelLibrary({
  node,
  nodes,
  providers,
  onClose,
  onApply,
}: {
  node: TeamNode;
  nodes: TeamNode[];
  providers: Provider[];
  onClose: () => void;
  onApply: (n: TeamNode) => void;
}) {
  const { t } = useI18n();
  const routes = useMemo(
    () => routesFor(node, nodes, providers, t("studio.local")),
    [node, nodes, providers, t],
  );
  const activeRoute =
    routes.find((r) => r.key === nodeRoute(node)) ?? routes[0];
  const [filter, setFilter] = useState(activeRoute.key);
  const [query, setQuery] = useState("");
  const [sort, setSort] = useState("name");
  const [manual, setManual] = useState(false);
  const [busy, setBusy] = useState(false);
  const [selection, setSelection] = useState<Choice>({
    route: activeRoute,
    model: node.agent.model,
    name: node.agent.model ?? t("models.follow"),
    source: "current",
  });
  const info = useQuery({
    queryKey: ["model-profiles"],
    queryFn: ipc.listModelProfiles,
  });
  const sources = routes.filter(
    (r) => (filter === "all" || r.key === filter) && r.tool !== "external",
  );
  const queries = useQueries({
    queries: sources.map((r) => ({
      queryKey: ["model-catalog", r.tool, r.provider_id],
      queryFn: () => ipc.modelCatalog(r.tool as Tool, r.provider_id),
      staleTime: 120000,
      retry: false,
    })),
  });
  const choices: Choice[] = [];
  for (const r of routes.filter((r) => filter === "all" || filter === r.key)) {
    const models = new Map<string | null, Choice>();
    const add = (id: string | null, name: string, source: Choice["source"]) => {
      if (!models.has(id))
        models.set(id, { route: r, model: id, name, source });
    };
    if (filter !== "all") add(null, t("models.follow"), "default");
    const result = queries[sources.findIndex((s) => s.key === r.key)]?.data;
    result?.models.forEach((m) => add(m.id, m.name, result.source));
    if (r.defaultModel) add(r.defaultModel, r.defaultModel, "current");
    if (r.key === nodeRoute(node) && node.agent.model)
      add(node.agent.model, node.agent.model, "current");
    for (const profile of info.data ?? []) {
      if (profile.tool !== r.tool || profile.provider_id !== r.provider_id)
        continue;
      add(profile.model, profile.display_name || profile.model, "personal");
      const entry = models.get(profile.model)!;
      entry.profile = profile;
      if (entry.source === "current" && profile.display_name)
        entry.name = profile.display_name;
    }
    choices.push(...models.values());
  }
  const q = query.trim().toLowerCase();
  const price = (c: Choice) =>
    sort === "input"
      ? c.profile?.input_price_per_million
      : c.profile?.output_price_per_million;
  const visible = choices
    .filter((c) =>
      [c.name, c.model, c.route.cli, c.route.label, c.profile?.skills].some(
        (s) => s?.toLowerCase().includes(q),
      ),
    )
    .sort(
      (a, b) =>
        Number(!!a.model) - Number(!!b.model) ||
        (sort === "name"
          ? 0
          : (price(a) ?? Infinity) - (price(b) ?? Infinity)) ||
        a.name.localeCompare(b.name),
    );
  const choice =
    choices.find((c) => modelKey(c) === modelKey(selection)) ?? selection;
  const failures = sources.filter((_, i) => queries[i].isError);
  const scoped = routes.find((r) => r.key === filter);
  const changeFilter = (key: string) => {
    setFilter(key);
    setManual(false);
    const route = routes.find((r) => r.key === key);
    if (route)
      setSelection({
        route,
        model: null,
        name: t("models.follow"),
        source: "default",
      });
  };
  return (
    <Modal
      open
      title={t("models.assignTitle", { name: node.name })}
      onClose={() => {
        if (!busy) onClose();
      }}
      size="2xl"
    >
      <fieldset className="model-library" disabled={busy}>
        <div className="model-toolbar">
          <label>
            <span>{t("models.connection")}</span>
            <select
              value={filter}
              onChange={(e) => changeFilter(e.target.value)}
            >
              <option value="all">{t("models.all")}</option>
              {routes.map((r) => (
                <option key={r.key} value={r.key}>
                  {r.cli} · {r.label}
                </option>
              ))}
            </select>
          </label>
          <button
            type="button"
            title={t("models.refresh")}
            aria-label={t("models.refresh")}
            disabled={!queries.length || queries.some((q) => q.isFetching)}
            onClick={() => queries.forEach((q) => void q.refetch())}
          >
            <RefreshCw size={15} />
          </button>
        </div>
        <div className="model-split">
          <section className="model-browser">
            <div className="model-filter">
              <label>
                <Search size={15} />
                <input
                  autoComplete="off"
                  aria-label={t("models.search")}
                  placeholder={t("models.search")}
                  value={query}
                  onChange={(e) => setQuery(e.target.value)}
                />
              </label>
              <select
                aria-label={t("models.sort")}
                value={sort}
                onChange={(e) => setSort(e.target.value)}
              >
                <option value="name">{t("models.byName")}</option>
                <option value="input">{t("models.byInput")}</option>
                <option value="output">{t("models.byOutput")}</option>
              </select>
            </div>
            <div className="model-columns">
              <span>{t("delivery.model")}</span>
              <span>{t("models.in")}</span>
              <span>{t("models.out")}</span>
            </div>
            <div className="model-options" aria-label={t("models.candidates")}>
              {visible.map((c) => (
                <button
                  type="button"
                  aria-pressed={!manual && modelKey(choice) === modelKey(c)}
                  className="model-option"
                  key={modelKey(c)}
                  onClick={() => {
                    setSelection(c);
                    setManual(false);
                  }}
                >
                  <span>
                    <strong>{c.name}</strong>
                    <small>
                      {filter === "all"
                        ? c.route.cli + " · " + c.route.label
                        : c.model && c.name !== c.model
                          ? c.model
                          : t("models.src." + c.source)}
                    </small>
                    {c.profile?.skills && <em>{c.profile.skills}</em>}
                  </span>
                  <span>{c.profile?.input_price_per_million ?? "—"}</span>
                  <span>{c.profile?.output_price_per_million ?? "—"}</span>
                </button>
              ))}
              {!visible.length && (
                <p className="model-message">
                  {t(
                    queries.some((q) => q.isFetching)
                      ? "models.loading"
                      : "models.noMatches",
                  )}
                </p>
              )}
            </div>
            {queries.some((q) => q.isFetching) && visible.length > 0 && (
              <p className="model-message" role="status">
                {t("models.loading")}
              </p>
            )}
            {!!failures.length && (
              <p className="model-warning" role="status">
                {t("models.unavailable", {
                  names: failures
                    .map((r) => r.cli + " · " + r.label)
                    .join(", "),
                })}
              </p>
            )}
            {scoped?.tool === "external" && (
              <p className="model-message">{t("models.manualSource")}</p>
            )}
            <div className="model-browser-foot">
              <small>{t("models.units")}</small>
              <button
                disabled={!scoped}
                title={!scoped ? t("models.chooseSource") : undefined}
                onClick={() => {
                  if (scoped) {
                    setManual(true);
                    setSelection({
                      route: scoped,
                      model: "",
                      name: "",
                      source: "personal",
                    });
                  }
                }}
              >
                <Plus size={13} />
                {t("models.manual")}
              </button>
            </div>
          </section>
          {info.isLoading ? (
            <p className="model-message">{t("models.loading")}</p>
          ) : info.isError ? (
            <div className="model-message" role="alert">
              {t("models.profileError")}{" "}
              <button onClick={() => void info.refetch()}>
                {t("models.refresh")}
              </button>
            </div>
          ) : (
            <ModelDetails
              key={modelKey(choice) + (manual ? "manual" : "list")}
              choice={choice}
              node={node}
              manual={manual}
              profiles={info.data ?? []}
              onApply={onApply}
              onClose={onClose}
              busy={busy}
              setBusy={setBusy}
            />
          )}
        </div>
      </fieldset>
    </Modal>
  );
}

function ModelDetails({
  choice,
  node,
  manual,
  profiles,
  onApply,
  onClose,
  busy,
  setBusy,
}: {
  choice: Choice;
  node: TeamNode;
  manual: boolean;
  profiles: ModelProfile[];
  onApply: (n: TeamNode) => void;
  onClose: () => void;
  busy: boolean;
  setBusy: (busy: boolean) => void;
}) {
  const { t } = useI18n();
  const qc = useQueryClient();
  const same =
    nodeRoute(node) === choice.route.key && node.agent.model === choice.model;
  const [id, setId] = useState(choice.model ?? "");
  const original = profiles.find(
    (p) =>
      p.tool === choice.route.tool &&
      p.provider_id === choice.route.provider_id &&
      p.model === id.trim(),
  );
  const [draft, setDraft] = useState<{
    skills: string;
    input: string;
    output: string;
  } | null>(null);
  const fields = draft ?? {
    skills: original?.skills ?? "",
    input: String(
      original
        ? (original.input_price_per_million ?? "")
        : (same && node.agent.input_price_per_million) || "",
    ),
    output: String(
      original
        ? (original.output_price_per_million ?? "")
        : (same && node.agent.output_price_per_million) || "",
    ),
  };
  const [error, setError] = useState("");
  const [saved, setSaved] = useState(false);
  const model = manual ? id.trim() : choice.model;
  const save = async (assign: boolean) => {
    if (busy || (manual && !model)) return;
    setBusy(true);
    setError("");
    try {
      let profile = original;
      const displayName = manual
        ? original?.display_name || model
        : choice.name;
      if (
        model &&
        (draft || manual || !original || original.display_name !== displayName)
      ) {
        const money = (s: string) => (Number(s) > 0 ? Number(s) : null);
        profile = {
          tool: choice.route.tool,
          provider_id: choice.route.provider_id,
          model,
          display_name: displayName ?? model,
          skills: fields.skills.trim(),
          input_price_per_million: money(fields.input),
          output_price_per_million: money(fields.output),
        };
        await ipc.saveModelProfile(profile);
        const saved = profile;
        qc.setQueryData<ModelProfile[]>(["model-profiles"], (old) => [
          ...(old ?? []).filter(
            (p) =>
              !(
                p.tool === saved.tool &&
                p.provider_id === saved.provider_id &&
                p.model === saved.model
              ),
          ),
          saved,
        ]);
      }
      if (assign) onApply(applyChoice(node, choice.route, model, profile));
      else {
        setDraft(null);
        setSaved(true);
      }
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  };
  return (
    <form
      className="model-details"
      onChange={() => setSaved(false)}
      onSubmit={(e) => {
        e.preventDefault();
        const submitter = (e.nativeEvent as SubmitEvent)
          .submitter as HTMLButtonElement | null;
        void save(submitter?.value !== "profile");
      }}
    >
      <div className="model-detail-heading">
        <Layers3 size={17} />
        <span>
          {choice.route.cli} · {choice.route.label}
        </span>
      </div>
      {manual ? (
        <label>
          {t("models.modelId")}
          <input
            autoFocus
            required
            maxLength={512}
            value={id}
            onChange={(e) => {
              setId(e.target.value);
              setDraft(null);
            }}
          />
        </label>
      ) : (
        <h3>{choice.name}</h3>
      )}
      {model && !manual && choice.name !== model && <code>{model}</code>}
      {model !== null && (
        <>
          <label>
            {t("models.skills")}
            <textarea
              rows={2}
              maxLength={500}
              value={fields.skills}
              placeholder={t("models.skillsHint")}
              onChange={(e) => setDraft({ ...fields, skills: e.target.value })}
            />
          </label>
          <div className="model-prices">
            {(["input", "output"] as const).map((dir) => (
              <label key={dir}>
                {t("models." + dir)}
                <input
                  type="number"
                  min="0"
                  step="any"
                  placeholder={t("models.unknown")}
                  value={fields[dir]}
                  onChange={(e) =>
                    setDraft({ ...fields, [dir]: e.target.value })
                  }
                />
              </label>
            ))}
          </div>
          <p className="model-message">{t("models.pricingHelp")}</p>
        </>
      )}
      {model === null && (
        <p className="model-message">{t("models.followHelp")}</p>
      )}
      {error && (
        <p className="model-warning" role="alert">
          {error}
        </p>
      )}
      {saved && (
        <small role="status" className="model-message">
          {t("models.profileSaved")}
        </small>
      )}
      <div className="model-detail-actions">
        {model ? (
          <button type="submit" value="profile" disabled={busy}>
            {t("models.saveProfile")}
          </button>
        ) : (
          <button type="button" onClick={onClose}>
            {t("common.cancel")}
          </button>
        )}
        <button
          className="model-apply"
          type="submit"
          disabled={busy || (manual && !model)}
        >
          <Check size={15} />
          {t("models.apply")}
        </button>
      </div>
    </form>
  );
}
