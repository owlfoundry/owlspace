import { orgKey } from "../../api/query-keys.ts";
import { readable } from "../../api/workspace";
import { useState } from "react";
import { queryOptions, useQuery } from "@tanstack/react-query";
import { cloudOrg } from "../../api/cloud";
import { api, queryClient, required, type Schema } from "../../api/session";
import {
  Button,
  ErrorState,
  Icon,
  Input,
  Pill,
  Skeleton,
} from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { languageTag } from "../../i18n/locale";
import { useLocale, type Key } from "../../i18n/provider";

type Path = { org: string; machine_id: string };
export const catalogOptions = (path: Path) =>
  queryOptions({
    queryKey: orgKey(path.org, "cloud-catalog", "models", {
      machineId: path.machine_id,
    }),
    meta: { clearOnAccessLoss: true },
    queryFn: async ({ signal }) =>
      required(
        await api.GET(`${cloudOrg}/catalog/{machine_id}`, {
          params: { path },
          signal,
        }),
      ),
  });

export function useCatalogRefresh(path: Path) {
  const action = useAction();
  const refresh = () =>
    action.run(async () => {
      const result = await api.POST(`${cloudOrg}/refresh/{machine_id}`, {
        params: { path },
      });
      if (result.response.status === 409) {
        await queryClient.invalidateQueries({
          queryKey: catalogOptions(path).queryKey,
        });
        return;
      }
      queryClient.setQueryData(catalogOptions(path).queryKey, required(result));
      await queryClient.invalidateQueries({
        queryKey: orgKey(path.org, "cloud-connections", "list"),
      });
    });
  return { refresh, ...action };
}

function groups(
  catalog: Schema<"CloudProviderCatalog">,
): [
  Extract<Key, `cloud.group${string}`>,
  readonly { id: string; name?: string | null }[],
][] {
  switch (catalog.provider_kind) {
    case "a13n_service":
      return [
        ["cloud.groupAgents", catalog.agents],
        ["cloud.groupEnvironments", catalog.environments],
        ["cloud.groupTemplates", catalog.environment_templates],
        ["cloud.groupBrowsers", catalog.browsers],
        ["cloud.groupMemories", catalog.memories],
        ["cloud.groupConnections", catalog.connections],
      ];
    case "anthropic_managed":
      return [
        ["cloud.groupAgents", catalog.agents],
        ["cloud.groupEnvironments", catalog.environments],
        ["cloud.groupVaults", catalog.vaults],
      ];
    case "openai_agents":
      return [
        ["cloud.groupAgents", catalog.agents],
        ["cloud.groupTemplates", catalog.environment_templates],
        ["cloud.groupVaults", catalog.vaults],
      ];
  }
}

export function Catalog({ path, writable }: { path: Path; writable: boolean }) {
  const read = useQuery(catalogOptions(path));
  const update = useCatalogRefresh(path);
  const copy = useAction();
  const [copied, setCopied] = useState("");
  const [search, setSearch] = useState("");
  const { t, locale } = useLocale();
  const data = readable(read);
  const refreshed = data?.refreshed_at;
  const catalog = data?.catalog;
  const resources = catalog
    ? groups(catalog).map(
        ([label, items]) =>
          [
            label,
            items.filter((item) =>
              `${item.name ?? ""} ${item.id}`
                .toLocaleLowerCase()
                .includes(search.trim().toLocaleLowerCase()),
            ),
          ] as const,
      )
    : [];
  return (
    <div className="stack cloud-detail">
      <div className="row spread cloud-row">
        <div className="row cloud-row">
          {refreshed && (
            <small className="muted">
              {t("cloud.refreshedAt", {
                time: new Intl.DateTimeFormat(languageTag(locale), {
                  dateStyle: "medium",
                  timeStyle: "short",
                }).format(new Date(refreshed)),
              })}
            </small>
          )}
          {!!update.error && (
            <Pill tone="danger">{t("cloud.refreshFailed")}</Pill>
          )}
        </div>
        {writable && (
          <Button
            disabled={update.pending}
            onClick={() => void update.refresh()}
          >
            {t(update.pending ? "common.refreshing" : "cloud.refreshCatalog")}
          </Button>
        )}
      </div>
      <ErrorState
        error={copy.error ?? update.error ?? read.error}
        again={() => void read.refetch()}
      />
      {read.isPending && <Skeleton label={t("cloud.catalogPending")} />}
      {data && !catalog && (
        <p className="muted">{t("cloud.catalogNotRefreshed")}</p>
      )}
      {catalog && (
        <>
          <Input
            aria-label={t("cloud.catalogSearch")}
            value={search}
            onChange={(event) => setSearch(event.currentTarget.value)}
            placeholder={t("cloud.catalogPlaceholder")}
          />
          {resources.every(([, items]) => !items.length) && (
            <p className="muted">
              {t(search ? "cloud.catalogNoMatch" : "cloud.catalogEmpty")}
            </p>
          )}
          {resources
            .filter(([, items]) => items.length)
            .map(([label, items]) => (
              <section className="cloud-catalog-group" key={label}>
                <h3>
                  {t(label)} <small>{items.length}</small>
                </h3>
                <ul className="operation-list">
                  {items.map((item) => (
                    <li className="row spread" key={item.id}>
                      <div className="stack cloud-catalog-resource">
                        <bdi>{item.name || item.id}</bdi>
                        {item.name && (
                          <small>
                            <bdi>{item.id}</bdi>
                          </small>
                        )}
                      </div>
                      <Button
                        variant="quiet"
                        size="sm"
                        icon={
                          <Icon name={copied === item.id ? "check" : "copy"} />
                        }
                        aria-label={t(
                          copied === item.id
                            ? "common.copied"
                            : "cloud.copyExternalId",
                        )}
                        title={t(
                          copied === item.id
                            ? "common.copied"
                            : "cloud.copyExternalId",
                        )}
                        disabled={copy.pending}
                        onClick={() =>
                          void copy.run(async () => {
                            await navigator.clipboard.writeText(item.id);
                            setCopied(item.id);
                          })
                        }
                      />
                    </li>
                  ))}
                </ul>
              </section>
            ))}
        </>
      )}
    </div>
  );
}
