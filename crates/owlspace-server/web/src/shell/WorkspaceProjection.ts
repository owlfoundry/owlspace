import { createContext, useContext } from "react";
import type { UseQueryResult } from "@tanstack/react-query";
import type { People } from "../api/boards";
import type { Schema } from "../api/session";

export const WorkspaceProjection = createContext<{
  people: People;
  interruptedAt: number;
  channels: UseQueryResult<Schema<"ChannelSummary">[]>;
} | null>(null);

export function useWorkspaceProjection() {
  const projection = useContext(WorkspaceProjection);
  if (!projection) throw new Error("A workspace projection requires AppShell");
  return projection;
}
