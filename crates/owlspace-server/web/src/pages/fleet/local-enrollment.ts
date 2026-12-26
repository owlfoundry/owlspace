import { useQuery } from "@tanstack/react-query";
import type { Org } from "../../routes";
import { useEffect, useRef, useState } from "react";
import { api, required, type Schema } from "../../api/session";
import type { LocalMachineCandidate } from "./onboarding-state";

type IssueState = {
  org: string;
  workspace: string;
  known: ReadonlySet<string> | undefined;
  receipt: Schema<"EnrollmentIssued"> | undefined;
  pending: boolean;
  error: unknown;
};

export function useLocalEnrollment(org: string) {
  const [issue, setIssue] = useState<IssueState>();
  const request = useRef<AbortController | undefined>(undefined);
  useEffect(() => () => request.current?.abort(), [org]);
  const reset = () => {
    request.current?.abort();
    request.current = undefined;
    setIssue(undefined);
  };
  const start = (
    workspace: string,
    machines?: readonly LocalMachineCandidate[],
  ) => {
    if (request.current && !request.current.signal.aborted) return;
    const controller = new AbortController();
    request.current = controller;
    const base: IssueState = {
      org,
      workspace,
      known: machines ? new Set(machines.map(({ id }) => id)) : undefined,
      receipt: undefined,
      pending: true,
      error: undefined,
    };
    setIssue(base);
    void (async () => {
      try {
        const result = required(
          await api.POST(
            "/api/browser/organizations/{org}/machine-enrollments",
            {
              params: { path: { org } },
              body: {
                kind: "local_daemon",
                workspace_ids: workspace ? [workspace] : [],
              },
              signal: controller.signal,
            },
          ),
        );
        if (!controller.signal.aborted)
          setIssue({ ...base, pending: false, receipt: result });
      } catch (error) {
        if (!controller.signal.aborted)
          setIssue({ ...base, pending: false, error });
      } finally {
        if (request.current === controller) request.current = undefined;
      }
    })();
  };
  return { issue: issue?.org === org ? issue : undefined, start, reset };
}

export function useOrganizationMachines(
  { org, account }: { org: Org; account: string },
  enabled = true,
) {
  const admin = org.role === "owner" || org.role === "admin";
  return useQuery({
    queryKey: ["organization-machines", org.organization_id, admin, account],
    meta: { clearOnAccessLoss: true },
    enabled: enabled && org.role !== "viewer",
    queryFn: async ({ signal }) =>
      required(
        await api.GET("/api/browser/organizations/{org}/machines", {
          params: { path: { org: org.organization_id } },
          signal,
        }),
      ),
  });
}
