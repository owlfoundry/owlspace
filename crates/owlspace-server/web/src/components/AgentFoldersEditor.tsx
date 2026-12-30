import { useState } from "react";
import type { Schema } from "../api/session";
import { useLocale } from "../i18n/provider";
import { Button, Field, Icon, Input } from "./ui";

type Inventory = Schema<"FolderInventory">;
type Folder = Schema<"DiscoveredFolder">;
const MAX_VISIBLE = 24;

export function AgentFoldersEditor({
  inventory,
  selected,
  harness,
  limit,
  onChange,
  disabled = false,
}: {
  inventory?: Inventory | undefined;
  selected: readonly string[];
  harness?: string | undefined;
  limit: number;
  onChange?: ((_paths: string[]) => void) | undefined;
  disabled?: boolean;
}) {
  const { t } = useLocale();
  const [search, setSearch] = useState("");
  const directories = inventory?.directories ?? [];
  const names = new Map(
    directories.map((folder) => [folder.path, folder.name]),
  );
  const active = new Set(selected);
  const suggestions = (inventory?.suggestions ?? []).filter(
    (item) => item.harness === harness && item.roots.length > 1,
  );
  const filter = search.trim().toLocaleLowerCase();
  const matches = directories.filter(
    ({ name, path }) =>
      !active.has(path) &&
      (!filter || `${name}\n${path}`.toLocaleLowerCase().includes(filter)),
  );

  function add(paths: string[]) {
    const next = limit === 1 ? paths : [...new Set([...selected, ...paths])];
    if (next.length <= limit) onChange?.(next);
  }

  function option(folder: Folder) {
    return (
      <li key={folder.path} className="folder-entry">
        <span>
          <strong>{folder.name}</strong>
          <code dir="ltr">{folder.path}</code>
        </span>
        <Button
          size="sm"
          type="button"
          variant="quiet"
          disabled={
            disabled ||
            active.has(folder.path) ||
            (limit > 1 && selected.length >= limit)
          }
          onClick={() => add([folder.path])}
        >
          {active.has(folder.path)
            ? t("folders.selected")
            : t("folders.select")}
        </Button>
      </li>
    );
  }

  return (
    <div className="agent-folders-editor stack">
      <div className="folder-preview">
        <Icon name="folder" />
        <div>
          <strong>{t("folders.builtin")}</strong>
          <p>
            {selected.length === 0
              ? t("folders.cwdBuiltin")
              : selected.length === 1
                ? t("folders.cwdSingle")
                : t("folders.cwdMultiple", { count: selected.length })}
          </p>
          {selected.length === 1 && <code dir="ltr">{selected[0]}</code>}
        </div>
      </div>
      {onChange && (
        <>
          {limit === 1 && <p className="muted">{t("folders.singleLimit")}</p>}
          {!!suggestions.length && (
            <section className="stack folder-section">
              <h4>{t("folders.recommended")}</h4>
              {suggestions.map((suggestion) => {
                const roots = suggestion.roots.flatMap(
                  (index) => directories[index] ?? [],
                );
                const missing = roots.filter(({ path }) => !active.has(path));
                return (
                  <div
                    className="folder-recommendation"
                    key={JSON.stringify([suggestion.name, suggestion.roots])}
                  >
                    <div className="folder-recommendation-heading">
                      <strong>
                        {suggestion.name ?? t("folders.suggestedGroup")}
                      </strong>
                      {limit > 1 && (
                        <Button
                          type="button"
                          size="sm"
                          disabled={
                            disabled ||
                            !missing.length ||
                            selected.length + missing.length > limit
                          }
                          onClick={() => add(roots.map(({ path }) => path))}
                        >
                          {missing.length
                            ? t("folders.addGroup", { count: roots.length })
                            : t("folders.selected")}
                        </Button>
                      )}
                    </div>
                    <ul className="folder-list">
                      {limit === 1
                        ? roots.map(option)
                        : roots.map(({ path }) => (
                            <li key={path}>
                              <code dir="ltr">{path}</code>
                            </li>
                          ))}
                    </ul>
                  </div>
                );
              })}
            </section>
          )}
          <section className="stack folder-section">
            <Field label={t("folders.search")}>
              <Input
                type="search"
                value={search}
                onChange={(event) => setSearch(event.currentTarget.value)}
                disabled={disabled || !directories.length}
              />
            </Field>
            {!!matches.length && (
              <ul className="folder-list folder-results">
                {matches.slice(0, MAX_VISIBLE).map(option)}
              </ul>
            )}
            {!matches.length && (
              <p className="muted">
                {t(
                  directories.length
                    ? "folders.noMatches"
                    : "folders.noInventory",
                )}
              </p>
            )}
            {matches.length > MAX_VISIBLE && (
              <p className="muted">{t("folders.moreMatches")}</p>
            )}
          </section>
        </>
      )}
      <section className="stack folder-section">
        <h4>{t("folders.selection", { count: selected.length })}</h4>
        {!selected.length && (
          <p className="muted">{t("folders.noSelection")}</p>
        )}
        {!!selected.length && (
          <ul className="folder-list">
            {selected.map((path) => (
              <li key={path} className="folder-entry">
                <span>
                  {names.has(path) && <strong>{names.get(path)}</strong>}
                  <code dir="ltr">{path}</code>
                  {inventory && !names.has(path) && (
                    <span className="folder-stale">{t("folders.missing")}</span>
                  )}
                </span>
                {onChange && (
                  <Button
                    size="sm"
                    type="button"
                    variant="quiet"
                    disabled={disabled}
                    onClick={() =>
                      onChange(selected.filter((value) => value !== path))
                    }
                  >
                    {t("folders.remove")}
                  </Button>
                )}
              </li>
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}
