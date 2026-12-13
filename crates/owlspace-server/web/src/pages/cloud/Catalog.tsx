import { useState } from "react";
import { queryOptions, useQuery } from "@tanstack/react-query";
import { cloudOrg } from "../../api/cloud";
import { api, queryClient, required, type Schema } from "../../api/session";
import { Button, ErrorState, Input, Pill, Skeleton } from "../../components/ui";
import { useAction } from "../../components/ui/action";
import { languageTag } from "../../i18n/locale";
import { useLocale, type Key } from "../../i18n/provider";

type Path = { org: string; machine_id: string };
export const catalogOptions = (path: Path) =>
  queryOptions({
    queryKey: ["cloud-catalog", path.org, path.machine_id],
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
        queryKey: ["cloud-connections", path.org],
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
  const [search, setSearch] = useState("");
  const { t, locale } = useLocale();
  const refreshed = read.data?.refreshed_at;
  const catalog = read.data?.catalog;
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
            <Pill>
              {t("cloud.refreshedAt", {
                time: new Intl.DateTimeFormat(languageTag(locale), {
                  dateStyle: "medium",
                  timeStyle: "short",
                }).format(new Date(refreshed)),
              })}
            </Pill>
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
        error={update.error ?? read.error}
        again={() => void read.refetch()}
      />
      {read.isPending && <Skeleton label={t("cloud.catalogPending")} />}
      {read.data && !catalog && (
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
                    <li key={item.id}>
                      <bdi>{item.name || item.id}</bdi>
                      {item.name && (
                        <small>
                          <bdi>{item.id}</bdi>
                        </small>
                      )}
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
