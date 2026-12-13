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
  view.owner_account_id ? "Personal" : "Shared (Workspace)";
export function SavedViewSelect({
  model,
  board,
  selected,
  select,
}: {
  model: ReturnType<typeof useViews>;
  board: string | null;
  selected: string;
  select: (_id: string) => void;
}) {
  const views =
    readable(model.views)?.filter(
      (view) => (view.board_id ?? null) === board,
    ) ?? [];
  const defaultView = readable(model.effective);
  return (
    <div className="board-view-picker">
      <Combobox
        aria-label="Saved view"
        value={
          resolveCardView(selected, board, views, defaultView?.definition)
            .selected
        }
        onValueChange={(nextValue) => select(nextValue)}
      >
        <Option value="default">
          Default
          {defaultView?.source === "personal"
            ? " · Personal"
            : defaultView?.source === "workspace"
              ? " · Shared"
              : ""}
        </Option>
        <Option value="all">All cards</Option>
        {([true, false] as const).map((personal) => (
          <OptionGroup
            key={String(personal)}
            label={personal ? "Personal" : "Shared (Workspace)"}
          >
            {views
              .filter((view) => Boolean(view.owner_account_id) === personal)
              .map((view) => (
                <Option key={view.id} value={view.id}>
                  {view.name}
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
        Save the current filters for{" "}
        {board ? "this Board" : "all Workspace Cards"}. Search is local.
        {board
          ? " Saved Views store the workflow category, not an individual custom column."
          : ""}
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
        <Field label="New view name">
          <Input name="name" required maxLength={128} />
        </Field>
        <Field label="Visibility">
          <Combobox name="visibility">
            <Option value="personal">Personal</Option>
            {canWrite && <Option value="shared">Shared (Workspace)</Option>}
          </Combobox>
        </Field>
        <Button type="submit" variant="primary" disabled={action.pending}>
          Create saved view
        </Button>
      </form>
      {view && (
        <section className="product-form" key={view.id}>
          <h3>
            {view.name} <span className="meta-pill">{visibility(view)}</span>
          </h3>
          {(view.owner_account_id === account ||
            (!view.owner_account_id && canWrite)) && (
            <form
              className="product-inline"
              onSubmit={(event) => {
                event.preventDefault();
                const name = field(new FormData(event.currentTarget), "name");
                void action.run(async () => {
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
              <Field label="View name">
                <Input
                  name="name"
                  defaultValue={view.name}
                  required
                  maxLength={128}
                />
              </Field>
              <Button type="submit" disabled={action.pending}>
                Update with current filters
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
              Set personal default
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
                Set shared default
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
                Delete saved view
              </Button>
            )}
          </div>
        </section>
      )}
      {current?.source === "personal" && current.view_id && (
        <Button onClick={() => clearDefault("personal", current.view_id!)}>
          Clear personal default
        </Button>
      )}
      {canManage && current?.source === "workspace" && current.view_id && (
        <Button onClick={() => clearDefault("workspace", current.view_id!)}>
          Clear shared default
        </Button>
      )}
      {conflict && (
        <div className="product-conflict" role="status">
          <p>
            The stored {conflict.target === "personal" ? "personal" : "shared"}{" "}
            default differs. Confirm replacing it.
          </p>
          <Button
            onClick={() =>
              setDefault(conflict.target, conflict.view, conflict.current)
            }
          >
            Replace current default
          </Button>
        </div>
      )}
      <ErrorState
        error={action.error ?? model.views.error ?? model.effective.error}
      />
    </div>
  );
}
