import { useQuery } from "@tanstack/react-query";
import { api, queryClient, required, type Schema } from "../api/session";
import {
  readable,
  titleCase,
  workspaceApi,
  workspaceKey,
  type Scope,
} from "../api/workspace";
import { refreshWorkspace } from "../api/ws";
import { Button, ErrorState, Field, Input, Skeleton } from "./ui/Primitives";
import { field, useAction } from "./ui/action";

type Threshold = Schema<"LoopGuardThreshold">;
export type Policy = Schema<"LoopGuardPolicy">;
const defaults = {
  warning: { value: 15, source: "system" },
  hard_stop: { value: 30, source: "system" },
} as const;
const orgApi = "/api/browser/organizations/{org}/loop-guard-policy";
const wsApi = `${workspaceApi}/loop-guard-policy` as const;
export const readThreshold = (data: FormData, name: string) => {
  const value = field(data, name);
  return value === "" ? null : Number(value);
};

export function GuardThreshold({
  name,
  label,
  value,
  effective,
}: {
  name: string;
  label: string;
  value: number | null | undefined;
  effective?: Threshold | undefined;
}) {
  return (
    <Field label={label}>
      <Input
        name={name}
        type="number"
        min="0"
        max="2147483647"
        step="1"
        defaultValue={value ?? ""}
        placeholder="Inherit"
      />
      <span className="meta">
        {value == null ? "Inherited" : value === 0 ? "Off" : "Explicit"}
        {effective &&
          ` · Effective: ${effective.value === 0 ? "Off" : effective.value} (${titleCase(effective.source)})`}
        . Blank inherits; 0 turns it off.
      </span>
    </Field>
  );
}

export function GuardPolicy({
  scope,
  organization = false,
  canReadOrg = false,
  editable,
}: {
  scope: Scope;
  organization?: boolean;
  canReadOrg?: boolean;
  editable: boolean;
}) {
  const action = useAction();
  const orgPath = { org: scope.org };
  const organizationKey = ["organization-guard", scope.org] as const;
  const workspaceGuardKey = workspaceKey(scope, "loop-guard-policy");
  const inherited = useQuery({
    queryKey: organizationKey,
    enabled: organization || canReadOrg,
    queryFn: async ({ signal }) =>
      required(await api.GET(orgApi, { params: { path: orgPath }, signal })),
  });
  const workspace = useQuery({
    queryKey: workspaceGuardKey,
    enabled: !organization,
    queryFn: async ({ signal }) =>
      required(await api.GET(wsApi, { params: { path: scope }, signal })),
  });
  const current = organization ? inherited : workspace;
  const policy = readable(current);
  const parent = organization ? null : readable(inherited);
  function effective(name: keyof Policy): Threshold | undefined {
    const value = policy?.[name];
    if (value != null)
      return { value, source: organization ? "organization" : "workspace" };
    if (!organization && !parent) return undefined;
    const orgValue = parent?.[name];
    return orgValue == null
      ? defaults[name]
      : { value: orgValue, source: "organization" };
  }
  return (
    <section className="section">
      <h2>{organization ? "Organization Loop Guard" : "Loop Guard"}</h2>
      <p className="muted">
        Warning notifies people. Hard stop pauses subsequent automatic Agent
        wakeups.
      </p>
      {current.isPending && <Skeleton label="Loading Loop Guard policy" />}
      <ErrorState error={current.error} />
      {policy && (
        <form
          key={`${policy.warning}:${policy.hard_stop}`}
          className="stack settings-form"
          onSubmit={(event) => {
            event.preventDefault();
            const form = new FormData(event.currentTarget);
            void action.run(async () => {
              const body = {
                expected: policy,
                policy: {
                  warning: readThreshold(form, "warning"),
                  hard_stop: readThreshold(form, "hard_stop"),
                },
              };
              const result = organization
                ? await api.PUT(orgApi, { params: { path: orgPath }, body })
                : await api.PUT(wsApi, { params: { path: scope }, body });
              if (result.response.status === 409) await current.refetch();
              required(result);
              if (organization)
                await queryClient.invalidateQueries({
                  queryKey: organizationKey,
                });
              await refreshWorkspace(scope);
            });
          }}
        >
          <fieldset
            className="collab-fieldset"
            disabled={!editable || action.pending}
          >
            <GuardThreshold
              name="warning"
              label="Warning threshold"
              value={policy.warning}
              effective={effective("warning")}
            />
            <GuardThreshold
              name="hard_stop"
              label="Hard stop threshold"
              value={policy.hard_stop}
              effective={effective("hard_stop")}
            />
          </fieldset>
          <ErrorState error={action.error} />
          {editable && (
            <Button type="submit" disabled={action.pending}>
              Save Loop Guard
            </Button>
          )}
        </form>
      )}
    </section>
  );
}

export function GuardPaused({
  allowResume,
  resume,
}: {
  allowResume: boolean;
  resume: (_request: string) => Promise<void>;
}) {
  const action = useAction();
  return (
    <aside className="notice stack" role="status">
      <strong>Loop Guard paused</strong>
      <span>
        Resume resets the wakeup counter. It does not dispatch an Agent or
        resolve a Blocking Gate.
      </span>
      {allowResume && (
        <Button
          disabled={action.pending}
          onClick={() => void action.run(() => resume(crypto.randomUUID()))}
        >
          Resume
        </Button>
      )}
      <ErrorState error={action.error} />
    </aside>
  );
}
