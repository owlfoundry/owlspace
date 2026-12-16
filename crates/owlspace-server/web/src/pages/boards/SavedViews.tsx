import { boardViewNameLimit, scalarCount } from "../../api/text-limits";
import { ValidationError } from "../../i18n/validation-error";
import { useLocale } from "../../i18n/provider";
import { resolveCardView } from "../../api/card-views";
import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import {
  api,
  ensureOk,
  queryClient,
  required,
  type Schema,
} from "../../api/session";
import { cardListKey, checkRevision } from "../../api/boards";
import {
  readable,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../../api/workspace";
import {
  Button,
  ErrorState,
  Field,
  Input,
  Combobox,
  Option,
  OptionGroup,
} from "../../components/ui";
import { field, useAction } from "../../components/ui/action";

const viewsApi = `${workspaceApi}/saved-views` as const;
const defaultsApi = `${workspaceApi}/saved-view-defaults` as const;
export function useViews(scope: Scope, board: string | null) {
  const views = useQuery({
    queryKey: workspaceKey(scope, "saved-views"),
    queryFn: async ({ signal }) =>
      required(await api.GET(viewsApi, { params: { path: scope }, signal })),
  });
  const effective = useQuery({
    queryKey: workspaceKey(scope, "saved-view-default", board),
    queryFn: async ({ signal }) =>
      required(
        await api.GET(defaultsApi, {
          params: { path: scope, query: board ? { board_id: board } : {} },
          signal,
        }),
      ),
  });
  return { views, effective };
}
const visibility = (view: Schema<"SavedView">) =>
  view.owner_account_id
    ? ("savedViews.personal" as const)
    : ("savedViews.sharedWorkspace" as const);
export function SavedViewSelect({
  model,
  board,
  selected,
  select,
  manage,
}: {
  model: ReturnType<typeof useViews>;
  board: string | null;
  selected: string;
  select: (_id: string) => void;
  manage?: () => void;
}) {
  const { t } = useLocale();
  const views =
    readable(model.views)?.filter(
      (view) => (view.board_id ?? null) === board,
    ) ?? [];
  const defaultView = readable(model.effective);
  return (
    <div className="board-view-picker">
      <Combobox
        aria-label={t("savedViews.savedView")}
        value={
          resolveCardView(selected, board, views, defaultView?.definition)
            .selected
        }
        onValueChange={(nextValue) => select(nextValue)}
        footer={
          manage && (
            <Button size="sm" variant="quiet" onClick={manage}>
              {t("board.manageViews")}
            </Button>
          )
        }
      >
        <Option value="default">
          {t("board.defaultView")}
          {defaultView?.source === "personal"
            ? t("savedViews.personal2")
            : defaultView?.source === "workspace"
              ? t("savedViews.shared")
              : ""}
        </Option>
        <Option value="all">{t("nav.allCards")}</Option>
        {([true, false] as const).map((personal) => (
          <OptionGroup
            key={String(personal)}
            label={
              personal
                ? t("savedViews.personal")
                : t("savedViews.sharedWorkspace")
            }
          >
            {views
              .filter((view) => Boolean(view.owner_account_id) === personal)
              .map((view) => (
                <Option key={view.id} value={view.id}>
                  {view.name}
                  {t(personal ? "savedViews.personal2" : "savedViews.shared")}
                </Option>
              ))}
          </OptionGroup>
        ))}
      </Combobox>
    </div>
  );
}
export function SavedViewManager({
  scope,
  board,
  account,
  canWrite,
  canManage,
  model,
  selected,
  select,
  filters,
}: {
  scope: Scope;
  board: string | null;
  account: string;
  canWrite: boolean;
  canManage: boolean;
  model: ReturnType<typeof useViews>;
  selected: string;
  select: (_id: string) => void;
  filters: Schema<"SavedViewFilters">;
}) {
  const { t } = useLocale();
  const action = useAction();
  const [conflict, setConflict] = useState<{
    target: "personal" | "workspace";
    view: string;
    current: string | null;
  } | null>(null);
  const current = readable(model.effective);
  const views =
    readable(model.views)?.filter(
      (view) => (view.board_id ?? null) === board,
    ) ?? [];
  const view = views.find((item) => item.id === selected);
  const definition = { filters, display: view?.definition.display ?? {} };
  const params = { path: scope, query: board ? { board_id: board } : {} };
  async function refresh() {
    await Promise.all([model.views.refetch(), model.effective.refetch()]);
    // Personal mutations do not generate Workspace replay. Both anchor types
    // can have cached lists under a stable `default` or saved-view key.
    await Promise.all([
      queryClient.invalidateQueries({ queryKey: cardListKey(scope, board) }),
      ...(board
        ? [
            queryClient.invalidateQueries({
              queryKey: cardListKey(scope, null),
            }),
          ]
        : []),
    ]);
  }
  function setDefault(
    target: "personal" | "workspace",
    id: string,
    expected: string | null,
  ) {
    void action.run(async () => {
      const result = await api.PUT(`${defaultsApi}/${target}`, {
        params,
        body: { view_id: id, expected_view_id: expected },
      });
      if (
        result.response.status === 409 &&
        result.error &&
        "current_view_id" in result.error
      ) {
        setConflict({
          target,
          view: id,
          current: result.error.current_view_id ?? null,
        });
        return;
      }
      ensureOk(result.response);
      setConflict(null);
      await refresh();
    });
  }
  function clearDefault(target: "personal" | "workspace", id: string) {
    void action.run(async () => {
      ensureOk(
        (
          await api.DELETE(`${defaultsApi}/${target}`, {
            params: {
              ...params,
              query: { ...params.query, expected_view_id: id },
            },
          })
        ).response,
      );
      await refresh();
    });
  }
  return (
    <div className="product-form">
      <p className="muted">
        {t("savedViews.scopeHelp", {
          scope: t(
            board ? "savedViews.thisBoard" : "savedViews.allWorkspaceCards",
          ),
        })}
        {board ? t("savedViews.savedViewsStoreTheWorkflowCategoryNot") : ""}
      </p>
      <SavedViewSelect
        model={model}
        board={board}
        selected={selected}
        select={select}
      />
      <form
        className="product-form"
        onSubmit={(event) => {
          event.preventDefault();
          const form = new FormData(event.currentTarget);
          const name = field(form, "name");
          const visibility =
            field(form, "visibility") === "shared" && canWrite
              ? "shared"
              : "personal";
          void action.run(async () => {
            if (scalarCount(name) > boardViewNameLimit)
              throw new ValidationError("board.nameLimit");
            const created = required(
              await api.POST(viewsApi, {
                params: { path: scope },
                body: {
                  name,
                  ...(board ? { board_id: board } : {}),
                  visibility,
                  definition,
                },
              }),
            );
            await refresh();
            select(created.id);
          });
        }}
      >
        <Field label={t("savedViews.newViewName")}>
          <Input name="name" required />
        </Field>
        <Field label={t("chat.visibility")}>
          <Combobox name="visibility">
            <Option value="personal">{t("savedViews.personal")}</Option>
            {canWrite && (
              <Option value="shared">{t("savedViews.sharedWorkspace")}</Option>
            )}
          </Combobox>
        </Field>
        <Button type="submit" variant="primary" disabled={action.pending}>
          {t("savedViews.createSavedView")}
        </Button>
      </form>
      {view && (
        <section className="product-form" key={view.id}>
          <h3>
            {view.name} <span className="meta-pill">{t(visibility(view))}</span>
          </h3>
          {(view.owner_account_id === account ||
            (!view.owner_account_id && canWrite)) && (
            <form
              className="product-inline"
              onSubmit={(event) => {
                event.preventDefault();
                const name = field(new FormData(event.currentTarget), "name");
                void action.run(async () => {
                  if (scalarCount(name) > boardViewNameLimit)
                    throw new ValidationError("board.nameLimit");
                  checkRevision(
                    await api.PATCH(`${viewsApi}/{id}`, {
                      params: { path: { ...scope, id: view.id } },
                      body: {
                        name,
                        definition,
                        expected_revision: view.revision,
                      },
                    }),
                  );
                  await refresh();
                });
              }}
            >
              <Field label={t("savedViews.viewName")}>
                <Input name="name" defaultValue={view.name} required />
              </Field>
              <Button type="submit" disabled={action.pending}>
                {t("savedViews.updateWithCurrentFilters")}
              </Button>
            </form>
          )}
          <div className="product-actions">
            <Button
              disabled={action.pending}
              onClick={() =>
                setDefault(
                  "personal",
                  view.id,
                  current?.source === "personal" ? current.view_id : null,
                )
              }
            >
              {t("savedViews.setPersonalDefault")}
            </Button>
            {canManage && !view.owner_account_id && (
              <Button
                disabled={action.pending}
                onClick={() =>
                  setDefault(
                    "workspace",
                    view.id,
                    current?.source === "workspace" ? current.view_id : null,
                  )
                }
              >
                {t("savedViews.setSharedDefault")}
              </Button>
            )}
            {(view.owner_account_id === account ||
              (!view.owner_account_id &&
                canWrite &&
                (canManage || view.created_by_account_id === account))) && (
              <Button
                variant="quiet"
                disabled={action.pending}
                onClick={() =>
                  void action.run(async () => {
                    checkRevision(
                      await api.DELETE(`${viewsApi}/{id}`, {
                        params: {
                          path: { ...scope, id: view.id },
                          query: { expected_revision: view.revision },
                        },
                      }),
                    );
                    await refresh();
                    select("all");
                  })
                }
              >
                {t("savedViews.deleteSavedView")}
              </Button>
            )}
          </div>
        </section>
      )}
      {current?.source === "personal" && current.view_id && (
        <Button onClick={() => clearDefault("personal", current.view_id!)}>
          {t("savedViews.clearPersonalDefault")}
        </Button>
      )}
      {canManage && current?.source === "workspace" && current.view_id && (
        <Button onClick={() => clearDefault("workspace", current.view_id!)}>
          {t("savedViews.clearSharedDefault")}
        </Button>
      )}
      {conflict && (
        <div className="product-conflict" role="status">
          <p>{t("savedViews.replaceDefault")}</p>
          <Button
            onClick={() =>
              setDefault(conflict.target, conflict.view, conflict.current)
            }
          >
            {t("savedViews.replaceCurrentDefault")}
          </Button>
        </div>
      )}
      <ErrorState
        error={action.error ?? model.views.error ?? model.effective.error}
      />
    </div>
  );
}
