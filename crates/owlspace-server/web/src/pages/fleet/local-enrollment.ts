import { useQuery } from "@tanstack/react-query";
import type { Org } from "../../routes";
import { useCallback, useEffect, useRef, useState } from "react";
import { ApiError, api, required } from "../../api/session";
import type { EnrollmentReceiptStatus } from "./onboarding-state";

export type LocalEnrollmentIssue = {
  account: string;
  org: string;
  workspace: string;
  setupId: string | undefined;
  expiresAt: string | undefined;
  // One-time enrollment code lives strictly in memory and is cleared once
  // redeemed, expired, unavailable, reset, or when account/org changes.
  code: string | undefined;
  receiptStatus: EnrollmentReceiptStatus;
  redeemedMachineId: string | undefined;
  pending: boolean;
  error: unknown;
};

export type ReceiptCheckResult = {
  redeemedMachineId: string | null;
  status: EnrollmentReceiptStatus;
};

function isTerminalReceiptStatus(error: unknown) {
  return (
    error instanceof ApiError &&
    (error.status === 404 || error.status === 401 || error.status === 403)
  );
}

export function useLocalEnrollment(account: string, org: string) {
  const [issue, setIssue] = useState<LocalEnrollmentIssue>();
  const issueRef = useRef<LocalEnrollmentIssue | undefined>(undefined);
  issueRef.current = issue;

  const attemptRef = useRef(0);
  const issueRequest = useRef<
    { controller: AbortController; workspace: string } | undefined
  >(undefined);
  const receiptRequest = useRef<AbortController | undefined>(undefined);

  useEffect(() => {
    return () => {
      attemptRef.current += 1;
      issueRequest.current?.controller.abort();
      issueRequest.current = undefined;
      receiptRequest.current?.abort();
      receiptRequest.current = undefined;
      setIssue(undefined);
    };
  }, [account, org]);

  const reset = useCallback(() => {
    attemptRef.current += 1;
    issueRequest.current?.controller.abort();
    issueRequest.current = undefined;
    receiptRequest.current?.abort();
    receiptRequest.current = undefined;
    setIssue(undefined);
  }, []);

  const start = useCallback(
    (workspace: string) => {
      if (
        issueRequest.current &&
        !issueRequest.current.controller.signal.aborted &&
        issueRequest.current.workspace === workspace
      ) {
        return;
      }
      attemptRef.current += 1;
      const myAttempt = attemptRef.current;
      issueRequest.current?.controller.abort();
      receiptRequest.current?.abort();
      receiptRequest.current = undefined;

      const controller = new AbortController();
      issueRequest.current = { controller, workspace };

      const base: LocalEnrollmentIssue = {
        account,
        org,
        workspace,
        setupId: undefined,
        expiresAt: undefined,
        code: undefined,
        receiptStatus: "pending",
        redeemedMachineId: undefined,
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
          if (controller.signal.aborted || attemptRef.current !== myAttempt)
            return;
          setIssue({
            ...base,
            setupId: result.setup_id,
            expiresAt: result.expires_at,
            code: result.code,
            pending: false,
          });
        } catch (error) {
          if (controller.signal.aborted || attemptRef.current !== myAttempt)
            return;
          setIssue({ ...base, pending: false, error });
        } finally {
          if (issueRequest.current?.controller === controller)
            issueRequest.current = undefined;
        }
      })();
    },
    [account, org],
  );

  const checkReceipt = useCallback(async (): Promise<ReceiptCheckResult> => {
    const current = issueRef.current;
    if (
      !current ||
      current.account !== account ||
      current.org !== org ||
      !current.setupId
    ) {
      return { redeemedMachineId: null, status: "unavailable" };
    }
    if (current.redeemedMachineId) {
      return {
        redeemedMachineId: current.redeemedMachineId,
        status: "redeemed",
      };
    }
    if (current.receiptStatus !== "pending") {
      return { redeemedMachineId: null, status: current.receiptStatus };
    }

    const myAttempt = attemptRef.current;
    const mySetupId = current.setupId;
    receiptRequest.current?.abort();
    const controller = new AbortController();
    receiptRequest.current = controller;

    try {
      const receipt = required(
        await api.GET(
          "/api/browser/organizations/{org}/machine-enrollments/{setup_id}",
          {
            params: { path: { org, setup_id: mySetupId } },
            signal: controller.signal,
          },
        ),
      );
      if (controller.signal.aborted || attemptRef.current !== myAttempt) {
        return { redeemedMachineId: null, status: "pending" };
      }
      if (receipt.setup_id !== mySetupId) {
        return { redeemedMachineId: null, status: "pending" };
      }
      if (receipt.redeemed_machine_id) {
        const redeemedId = receipt.redeemed_machine_id;
        setIssue((prev) =>
          prev &&
          prev.account === account &&
          prev.org === org &&
          prev.setupId === mySetupId
            ? {
                ...prev,
                expiresAt: receipt.expires_at,
                code: undefined,
                receiptStatus: "redeemed",
                redeemedMachineId: redeemedId,
              }
            : prev,
        );
        return { redeemedMachineId: redeemedId, status: "redeemed" };
      }
      setIssue((prev) =>
        prev &&
        prev.account === account &&
        prev.org === org &&
        prev.setupId === mySetupId &&
        prev.receiptStatus === "pending"
          ? { ...prev, expiresAt: receipt.expires_at }
          : prev,
      );
      return { redeemedMachineId: null, status: "pending" };
    } catch (error) {
      if (controller.signal.aborted || attemptRef.current !== myAttempt) {
        return { redeemedMachineId: null, status: "pending" };
      }
      if (isTerminalReceiptStatus(error)) {
        setIssue((prev) =>
          prev &&
          prev.account === account &&
          prev.org === org &&
          prev.setupId === mySetupId &&
          prev.receiptStatus === "pending"
            ? { ...prev, code: undefined, receiptStatus: "unavailable" }
            : prev,
        );
        return { redeemedMachineId: null, status: "unavailable" };
      }
      throw error;
    } finally {
      if (receiptRequest.current === controller)
        receiptRequest.current = undefined;
    }
  }, [account, org]);

  const markExpired = useCallback(
    (setupId: string) => {
      receiptRequest.current?.abort();
      receiptRequest.current = undefined;
      setIssue((prev) =>
        prev &&
        prev.account === account &&
        prev.org === org &&
        prev.setupId === setupId &&
        prev.receiptStatus === "pending"
          ? { ...prev, code: undefined, receiptStatus: "expired" }
          : prev,
      );
    },
    [account, org],
  );

  const scopedIssue =
    issue && issue.account === account && issue.org === org ? issue : undefined;
  return {
    issue: scopedIssue,
    start,
    reset,
    checkReceipt,
    markExpired,
  };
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
